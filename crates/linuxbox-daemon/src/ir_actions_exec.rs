//! IR power, mode-switch, LED preset, and Kodi/PCBox command dispatchers.

use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::common::{is_linuxtv_mode, kodi_jsonrpc, spawn_as_user, spawn_detached, spawn_led_ctl};
use crate::ir_dispatch::IrState;
use crate::ir_session::queue_kodi_builtin;
use crate::web_leds::run_led_ctl;

impl IrState {
    pub fn handle_power_button(&mut self) {
        let now = Instant::now();
        if let Some(prev) = self.last_power_ts {
            let elapsed_ms = u64::try_from(now.duration_since(prev).as_millis()).unwrap_or(u64::MAX);
            if elapsed_ms < self.cfg.min_tap_gap_ms {
                return;
            }
            self.power_tap_count = if elapsed_ms < self.cfg.triple_tap_window_ms {
                self.power_tap_count + 1
            } else {
                1
            };
        } else {
            self.power_tap_count = 1;
        }
        self.last_power_ts = Some(now);

        if self.cfg.ir_power_action == "poweroff"
            || (self.cfg.ir_power_action == "standby_3tap_poweroff" && self.power_tap_count >= 3)
        {
            self.trigger_poweroff();
            thread::sleep(Duration::from_secs(5));
            return;
        }

        if self.cfg.ir_power_action == "standby_3tap_poweroff"
            && self.power_tap_count == 2
            && is_linuxtv_mode(&self.cfg.session_mode_file)
        {
            self.kodi_notify(
                "power_tap_2_of_3",
                "Power 2/3 — press 1 more time to shut down",
                2000,
                400,
            );
        }

        let wake = self.is_standby_active();
        self.set_hdmi_and_leds(wake);
    }

    pub fn handle_mode_switch(&mut self, target_mode: Option<&str>) -> bool {
        let now = Instant::now();
        if let Some(prev) = self.last_mode_toggle_ts
            && u64::try_from(now.duration_since(prev).as_millis()).unwrap_or(u64::MAX) < self.cfg.mode_switch_debounce_ms
        {
            return false;
        }
        self.last_mode_toggle_ts = Some(now);
        if self.is_standby_active() {
            self.set_hdmi_and_leds(true);
        }
        let target = match target_mode {
            Some("pcbox" | "desktop") => "pcbox",
            Some("linuxtv") => "linuxtv",
            _ => if is_linuxtv_mode(&self.cfg.session_mode_file) { "pcbox" } else { "linuxtv" },
        };
        if target == "linuxtv" {
            self.set_mouse_mode(false);
        }
        spawn_detached(&self.cfg.mode_switch_bin, &[target]);
        true
    }

    pub(crate) fn cycle_led_preset(&self) -> String {
        let order = ["standard", "cinema", "stealth", "night_dim"];
        let mut cur = "standard".to_string();
        if let Ok(bytes) = run_led_ctl(&self.cfg.led_ctl_bin, &["--status-json"])
            && let Ok(Value::Object(obj)) = serde_json::from_slice::<Value>(&bytes)
            && let Some(p) = obj.get("preset").and_then(Value::as_str)
        {
            cur = p.to_string();
        }
        let idx = order.iter().position(|&p| p == cur).map_or(0, |i| (i + 1) % order.len());
        let nxt = order[idx];
        spawn_led_ctl(&self.cfg.led_ctl_bin, &["--preset", nxt]);
        nxt.to_string()
    }

    pub fn dispatch_linuxbox_cmd(&self, cmd_args: &[&str], label: &str) {
        let builtin = format!("NotifyAll(linuxbox,cmd:{})", cmd_args.join(":"));
        self.dispatch_kodi_direct(
            &builtin,
            "JSONRPC.NotifyAll",
            Some(serde_json::json!({"sender": "linuxbox", "message": "linuxbox_cmd", "data": cmd_args})),
            label,
        );
    }

