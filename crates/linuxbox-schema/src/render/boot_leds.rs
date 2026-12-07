use std::fmt::Write;

use crate::config::LedBehaviorPreset;

use super::ResolvedPlan;

fn append_presets_and_effects(board: &crate::BoardSpec, out: &mut String) {
    for preset in LedBehaviorPreset::ALL {
        let _ = writeln!(out, "\n[preset.{}]", preset.as_str());
        let _ = writeln!(out, "description = {}", preset.description());
        if let Some(intensity) = preset.suggested_intensity_pct() {
            let _ = writeln!(out, "intensity_pct = {intensity}");
        }
        if let Some(standby_intensity) = preset.suggested_standby_intensity_pct() {
            let _ = writeln!(out, "standby_intensity_pct = {standby_intensity}");
        }
        let resolved = preset.apply_to(&board.led_semantics);
        for (role, target) in resolved.entries() {
            let _ = writeln!(out, "{role} = {target}");
        }
    }

    for (name, eff) in &crate::defaults::DEFAULTS.leds.effects {
        let _ = writeln!(out, "\n[effect.{name}]");
        let _ = writeln!(out, "kind = {}", eff.kind.as_str());
        if !eff.colors.is_empty() {
            let _ = writeln!(out, "colors = {}", eff.colors.join(","));
        }
        if !eff.single_channel_colors.is_empty() {
            let _ = writeln!(out, "single_channel_colors = {}", eff.single_channel_colors.join(","));
        }
        for (win, clr) in &eff.window_colors {
            let _ = writeln!(out, "win_{win} = {clr}");
        }
        let _ = writeln!(out, "rate = {}", eff.rate);
        let _ = writeln!(out, "window_phase_offset = {}", eff.window_phase_offset);
    }
}

