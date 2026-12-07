"""Lightweight background Kodi bridge for Perf HUD, Display Filter, IPC, QR, Tracks, and Prompts."""

from __future__ import annotations

import contextlib
import json
import os
import queue
import socket
import tempfile
import threading
import time
from pathlib import Path
from typing import Any

import xbmc
import xbmcgui
from accounts_ui import sync_auth_props
from bridge_common import (
    clear_perf_props,
    clear_qr_props,
    create_daemon_client,
    create_kodi_rpc,
    detect_lan_ip,
    ensure_addon_enabled,
    extract_plugin_addon_id,
    load_constants,
    resolve_home,
    set_home_prop,
    sync_perf_props,
)
from playback_prompt import PlaybackPromptController
from playback_tracks import create_track_tracker


class _QrState:
    def __init__(self) -> None:
        self.last_hub_url: str = ""
        self.last_hub_refresh: float = 0.0
        self.qr_busy: bool = False


def _refresh_hub_qr_bg(client: dict[str, Any], home_win: Any, hub_port: int, qr_state: _QrState) -> None:
    try:
        lan_ip = detect_lan_ip()
        hub_url = f"http://{lan_ip}:{hub_port}"
        if hub_url != qr_state.last_hub_url or not home_win.getProperty("LinuxBoxHub.QR"):
            qr_out = str(Path(tempfile.gettempdir(), "linuxbox-hub-qr.png"))
            rc, parsed, _ = client["json"](["cast-ctl", "qr-png", qr_out, "--pair"])
            qr_path = str(parsed.get("path") or "") if rc == 0 else ""
            if not qr_path:
                qr_path = client["out"](["account-hub", "--qr-png", f"linuxbox://pair?host={lan_ip}&http={hub_port}"])
            set_home_prop(home_win, "LinuxBoxHub.Url", str(parsed.get("pair_uri") or hub_url))
            set_home_prop(home_win, "LinuxBoxHub.QR", qr_path)
            qr_state.last_hub_url = hub_url
    except (OSError, RuntimeError, ValueError, KeyError, TypeError) as exc:
        xbmc.log(f"[service.linuxbox.accounts] hub QR error: {exc}", xbmc.LOGWARNING)
    finally:
        qr_state.qr_busy = False


def _sync_display_props(win: Any, display_json: str, last_sig: Any) -> Any:
    try:
        st = os.stat(display_json)
        sig = (getattr(st, "st_mtime_ns", int(st.st_mtime * 1e9)), st.st_size)
    except OSError:
        if last_sig is not None:
            win.clearProperty("LinuxBoxDisplay.TintColor")
            win.clearProperty("LinuxBoxDisplay.DimColor")
        return None
    if sig == last_sig:
        return sig
    try:
        data = json.loads(Path(display_json).read_text(encoding="utf-8", errors="ignore"))
        set_home_prop(win, "LinuxBoxDisplay.TintColor", data.get("tint_argb", ""))
        set_home_prop(win, "LinuxBoxDisplay.DimColor", data.get("dim_argb", ""))
    except (OSError, ValueError):
        pass
    return sig


def _prewarm_disney_cache(home_dir: Path, rpc: Any, proxy_port: int) -> None:
    """Warm up SlyGuy's catalog menu after cold boot settles so initial browse feels instant."""
    import sqlite3  # lazy import to avoid blocking Kodi startup

    db_path = home_dir / ".kodi/userdata/addon_data/script.module.slyguy/settings.db"
    if not db_path.is_file():
        return
    try:
        con = sqlite3.connect(f"file:{db_path}?mode=ro", uri=True, timeout=1.0)
        rows = con.execute(
            "SELECT key, value FROM settings WHERE key LIKE '%disney%' OR key LIKE 'userdata_%' LIMIT 4"
        ).fetchall()
        con.close()
        if not rows:
            return
    except (OSError, sqlite3.Error):
        return
    for _ in range(60):
        try:
            with socket.create_connection(("127.0.0.1", proxy_port), timeout=0.5):
                break
        except OSError:
            time.sleep(0.5)
    else:
        return
    with contextlib.suppress(OSError, ValueError, RuntimeError):
        active = rpc("Player.GetActivePlayers", timeout=3.0).get("result") or []
        busy_dlg = "Window.IsActive(okdialog) | Window.IsActive(yesnodialog) | Window.IsActive(busydialog)"
        if active or xbmc.getCondVisibility(busy_dlg):
            return
        rpc("Files.GetDirectory", {"directory": "plugin://slyguy.disney.plus/", "media": "video"}, timeout=20.0)


