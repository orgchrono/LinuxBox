"""Kodi dialogs for LinuxTV/PCBox switching, graphical Perf HUD, and display themes."""

from __future__ import annotations

import os
import shutil
import subprocess
from typing import Any

import xbmc
import xbmcgui
from bridge_common import (
    clear_perf_props,
    create_i18n,
    daemon_bin_path,
    load_json,
    run_root_json,
    ssot_paths,
    sync_perf_props,
)


def _daemon_json(args: list[str], timeout: float = 5.0) -> tuple[int, dict[str, Any]]:
    bin_p = daemon_bin_path()
    if not os.path.isfile(bin_p):
        return 1, {}
    rc, parsed, _ = run_root_json([bin_p, *args], timeout=timeout)
    return rc, parsed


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


def _pick_theme(dlg: Any, t: Any) -> None:
    _, td = _daemon_json(["display-ctl", "themes"], timeout=3.0)
    themes = td.get("themes") if isinstance(td.get("themes"), list) else []
    if not themes:
        return
    labels = [str(x.get("name") or x.get("id")) for x in themes]
    choice = dlg.select(t("accounts", "display_theme_title"), labels)
    if 0 <= choice < len(themes):
        chosen = themes[choice]
        _daemon_json(["display-ctl", "set", "--theme", str(chosen["id"])])
        name = str(chosen.get("name") or chosen["id"])
        msg = t("accounts", "display_theme_applied", theme=name)
        dlg.notification("LinuxBox", msg, xbmcgui.NOTIFICATION_INFO, 2000)


def run_display_menu() -> None:
    """Interactive dialog for dark theme, blue-light filter, dimmer, brightness, contrast."""
    t, dlg = create_i18n(), xbmcgui.Dialog()
    while True:
        _, st = _daemon_json(["display-ctl", "status"], timeout=3.0)
        cur_b = int(st.get("brightness", 50) or 50)
        cur_c = int(st.get("contrast", 50) or 50)
        cur_nm = str(st.get("night_mode", "off") or "off")
        cur_dim = int(st.get("dim_pct", 0) or 0)
        cur_th = str(st.get("theme", "cyberdark") or "cyberdark")
        opts = [
            t("accounts", "display_theme_row", theme=cur_th),
            t("accounts", "display_night_row", mode=("OFF" if cur_nm == "off" else cur_nm.upper())),
            t("accounts", "display_dim_row", val=cur_dim),
            t("accounts", "display_brightness", val=cur_b),
            t("accounts", "display_contrast", val=cur_c),
            t("accounts", "display_osd"),
            t("accounts", "display_reset"),
        ]
        idx = dlg.select(t("accounts", "display_title"), opts)
        if idx < 0:
            break
        def_tag = t("accounts", "display_default_tag")
        if idx == 0:
            _pick_theme(dlg, t)
        elif idx in (1, 2, 3, 4):
            night_opts = [t("accounts", k) for k in ("display_night_off", "display_night_warm", "display_night_night")]
            dim_opts = [
                t("accounts", k)
                for k in ("display_dim_off", "display_dim_soft", "display_dim_cinema", "display_dim_dark")
            ]
            bright_opts = ["35%", f"50% ({def_tag})", "65%", "80%"]
            ctr_opts = ["40%", f"50% ({def_tag})", "60%", "70%"]
            specs = {
                1: ("display_night_title", night_opts, "--night-mode", ["off", "warm", "night"]),
                2: ("display_dim_title", dim_opts, "--dim-pct", ["0", "15", "30", "45"]),
                3: ("display_bright_title", bright_opts, "--brightness", ["35", "50", "65", "80"]),
                4: ("display_contrast_title", ctr_opts, "--contrast", ["40", "50", "60", "70"]),
            }
            tk, labels, flag, vals = specs[idx]
            choice = dlg.select(t("accounts", tk), labels)
            if choice >= 0:
                _daemon_json(["display-ctl", "set", flag, vals[choice]])
        elif idx == 5:
            xbmc.executebuiltin("ActivateWindow(osdvideosettings)")
            break
        elif idx == 6:
            _daemon_json(["display-ctl", "reset"])


def run_player_menu() -> None:
    """In-player 3-line Menu quick actions: Audio, Subtitles, Aspect, Display, OSD, Perf HUD."""
    t, dlg = create_i18n(), xbmcgui.Dialog()
    disp_lbl = xbmc.getLocalizedString(32099) or t("accounts", "display_title")
    perf_lbl = xbmc.getLocalizedString(32100) or "Performance HUD (Dev)"
    idx = dlg.select(
        t("accounts", "player_title"),
        [
            t("accounts", "player_audio"),
            t("accounts", "player_subs"),
            t("accounts", "player_aspect"),
            disp_lbl,
            t("accounts", "player_osd"),
            perf_lbl,
        ],
    )

    def _toggle_aspect() -> None:
        xbmc.executebuiltin("Action(AspectRatio)")
        dlg.notification("LinuxBox", t("accounts", "player_aspect_set"), xbmcgui.NOTIFICATION_INFO, 1400)

    actions = [
        lambda: xbmc.executebuiltin("ActivateWindow(osdaudiosettings)"),
        lambda: xbmc.executebuiltin("ActivateWindow(osdsubtitlesettings)"),
        _toggle_aspect,
        run_display_menu,
        lambda: xbmc.executebuiltin("ActivateWindow(videoosd)"),
        run_perf_hud_toggle,
    ]
    if 0 <= idx < len(actions):
        actions[idx]()