impl ResolvedPlan {
    #[must_use]
    pub fn render_leds_conf(&self) -> String {
        let protected: Vec<String> = self
            .board
            .protected_gpios
            .iter()
            .map(|g| format!("{}:{}", g.chip, g.line))
            .collect();

        let mut out = format!(
            "[global]\npreset = {}\npower_mode = {}\nnet_mode = {}\nintensity_pct = {}\neffect = {}\neffect_speed = {}\n",
            self.config.leds.preset.as_str(),
            self.config.leds.power_mode.as_str(),
            self.config.leds.net_mode.as_str(),
            self.config.leds.intensity_pct,
            self.config.leds.effect.as_str(),
            self.config.leds.effect_speed.as_str(),
        );
        if let Some(standby_pct) = self.config.leds.effective_standby_intensity_pct() {
            let _ = writeln!(out, "standby_intensity_pct = {standby_pct}");
        }
        let _ = write!(out, "\n[protected]\npins = {}\n", protected.join(","));

        if let Some(prof) = crate::defaults::DEFAULTS.find_soc_profile(&self.board.soc) {
            let fmt_reasons = |pins: &[crate::defaults::SocPinSpec]| -> String {
                pins.iter()
                    .map(|p| {
                        let clean = p.reason.replace(',', ";").replace('|', "/");
                        if clean.is_empty() {
                            format!("{}:{}", p.chip, p.line)
                        } else {
                            format!("{}:{}|{clean}", p.chip, p.line)
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(",")
            };
            let fmt_refs = |pins: &[crate::defaults::SocPinRef]| -> String {
                pins.iter().map(|p| format!("{}:{}", p.chip, p.line)).collect::<Vec<_>>().join(",")
            };
            let _ = writeln!(out, "\n[soc_guardrails]");
            let _ = writeln!(out, "critical_bus_pins = {}", fmt_reasons(&prof.critical_bus_pins));
            let _ = writeln!(out, "probe_blocked_pins = {}", fmt_reasons(&prof.probe_blocked_pins));
            let _ = writeln!(out, "known_led_candidates = {}", fmt_refs(&prof.known_led_candidates));
        }

        for led in &self.board.leds {
            let _ = write!(
                out,
                "\n[led.{}]\nlabel = {}\nchip = {}\nline = {}\nactive_low = {}\ndefault_trigger = {}\nwindow = {}\nchannel = {}\noff_state = {}\n",
                led.role.as_str(),
                led.label,
                led.chip,
                led.line,
                led.active_low,
                led.default_trigger,
                led.effective_window().as_str(),
                led.effective_channel(),
                led.effective_off_state().as_str(),
            );
            if let Some(duty) = led.default_duty {
                let _ = writeln!(out, "default_duty = {duty}");
            }
            if let Some(duty) = led.standby_duty {
                let _ = writeln!(out, "standby_duty = {duty}");
            }
        }

        for preset in &self.board.led_states {
            let pins_spec: Vec<String> = preset
                .pins
                .iter()
                .map(|p| match p.duty {
                    Some(duty) => format!("{}:{}={}@{}", p.chip, p.line, p.state.as_str(), duty),
                    None => format!("{}:{}={}", p.chip, p.line, p.state.as_str()),
                })
                .collect();
            let color = if preset.color.is_empty() {
                preset.name.as_str()
            } else {
                preset.color.as_str()
            };
            let _ = write!(
                out,
                "\n[state.{}]\ngroup = {}\ncolor = {}\npins = {}\n",
                preset.name,
                preset.group.as_str(),
                color,
                pins_spec.join(",")
            );
        }

        out.push_str("\n[semantics]\n");
        for (role, target) in self.effective_led_semantics.entries() {
            let _ = writeln!(out, "{role} = {target}");
        }

        append_presets_and_effects(&self.board, &mut out);
        out
    }

    #[must_use]
    pub fn render_leds_dts_overlay(&self) -> String {
        let mut out = String::from(
            "/dts-v1/;\n/plugin/;\n\n/ {\n\tfragment@0 {\n\t\ttarget-path = \"/\";\n\t\t__overlay__ {\n\t\t\tlinuxbox-leds {\n\t\t\t\tcompatible = \"gpio-leds\";\n\t\t\t\tstatus = \"okay\";\n",
        );

        for led in &self.board.leds {
            let bank = led.chip.trim_start_matches("gpiochip");
            let flag = i32::from(led.active_low);
            let node_name = led.role.as_str().replace('_', "-");
            let _ = write!(
                out,
                "\n\t\t\t\t{} {{\n\t\t\t\t\tlabel = \"{}\";\n\t\t\t\t\tgpios = <&gpio{} {} {}>;\n\t\t\t\t\tlinux,default-trigger = \"none\";\n\t\t\t\t\tdefault-state = \"off\";\n\t\t\t\t}};\n",
                node_name, led.label, bank, led.line, flag
            );
        }

        out.push_str("\t\t\t};\n\t\t};\n\t};\n};\n");
        out
    }

    #[must_use]
    pub fn render_asound_conf(&self) -> String {
        let card = self.config.desktop.audio_output.alsa_card();
        format!(
            "# Auto-generated by LinuxBox linuxbox-schema (SSOT)\n\
pcm.linuxbox_softvol {{\n\
    type softvol\n\
    slave.pcm \"plughw:CARD={card},DEV=0\"\n\
    control {{\n\
        name \"Master\"\n\
        card {card}\n\
    }}\n\
    min_dB -40.0\n\
    max_dB 0.0\n\
}}\n\
pcm.!default {{\n\
    type plug\n\
    slave.pcm \"linuxbox_softvol\"\n\
}}\n\
ctl.!default {{\n\
    type hw\n\
    card {card}\n\
}}\n"
        )
    }

    #[must_use]
    pub fn render_sysctl_conf(&self) -> String {
        format!(
            "vm.swappiness={}\nvm.page-cluster=0\nvm.vfs_cache_pressure=100\nvm.dirty_background_ratio=5\nvm.dirty_ratio=10\nvm.min_free_kbytes=12288\nvm.oom_kill_allocating_task=0\n",
            self.swappiness
        )
    }

    #[must_use]
    pub fn render_irq_policy_conf(&self) -> String {
        let hw = &crate::defaults::DEFAULTS.hardware;
        let mut out = format!(
            "# Auto-generated by linuxbox-schema (SSOT)\n\
MODE={}\n\
NET={}\n\
STORAGE={}\n\
DISPLAY={}\n\
GPU_VPU={}\n\
USB_DMA={}\n\
SKIP={}\n",
            self.board.performance.irq_balance_mode.as_str(),
            hw.irq_pattern_net,
            hw.irq_pattern_storage,
            hw.irq_pattern_display,
            hw.irq_pattern_gpu_vpu,
            hw.irq_pattern_usb_dma,
            hw.irq_pattern_skip,
        );
        for rule in &self.board.performance.irq_rules {
            let _ = writeln!(out, "RULE\t{}\t{}", rule.target.trim(), rule.pattern.trim());
        }
        out
    }

    #[must_use]
    pub fn render_modprobe_blacklist(&self) -> String {
        let mut mods = self.board.wifi.blacklist_modules.clone();
        if self.board.wifi.blacklist_cpufreq && !mods.iter().any(|m| m == "cpufreq_dt") {
            mods.push("cpufreq_dt".to_string());
        }
        let mut out = String::new();
        for m in &mods {
            let _ = writeln!(out, "blacklist {m}");
        }
        for m in &mods {
            let _ = writeln!(out, "install {m} /bin/true");
        }
        out
    }

    #[must_use]
    pub fn render_extlinux_conf(&self, root_uuid: &str, boot_uuid: Option<&str>) -> String {
        let mut extra_uuids = String::new();
        if let Some(b_uuid) = boot_uuid {
            let _ = write!(
                extra_uuids,
                " PMOS_FORCE_PARTITION_RESIZE pmos_boot_uuid={b_uuid} pmos_root_uuid={root_uuid}"
            );
        }
        let cmdline = format!(
            "net.ifnames=0 biosdevname=0 earlycon={} console={} console=tty1 root=UUID={} rootfstype=ext4 rootwait rw init=/sbin/init {} cma={}M fbcon=map:0 loglevel=4{}",
            self.board.boot.uart_earlycon,
            self.board.boot.uart_console,
            root_uuid,
            self.board.boot.hdmi_mode,
            self.board.boot.cma_mb,
            extra_uuids
        );
        let default_label = if self.effective_default_mode() == "pcbox" {
            "PCBox_Desktop"
        } else {
            "LinuxTV_Kodi"
        };
        format!(
            concat!(
                "MENU TITLE LinuxBox / LinuxTV Boot Menu\n",
                "PROMPT 1\n",
                "TIMEOUT {}\n",
                "DEFAULT {}\n\n",
                "LABEL LinuxTV_Kodi\n",
                "\tMENU LABEL LinuxTV (Kodi GBM + HW GPU/VPU)\n",
                "\tkernel /vmlinuz\n",
                "\tfdt /{}\n",
                "\tinitrd /initramfs\n",
                "\tappend {} linuxbox.mode=linuxtv\n\n",
                "LABEL PCBox_Desktop\n",
                "\tMENU LABEL PCBox Desktop (E16 + Web Hub)\n",
                "\tkernel /vmlinuz\n",
                "\tfdt /{}\n",
                "\tinitrd /initramfs\n",
                "\tappend {} linuxbox.mode=pcbox\n\n",
                "LABEL LinuxBox_Recovery\n",
                "\tMENU LABEL LinuxBox Recovery (Fallback DTB)\n",
                "\tkernel /vmlinuz\n",
                "\tfdt /{}\n",
                "\tinitrd /initramfs\n",
                "\tappend {} linuxbox.mode=pcbox\n",
            ),
            self.board.display.boot_timeout_ds,
            default_label,
            self.board.boot.dtb,
            cmdline,
            self.board.boot.dtb,
            cmdline,
            self.board.boot.fallback_dtb,
            cmdline
        )
    }
}
