"""Kodi dialogs for dynamic IR mapper, Developer Mode, display settings, and quick menu."""

from __future__ import annotations

import contextlib
import json
import os
import shutil
import subprocess
import time
from pathlib import Path
from typing import Any

import xbmc
import xbmcgui
from accounts_ui import default_hub_url, fetch_status
from bridge_common import (
    clean_user_error,
    clear_perf_props,
    create_daemon_client,
    create_i18n,
    daemon_bin_path,
    detect_lan_ip,
    load_constants,
    load_json,
    parse_json_object,
    root_cmd,
    run_root_json,
    run_root_text,
    ssot_paths,
    sync_perf_props,
)


def _ir_cmd(*args: str) -> list[str]:
    return [daemon_bin_path(), "ir-daemon", *args]


def _hw_cmd(*args: str) -> list[str]:
    return [daemon_bin_path(), "hw-probe", *args]


def _daemon_json(args: list[str], timeout: float = 5.0) -> tuple[int, dict[str, Any]]:
    bin_p = daemon_bin_path()
    if not os.path.isfile(bin_p):
        return 1, {}
    rc, parsed, _ = run_root_json([bin_p, *args], timeout=timeout)
    return rc, parsed


def _cleanup_learning_lock() -> None:
    lock_p = Path(str(ssot_paths().get("ir_learning_lock_file", "/run/linuxbox-ir-learning.lock")))
    try:
        if lock_p.exists():
            lock_p.unlink()
    except OSError:
        run_root_text(["rm", "-f", str(lock_p)], timeout=2.0)


def _capture_ir_with_progress(func_label: str, t: Any) -> dict[str, Any]:
    consts = load_constants()
    timeout_sec = max(3.0, float((consts.get("ir") or {}).get("learn_timeout_sec", 10)))
    title = t("ir", "remote_mapper_title")
    prog = xbmcgui.DialogProgress()
    prog.create(title, t("ir", "learn_prompt", func=func_label, sec=int(timeout_sec)))

    proc = subprocess.Popen(
        root_cmd(_ir_cmd("--capture-one", str(timeout_sec))), stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True
    )
    deadline = time.monotonic() + timeout_sec + 1.5
    canceled = False
    try:
        while proc.poll() is None:
            rem = max(0.0, deadline - time.monotonic())
            pct = max(0, min(100, int((rem / max(timeout_sec, 1.0)) * 100)))
            prog.update(pct, t("ir", "learn_prompt", func=func_label, sec=max(1, int(rem))))
            if prog.iscanceled() or time.monotonic() >= deadline:
                canceled = prog.iscanceled()
                with contextlib.suppress(OSError, subprocess.SubprocessError):
                    proc.terminate()
                break
            time.sleep(0.15)
    finally:
        prog.close()

    if canceled:
        try:
            proc.wait(timeout=1.5)
        except (OSError, subprocess.SubprocessError):
            with contextlib.suppress(OSError, subprocess.SubprocessError):
                proc.kill()
        _cleanup_learning_lock()
        return {"ok": False, "canceled": True}

    out, err = proc.communicate(timeout=2.0)
    parsed = parse_json_object(out)
    return parsed if parsed is not None else {"ok": False, "timeout": True, "error": (err or "").strip()}