def _ui_cmd_worker(cmd_q: queue.Queue[list[str]], monitor: xbmc.Monitor) -> None:
    """Execute NotifyAll UI commands inside the persistent service without evicting video invokers."""
    from manager import dispatch_command

    while not monitor.abortRequested():
        try:
            args = cmd_q.get(timeout=0.5)
        except queue.Empty:
            continue
        try:
            dispatch_command(args)
        except (OSError, RuntimeError, ValueError, KeyError, TypeError) as exc:
            xbmc.log(f"[service.linuxbox.accounts] command dispatch error: {exc}", xbmc.LOGWARNING)


def _play_data_watcher(prompt_ctl: PlaybackPromptController, home_win: Any, monitor: xbmc.Monitor) -> None:
    """Capture SlyGuy play data cleanly: responsive when starting/playing, 1 Hz when idle."""
    while not monitor.abortRequested():
        with contextlib.suppress(OSError, RuntimeError, ValueError):
            prompt_ctl.capture_slyguy_play_data(home_win)
        busy_or_playing = xbmc.getCondVisibility(
            "Window.IsActive(busydialog) | Window.IsActive(busydialognocancel) | Player.HasVideo"
        )
        if monitor.waitForAbort(0.35 if busy_or_playing else 1.5):
            break


class _LinuxBoxMonitor(xbmc.Monitor):
    def __init__(self, prompt_ctl: PlaybackPromptController, cmd_q: queue.Queue[list[str]]) -> None:
        super().__init__()
        self._prompt_ctl = prompt_ctl
        self._cmd_q = cmd_q

    def onNotification(self, sender: str, method: str, data: str) -> None:
        if "upnext_data" in (method or "").lower():
            self._prompt_ctl.ingest_upnext_signal(data)
            return
        from manager import parse_notify_cmd

        args = parse_notify_cmd(method, data)
        if args:
            with contextlib.suppress(queue.Full):
                self._cmd_q.put_nowait(args)