    pub fn dispatch_kodi_direct(
        &self,
        builtin: &str,
        method: &str,
        params: Option<Value>,
        label: &str,
    ) {
        if kodi_jsonrpc(&self.cfg.kodi_rpc_host, self.cfg.kodi_rpc_port, method, params, 450).is_ok() {
            return;
        }
        queue_kodi_builtin(&self.cfg, builtin, label);
    }

    pub(crate) fn kodi_current_window_id(&self) -> Option<i64> {
        kodi_jsonrpc(
            &self.cfg.kodi_rpc_host,
            self.cfg.kodi_rpc_port,
            "GUI.GetProperties",
            Some(serde_json::json!({"properties": ["currentwindow"]})),
            450,
        )
        .ok()
        .and_then(|v| {
            v.get("currentwindow")
                .and_then(|c| c.get("id"))
                .and_then(Value::as_i64)
        })
    }

    pub(crate) fn dispatch_settings_action(&self) {
        let lbl = "Settings";
        match self.kodi_current_window_id() {
            Some(12005 | 12006) => self.dispatch_kodi_direct(
                "Action(OSD)",
                "Input.ExecuteAction",
                Some(serde_json::json!({"action": "osd"})),
                lbl,
            ),
            Some(12901) => self.dispatch_kodi_direct(
                "Dialog.Close(videoosd,true)",
                "Input.ExecuteAction",
                Some(serde_json::json!({"action": "close"})),
                lbl,
            ),
            Some(10004 | 10012..=10021) => {
                self.dispatch_kodi_direct("Action(Back)", "Input.Back", None, lbl);
            }
            _ => self.dispatch_kodi_direct(
                "ActivateWindow(Settings)",
                "GUI.ActivateWindow",
                Some(serde_json::json!({"window": "settings"})),
                lbl,
            ),
        }
    }

    pub(crate) fn dispatch_context_menu_action(&self) {
        let lbl = self.cfg.i18n_ir("quick_menu_label", "Quick Menu");
        match self.kodi_current_window_id() {
            Some(10115 | 10123 | 10124 | 10126 | 10159 | 12000 | 12902) => {
                self.dispatch_kodi_direct("Action(Back)", "Input.Back", None, &lbl);
            }
            Some(10000) => {
                self.dispatch_kodi_direct(
                    "ActivateWindow(ShutdownMenu)",
                    "GUI.ActivateWindow",
                    Some(serde_json::json!({"window": "shutdownmenu"})),
                    &lbl,
                );
            }
            Some(12005 | 12006 | 12901) => {
                // Settings quick menu (audio / subtitles / aspect / display): routed via NotifyAll without evicting video add-on invokers.
                self.dispatch_linuxbox_cmd(&["player_menu"], &lbl);
            }
            _ => self.dispatch_kodi_direct("Action(ContextMenu)", "Input.ContextMenu", None, &lbl),
        }
    }

    pub(crate) fn dispatch_pcbox_action(&mut self, op: &str) -> String {
        match op {
            "toggle_mouse" => {
                self.set_mouse_mode(!self.mouse_mode);
                return format!("mouse:{}", self.mouse_mode);
            }
            "perf_hud" => {
                if !self.trigger_perf_hud_double_tap() {
                    return "passthrough".to_string();
                }
                let _ = crate::perf_hud::toggle_perf_hud();
                return "pcbox:perf_hud".to_string();
            }
            "settings" => {
                spawn_as_user(
                    &self.cfg.user,
                    "/usr/local/bin/linuxbox-daemon",
                    &["desktop-ctl", "--open-settings"],
                );
            }
            "app_menu" => {
                spawn_as_user(
                    &self.cfg.user,
                    "/usr/local/bin/linuxbox-daemon",
                    &["desktop-ctl", "--open-launcher"],
                );
            }
            "web_hub" => {
                spawn_as_user(
                    &self.cfg.user,
                    "/usr/local/bin/linuxbox-daemon",
                    &["desktop-ctl", "--open-qr"],
                );
            }
            "browser" => {
                spawn_as_user(&self.cfg.user, &self.cfg.open_url_bin, &["https://duckduckgo.com"]);
            }
            "files" => {
                spawn_as_user(&self.cfg.user, "pcmanfm", &[]);
            }
            _ => {}
        }
        format!("pcbox:{op}")
    }