def run_remote_mapper() -> None:
    """Interactive dynamic IR scancode assignment dialog backed by ir-daemon."""
    t = create_i18n()
    backup_dir = str(ssot_paths().get("backup_dir", "/var/backups/linuxbox"))
    title = t("ir", "remote_mapper_title")
    dlg = xbmcgui.Dialog()

    while True:
        _, state, err = run_root_json(_ir_cmd("--list-bindings-json"), timeout=6.0)
        bindings = state.get("bindings", []) if isinstance(state, dict) else []
        if not bindings:
            dlg.ok(title, clean_user_error(state.get("error") or err, t("accounts", "ir_unavail")))
            return

        items = []
        for row in bindings:
            src = row.get("source", "unassigned")
            sc = row.get("scancode", "")
            kname = row.get("key_name", "")
            if src == "custom" and sc:
                tag = f"[{t('ir', 'custom_tag')}: {sc}]"
            elif src == "default" and sc:
                tag = f"[{t('ir', 'default_tag')}: {sc} ({kname})]" if kname else f"[{t('ir', 'default_tag')}: {sc}]"
            else:
                tag = f"[{t('ir', 'unassigned_tag')}]"
            items.append(f"{row.get('label', row['action'])}  {tag}")

        unbind_idx = len(items)
        items.append(f"• {t('ir', 'learn_unbind_label')}")
        reset_idx = len(items)
        items.append(f"• {t('ir', 'learn_reset_label')}")
        export_idx = len(items)
        items.append(f"• {t('ir', 'learn_export_label')}")

        sel = dlg.select(title, items)
        if sel < 0:
            return
        if sel == unbind_idx:
            custom_rows = [r for r in bindings if r.get("source") == "custom"]
            if not custom_rows:
                dlg.notification(title, t("ir", "unassigned_tag"), xbmcgui.NOTIFICATION_INFO, 2000)
                continue
            csel = dlg.select(t("ir", "learn_unbind_label"), [f"{r['label']} [{r['scancode']}]" for r in custom_rows])
            if csel >= 0:
                chosen = custom_rows[csel]
                run_root_json(_ir_cmd("--unbind-override", chosen["scope"], chosen["action"]), timeout=5.0)
            continue
        if sel == reset_idx:
            if dlg.yesno(title, t("ir", "learn_reset_confirm")):
                run_root_json(_ir_cmd("--reset-overrides"), timeout=5.0)
                dlg.notification(title, t("ir", "learn_reset_done"), xbmcgui.NOTIFICATION_INFO, 2500)
            continue
        if sel == export_idx:
            out_path = f"{backup_dir}/remote-custom.toml"
            _, res, err_out = run_root_json(_hw_cmd("--export-remote", out_path), timeout=6.0)
            if res.get("ok"):
                dlg.notification(title, t("ir", "learn_exported", path=out_path), xbmcgui.NOTIFICATION_INFO, 3500)
            else:
                dlg.ok(title, clean_user_error(res.get("error") or err_out, t("accounts", "export_remote_err")))
            continue

        target_row = bindings[sel]
        cap = _capture_ir_with_progress(target_row["label"], t)
        if cap.get("canceled"):
            continue
        if cap.get("blocked_nav"):
            dlg.ok(title, t("ir", "learn_blocked_nav", key=cap.get("key_name") or cap.get("scancode", "")))
            continue
        if not cap.get("ok") or not cap.get("scancode"):
            dlg.notification(title, t("ir", "learn_timeout"), xbmcgui.NOTIFICATION_WARNING, 3000)
            continue

        _, assign_res, _ = run_root_json(
            _ir_cmd(
                "--assign-override", target_row["scope"], target_row["action"], cap["scancode"],
                "--keycode", str(cap.get("keycode", 0)), "--protocol", str(cap.get("protocol", "nec")),
            ),
            timeout=5.0,
        )
        if assign_res.get("blocked_nav"):
            dlg.ok(title, t("ir", "learn_blocked_nav", key=assign_res.get("key_name") or cap["scancode"]))
        elif assign_res.get("ok"):
            msg = t("ir", "learn_assigned", func=target_row["label"], scancode=assign_res["scancode"])
            dlg.notification(title, msg, xbmcgui.NOTIFICATION_INFO, 3000)


def _apply_dev_hw(dlg: Any, title: str, t: Any, hw_args: list[str], adb_info: str = "") -> None:
    rc, res, err = run_root_json(_hw_cmd(*hw_args), timeout=5.0)
    if rc != 0 or not res.get("ok"):
        err_msg = clean_user_error(res.get("error") or err, t("accounts", "dev_no_probe"))
        dlg.notification(title, err_msg, xbmcgui.NOTIFICATION_ERROR, 3500)
    elif adb_info:
        dlg.notification(title, adb_info, xbmcgui.NOTIFICATION_INFO, 4500)