def main() -> None:
    """Run main Kodi service event loop using SSOT paths and network ports."""
    consts = load_constants()
    net_cfg, paths_cfg, ir_cfg = consts.get("network") or {}, consts.get("paths") or {}, consts.get("ir") or {}
    hub_port = int(net_cfg.get("web_hub_port") or 8080)
    kodi_rpc_port = int(net_cfg.get("kodi_jsonrpc_port") or 8085)
    proxy_port = int(net_cfg.get("slyguy_proxy_port") or 8095)
    display_json = str(paths_cfg.get("display_json") or "/etc/linuxbox/display.json")
    perf_flag_path = str(paths_cfg.get("perf_hud_flag") or "/run/linuxbox-perf-hud.on")
    perf_json_path = str(paths_cfg.get("perf_hud_json") or "/run/linuxbox-perf-hud.json")
    ipc_default = str(Path(tempfile.gettempdir()) / "linuxbox-kodi-ipc")
    ipc_dir = Path(paths_cfg.get("kodi_ipc_dir") or ipc_default)
    action_file = Path(paths_cfg.get("kodi_action_file") or str(ipc_dir / "action.json"))
    activity_file = ipc_dir / "activity"
    active_poll_sec = max(0.1, float(ir_cfg.get("kodi_ipc_poll_ms") or 350) / 1000.0)
    with contextlib.suppress(OSError):
        ipc_dir.mkdir(parents=True, exist_ok=True)

    home_dir = resolve_home()
    client = create_daemon_client(str(paths_cfg.get("daemon_bin") or "/usr/local/bin/linuxbox-daemon"))
    rpc = create_kodi_rpc(kodi_rpc_port)
    track_ctl = create_track_tracker(rpc, home_dir / ".config/linuxbox/playback_prefs.json")
    prompt_ctl = PlaybackPromptController()
    cmd_q: queue.Queue[list[str]] = queue.Queue(maxsize=16)
    monitor = _LinuxBoxMonitor(prompt_ctl, cmd_q)
    home_win = xbmcgui.Window(10000)
    with contextlib.suppress(OSError, RuntimeError, ValueError):
        client["out"](["session-ctl", "loading-off"], timeout=2.0)
    threading.Thread(target=_ui_cmd_worker, args=(cmd_q, monitor), daemon=True).start()
    threading.Thread(target=_play_data_watcher, args=(prompt_ctl, home_win, monitor), daemon=True).start()

    qr_state = _QrState()
    state: dict[str, Any] = {
        "startup_ts": time.time(),
        "last_qr_key": None,
        "last_action_sig": None,
        "last_perf_sig": None,
        "last_disp_sig": None,
        "last_auth_sig": None,
        "last_activity": None,
        "prewarm_started": False,
    }
    while not monitor.abortRequested():
        now = time.time()
        if not state["prewarm_started"] and now - state["startup_ts"] >= 8.0:
            state["prewarm_started"] = True
            threading.Thread(target=_prewarm_disney_cache, args=(home_dir, rpc, proxy_port), daemon=True).start()
        if not qr_state.qr_busy and (
            (not qr_state.last_hub_url and now - state["startup_ts"] >= 1.0)
            or (qr_state.last_hub_url and now - qr_state.last_hub_refresh >= 30.0)
        ):
            qr_state.last_hub_refresh = now
            qr_state.qr_busy = True
            threading.Thread(
                target=_refresh_hub_qr_bg, args=(client, home_win, hub_port, qr_state), daemon=True
            ).start()
        state["last_disp_sig"] = _sync_display_props(home_win, display_json, state["last_disp_sig"])
        state["last_auth_sig"] = sync_auth_props(home_win, home_dir, client, state["last_auth_sig"])

        perf_flag = os.path.exists(perf_flag_path)
        try:
            if perf_flag:
                try:
                    st = os.stat(perf_json_path)
                    psig: Any = (getattr(st, "st_mtime_ns", int(st.st_mtime * 1e9)), st.st_size)
                except OSError:
                    psig = None
                if psig is None:
                    set_home_prop(home_win, "LinuxBoxPerf.Visible", "1")
                elif psig != state["last_perf_sig"]:
                    state["last_perf_sig"] = psig
                    pdata = json.loads(Path(perf_json_path).read_text(encoding="utf-8", errors="ignore"))
                    sync_perf_props(home_win, pdata if isinstance(pdata, dict) else {})
            elif state["last_perf_sig"] is not None or home_win.getProperty("LinuxBoxPerf.Visible"):
                clear_perf_props(home_win)
                state["last_perf_sig"] = None
        except (OSError, RuntimeError, ValueError, KeyError, TypeError) as exc:
            xbmc.log(f"[service.linuxbox.accounts] perf hud error: {exc}", xbmc.LOGWARNING)

        dialog_active = False
        try:
            busy_cond = "Window.IsActive(progressdialog) | Window.IsActive(okdialog) | Window.IsActive(yesnodialog)"
            dialog_active = xbmc.getCondVisibility(busy_cond)
            manual_qr = home_win.getProperty("LinuxBoxQR.Kind") == "manual"
            if dialog_active and not manual_qr:
                heading = xbmc.getInfoLabel("Control.GetLabel(1)") or ""
                body = xbmc.getInfoLabel("Control.GetLabel(9)") or ""
                cur_key = (heading, body, state["last_hub_url"])
                if cur_key != state["last_qr_key"]:
                    state["last_qr_key"] = cur_key
                    qr_args = [
                        "account-hub", "--home", str(home_dir), "--extract-login",
                        "--heading", heading, "--body", body, "--hub-url", state["last_hub_url"],
                    ]
                    raw = client["out"](qr_args)
                    parsed = json.loads(raw) if raw and raw != "null" else None
                    if isinstance(parsed, dict) and parsed.get("image_path"):
                        qr_props = (
                            ("Image", "image_path"), ("Url", "url"), ("Code", "code"),
                            ("Heading", "heading"), ("Hint", "hint"), ("Kind", "kind"),
                        )
                        for prop, k in qr_props:
                            set_home_prop(home_win, f"LinuxBoxQR.{prop}", parsed.get(k, ""))
                    else:
                        clear_qr_props(home_win)
            elif not dialog_active and state["last_qr_key"] is not None and not manual_qr:
                clear_qr_props(home_win)
                client["out"](["account-hub", "--clear-qr"], timeout=2.0)
                state["last_qr_key"] = None
        except (OSError, RuntimeError, ValueError, KeyError, TypeError) as exc:
            xbmc.log(f"[service.linuxbox.accounts] QR monitor error: {exc}", xbmc.LOGWARNING)

        try:
            if action_file.is_file():
                st = action_file.stat()
                raw = action_file.read_text(encoding="utf-8", errors="ignore")
                sig = (getattr(st, "st_mtime_ns", int(st.st_mtime * 1e9)), st.st_size, raw)
                with contextlib.suppress(OSError):
                    action_file.unlink()
                if sig != state["last_action_sig"]:
                    state["last_action_sig"] = sig
                    act = json.loads(raw)
                    action_kind = str(act.get("action") or "").strip().lower()
                    sid = str(act.get("service_id") or "").strip().lower()
                    msg = str(act.get("label", "")).strip()
                    if action_kind in ("connect_service", "open_service") and sid:
                        sub_cmd = "connect" if action_kind == "connect_service" else "open"
                        if msg:
                            xbmcgui.Dialog().notification("LinuxBox", msg, xbmcgui.NOTIFICATION_INFO, 2500)
                        with contextlib.suppress(queue.Full):
                            cmd_q.put_nowait([sub_cmd, sid])
                    else:
                        builtins_raw = [str(b or "").strip() for b in (act.get("builtins") or [])]
                        seq = [b for b in builtins_raw if b]
                        if not seq:
                            single = str(act.get("builtin", "") or "").strip()
                            seq = [single] if single else []
                        if seq:
                            if msg:
                                xbmcgui.Dialog().notification("LinuxBox", msg, xbmcgui.NOTIFICATION_INFO, 2500)
                            explicit_aid = str(act.get("addon_id") or "").strip()
                            for idx, cmd_builtin in enumerate(seq):
                                target_aid = explicit_aid or extract_plugin_addon_id(cmd_builtin)
                                if target_aid:
                                    ensure_addon_enabled(rpc, target_aid)
                                xbmc.executebuiltin(cmd_builtin)
                                if idx + 1 < len(seq) and monitor.waitForAbort(0.8):
                                    break
        except (OSError, RuntimeError, ValueError, KeyError, TypeError) as exc:
            xbmc.log(f"[service.linuxbox.accounts] action dispatch error: {exc}", xbmc.LOGWARNING)

        kb_active = bool(xbmc.getCondVisibility("Window.IsActive(virtualkeyboard)"))
        with contextlib.suppress(OSError, RuntimeError, ValueError, KeyError, TypeError):
            if not dialog_active and not kb_active and xbmc.getCondVisibility("Player.HasVideo"):
                track_ctl["tick"]((xbmc.getInfoLabel("Player.Filenameandpath") or "").strip())
            elif not xbmc.getCondVisibility("Player.HasVideo"):
                track_ctl["reset"]()

        try:
            prompt_ctl.tick(home_win, dialog_active or kb_active)
        except (OSError, RuntimeError, ValueError, KeyError, TypeError) as exc:
            xbmc.log(f"[service.linuxbox.accounts] playback prompt error: {exc}", xbmc.LOGWARNING)

        busy_starting = xbmc.getCondVisibility(
            "Window.IsActive(busydialog) | Window.IsActive(busydialognocancel) | Player.Caching"
        )
        try:
            if busy_starting:
                cur_act = "loading"
            elif xbmc.getCondVisibility("Player.HasMedia"):
                cur_act = "paused" if xbmc.getCondVisibility("Player.Paused") else "playing"
            elif xbmc.getCondVisibility("System.ScreenSaverActive"):
                cur_act = "idle"
            else:
                cur_act = "active"
            if cur_act != state["last_activity"]:
                activity_file.write_text(cur_act + "\n", encoding="utf-8")
                state["last_activity"] = cur_act
        except OSError:
            pass
        idle_sec = max(0.35, min(active_poll_sec, 0.50))
        urgent = perf_flag or dialog_active or kb_active
        sleep_sec = 0.25 if busy_starting else (active_poll_sec if urgent else idle_sec)
        if monitor.waitForAbort(sleep_sec):
            break
    with contextlib.suppress(OSError):
        activity_file.write_text("idle\n", encoding="utf-8")


if __name__ == "__main__":
    main()