    fn in_video_window(&self) -> bool {
        self.kodi_current_window_id()
            .is_some_and(|id| matches!(id, 12005 | 12006 | 10115 | 10124 | 10126 | 10159 | 12901))
    }

    pub(crate) fn dispatch_kodi_static_op(&self, op: &str) -> bool {
        match op {
            "accounts" => {
                if self.in_video_window() {
                    self.dispatch_kodi_direct(
                        "ActivateWindow(osdaudiosettings)",
                        "GUI.ActivateWindow",
                        Some(serde_json::json!({"window": "osdaudiosettings"})),
                        &self.cfg.i18n_ir("subtitles_label", "Subtitles"),
                    );
                } else {
                    self.dispatch_linuxbox_cmd(&["status"], &self.cfg.i18n_ir("accounts_label", "Accounts & QR"));
                }
            }
            "free_tv" => self.dispatch_kodi_direct(
                r#"ActivateWindow(10025,"plugin://slyguy.pluto.tv.provider/",return)"#,
                "GUI.ActivateWindow",
                Some(serde_json::json!({"window": "videos", "parameters": ["plugin://slyguy.pluto.tv.provider/", "return"]})),
                &self.cfg.i18n_ir("free_tv_label", "Free Live TV"),
            ),
            "search" | "ytfree" => self.dispatch_kodi_direct(
                r#"ActivateWindow(10025,"plugin://plugin.video.linuxbox.ytfree/",return)"#,
                "GUI.ActivateWindow",
                Some(serde_json::json!({"window": "videos", "parameters": ["plugin://plugin.video.linuxbox.ytfree/", "return"]})),
                &self.cfg.i18n_ir("ytfree_label", "YouTube Free"),
            ),
            "disney" => self.dispatch_kodi_direct(
                r#"ActivateWindow(10025,"plugin://slyguy.disney.plus/",return)"#,
                "GUI.ActivateWindow",
                Some(serde_json::json!({"window": "videos", "parameters": ["plugin://slyguy.disney.plus/", "return"]})),
                &self.cfg.i18n_ir("disney_label", "Disney+"),
            ),
            "netflix" => self.dispatch_linuxbox_cmd(
                &["open", "netflix"],
                &self.cfg.i18n_ir("netflix_label", "Netflix"),
            ),
            "quick_menu" => self.dispatch_kodi_direct(
                "ActivateWindow(ShutdownMenu)",
                "GUI.ActivateWindow",
                Some(serde_json::json!({"window": "shutdownmenu"})),
                &self.cfg.i18n_ir("quick_menu_label", "Quick Menu"),
            ),
            "remote_mapper" => self.dispatch_linuxbox_cmd(
                &["remote_mapper"],
                &self.cfg.i18n_ir("remote_mapper_label", "IR Remote Mapping"),
            ),
            "dev_mode" => self.dispatch_linuxbox_cmd(
                &["dev_mode"],
                &self.cfg.i18n_ir("dev_mode_label", "Developer Mode & Hardware"),
            ),
            "aspect" => self.dispatch_kodi_direct(
                "Action(AspectRatio)",
                "Input.ExecuteAction",
                Some(serde_json::json!({"action": "aspectratio"})),
                &self.cfg.i18n_ir("aspect_label", "Aspect Ratio"),
            ),
            "bookmark" => self.dispatch_kodi_direct(
                "ActivateWindow(videobookmarks)",
                "GUI.ActivateWindow",
                Some(serde_json::json!({"window": "videobookmarks"})),
                &self.cfg.i18n_ir("bookmark_label", "Bookmarks"),
            ),
            "favourites" => self.dispatch_kodi_direct(
                "ActivateWindow(Favourites)",
                "GUI.ActivateWindow",
                Some(serde_json::json!({"window": "favourites"})),
                &self.cfg.i18n_ir("favourites_label", "Favorites"),
            ),
            _ => return false,
        }
        true
    }
}