def run_dev_mode(home_dir: Any) -> None:
    """Show Developer Mode, ADB TCP bridge, hardware probe, and live IR event viewer."""
    consts = load_constants()
    paths = consts.get("paths") or {}
    t = create_i18n()
    client = create_daemon_client()
    ev_file = Path(str(paths.get("ir_last_events_file", "/run/linuxbox-ir-last.json")))
    backup_dir = str(paths.get("backup_dir", "/var/backups/linuxbox"))
    title = t("ir", "dev_mode_label")
    dlg = xbmcgui.Dialog()
    lan_ip = detect_lan_ip()
    hub_base = default_hub_url(fetch_status(client, home_dir)).rsplit("/accounts", 1)[0]
    hub_url = f"{hub_base}/dev"
    adb_port = int((consts.get("network") or {}).get("adb_tcp_port") or 5555)

    while True:
        _, dev_state, _ = run_root_json(_hw_cmd("--dev-status"), timeout=5.0)
        enabled = bool(dev_state.get("enabled", False))
        debug_osd = bool(dev_state.get("kodi_debug_osd", False))
        adb_on = enabled and bool(dev_state.get("adb_enabled", False))
        options = [
            t("accounts", "dev_toggle_on" if enabled else "dev_toggle_off"),
            f"Kodi Debug OSD Overlay: {'ON -> OFF' if debug_osd else 'OFF -> ON'}",
            t("accounts", "dev_adb_on" if adb_on else "dev_adb_off", port=adb_port),
            "Hardware Probe & SoC Summary",
            f"Live IR Scancode Log ({ev_file})",
            t("ir", "remote_mapper_label"),
            f"Export board-probed.toml + remote-custom.toml ({backup_dir})",
        ]
        idx = dlg.select(f"{title} • {hub_url}", options)
        if idx < 0:
            return
        if idx == 0:
            _apply_dev_hw(dlg, title, t, ["--dev-disable" if enabled else "--dev-enable"])
        elif idx == 1:
            osd_json = json.dumps({"enabled": True, "kodi_debug_osd": not debug_osd})
            _apply_dev_hw(dlg, title, t, ["--dev-set", osd_json])
        elif idx == 2:
            want_adb = not adb_on
            msg = f"adb connect {lan_ip}:{adb_port}" if want_adb else ""
            adb_json = json.dumps({"enabled": True, "adb_enabled": want_adb})
            _apply_dev_hw(dlg, title, t, ["--dev-set", adb_json], msg)
        elif idx == 3:
            _, txt, err = run_root_text(_hw_cmd("--summary"), timeout=8.0)
            dlg.textviewer(title, txt or err or t("accounts", "dev_no_probe"))
        elif idx == 4:
            lines = []
            if ev_file.is_file():
                try:
                    evs = json.loads(ev_file.read_text(encoding="utf-8", errors="ignore"))
                    for ev in reversed(evs[-20:]):
                        sc, k, m = ev.get("scancode", ""), ev.get("key", ""), ev.get("mode", "")
                        act, disp = ev.get("action", ""), ev.get("disposition", "")
                        lines.append(f"{sc}  key={k}  mode={m}  act={act}  -> {disp}")
                except (OSError, ValueError, TypeError) as exc:
                    lines.append(str(exc))
            dlg.textviewer("Live IR Events", "\n".join(lines) or t("accounts", "dev_no_ir_events"))
        elif idx == 5:
            run_remote_mapper()
        elif idx == 6:
            b_out, r_out = f"{backup_dir}/board-probed.toml", f"{backup_dir}/remote-custom.toml"
            run_root_json(_hw_cmd("--export-board", b_out), timeout=8.0)
            run_root_json(_hw_cmd("--export-remote", r_out), timeout=6.0)
            dlg.ok(title, f"Exported:\n{b_out}\n{r_out}\n\nWeb Hub: {hub_url}")


def run_mode_switch(target: str) -> None:
    """Switch active foreground session between LinuxTV and PCBox."""
    mode = "pcbox" if target in ("pcbox", "desktop") else "linuxtv"
    mode_bin = str(ssot_paths().get("mode_switch_bin") or "/usr/local/bin/mode-switch")
    sudo_bin = shutil.which("sudo") or "/usr/bin/sudo"
    subprocess.Popen([sudo_bin, "-n", mode_bin, mode])


def run_perf_hud_toggle() -> None:
    """Toggle real-time performance HUD overlay in Kodi immediately (< 100 ms)."""
    t = create_i18n()
    paths = ssot_paths()
    rc, res = _daemon_json(["perf-hud", "toggle"], timeout=3.0)
    perf_flag = str(paths.get("perf_hud_flag") or "/run/linuxbox-perf-hud.on")
    perf_json = str(paths.get("perf_hud_json") or "/run/linuxbox-perf-hud.json")
    enabled = bool(res.get("enabled", False)) if rc == 0 else os.path.exists(perf_flag)
    home_win = xbmcgui.Window(10000)
    if enabled:
        sync_perf_props(home_win, load_json(perf_json) or {"visible": True})
    else:
        clear_perf_props(home_win)
    msg = t("accounts", "perf_hud_on" if enabled else "perf_hud_off")
    xbmcgui.Dialog().notification("LinuxBox", msg, xbmcgui.NOTIFICATION_INFO, 1800)


def run_display_menu() -> None:
    """Interactive dialog for blue-light filter, night dimmer, brightness, and contrast."""
    t = create_i18n()
    dlg = xbmcgui.Dialog()
    _, st = _daemon_json(["display-ctl", "status"], timeout=3.0)
    cur_b, cur_c = int(st.get("brightness", 50) or 50), int(st.get("contrast", 50) or 50)
    cur_nm, cur_dim = str(st.get("night_mode", "off") or "off"), int(st.get("dim_pct", 0) or 0)

    while True:
        opts = [
            t("accounts", "display_night_row", mode=("OFF" if cur_nm == "off" else cur_nm.upper())),
            t("accounts", "display_dim_row", val=cur_dim), t("accounts", "display_brightness", val=cur_b),
            t("accounts", "display_contrast", val=cur_c), t("accounts", "display_osd"), t("accounts", "display_reset"),
        ]
        idx = dlg.select(t("accounts", "display_title"), opts)
        if idx < 0:
            break
        def_tag = t("accounts", "display_default_tag")
        if idx == 0:
            night_opts = [t("accounts", k) for k in ("display_night_off", "display_night_warm", "display_night_night")]
            c = dlg.select(t("accounts", "display_night_title"), night_opts)
            if c >= 0:
                _daemon_json(["display-ctl", "set", "--night-mode", ["off", "warm", "night"][c]])
        elif idx == 1:
            dim_keys = ("display_dim_off", "display_dim_soft", "display_dim_cinema", "display_dim_dark")
            c = dlg.select(t("accounts", "display_dim_title"), [t("accounts", k) for k in dim_keys])
            if c >= 0:
                _daemon_json(["display-ctl", "set", "--dim-pct", str([0, 15, 30, 45][c])])
        elif idx == 2:
            c = dlg.select(t("accounts", "display_bright_title"), ["35%", f"50% ({def_tag})", "65%", "80%"])
            if c >= 0:
                _daemon_json(["display-ctl", "set", "--brightness", str([35, 50, 65, 80][c])])
        elif idx == 3:
            c = dlg.select(t("accounts", "display_contrast_title"), ["40%", f"50% ({def_tag})", "60%", "70%"])
            if c >= 0:
                _daemon_json(["display-ctl", "set", "--contrast", str([40, 50, 60, 70][c])])
        elif idx == 4:
            xbmc.executebuiltin("ActivateWindow(osdvideosettings)")
            break
        elif idx == 5:
            cur_b, cur_c, cur_nm, cur_dim = 50, 50, "off", 0
            _daemon_json(["display-ctl", "reset"])


def run_player_menu() -> None:
    """In-player 3-line Menu quick actions: Audio, Subtitles, Aspect Ratio, Display, OSD, Perf HUD."""
    t = create_i18n()
    dlg = xbmcgui.Dialog()
    disp_lbl = xbmc.getLocalizedString(32099) or t("accounts", "display_title")
    perf_lbl = xbmc.getLocalizedString(32100) or "Performance HUD (Dev)"
    idx = dlg.select(t("accounts", "player_title"), [
        t("accounts", "player_audio"), t("accounts", "player_subs"), t("accounts", "player_aspect"),
        disp_lbl, t("accounts", "player_osd"), perf_lbl,
    ])
    def _toggle_aspect() -> None:
        xbmc.executebuiltin("Action(AspectRatio)")
        dlg.notification("LinuxBox", t("accounts", "player_aspect_set"), xbmcgui.NOTIFICATION_INFO, 1400)

    actions = [
        lambda: xbmc.executebuiltin("ActivateWindow(osdaudiosettings)"),
        lambda: xbmc.executebuiltin("ActivateWindow(osdsubtitlesettings)"),
        _toggle_aspect, run_display_menu, lambda: xbmc.executebuiltin("ActivateWindow(videoosd)"), run_perf_hud_toggle,
    ]
    if 0 <= idx < len(actions):
        actions[idx]()
