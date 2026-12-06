"""Thin Kodi RunScript and NotifyAll command dispatcher with lazy UI module imports."""

from __future__ import annotations

import json
import sys

from bridge_common import clean_user_error, parse_json_object, resolve_home

# Backwards-compatible aliases exercised by host Python unit tests.
_parse_json_object = parse_json_object
_clean_user_error = clean_user_error


def parse_notify_cmd(method: str, raw_data: str = "") -> list[str]:
    """Extract command arguments from NotifyAll (`Other.cmd:*` or `Other.linuxbox_cmd`)."""
    meth = str(method or "").strip()
    if "cmd:" in meth:
        payload = meth.split("cmd:", 1)[1].strip()
        return [p for p in payload.split(":") if p]
    if meth.lower().endswith("linuxbox_cmd"):
        if not raw_data:
            return []
        try:
            parsed = json.loads(raw_data)
        except ValueError:
            return [p for p in str(raw_data).strip().split(":") if p]
        if isinstance(parsed, list):
            return [str(x) for x in parsed if str(x)]
        if isinstance(parsed, dict):
            if isinstance(parsed.get("args"), list):
                return [str(x) for x in parsed["args"] if str(x)]
            if isinstance(parsed.get("cmd"), str):
                return [p for p in parsed["cmd"].split(":") if p]
    return []


def dispatch_command(args: list[str]) -> None:
    """Dispatch CLI/NotifyAll arguments lazily to accounts UI or system controls."""
    cmd = (args[0] if args else "status").strip().lower()
    if cmd == "mode":
        from system_ui import run_mode_switch

        run_mode_switch(args[1].strip().lower() if len(args) >= 2 else "pcbox")
        return
    if cmd == "perf_hud_toggle":
        from system_ui import run_perf_hud_toggle

        run_perf_hud_toggle()
        return
    if cmd == "display_menu":
        from system_ui import run_display_menu

        run_display_menu()
        return
    if cmd == "player_menu":
        from system_ui import run_player_menu

        run_player_menu()
        return
    if cmd == "addon_settings" and len(args) >= 2:
        import xbmc
        from bridge_common import create_kodi_rpc, ensure_addon_enabled, load_constants

        aid = args[1].strip()
        if aid and all(c.isalnum() or c in "._-" for c in aid):
            port = int((load_constants().get("network") or {}).get("kodi_jsonrpc_port") or 8085)
            ensure_addon_enabled(create_kodi_rpc(port), aid)
            xbmc.executebuiltin(f"Addon.OpenSettings({aid})")
        return

    home_dir = resolve_home()
    if cmd == "open" and len(args) >= 2:
        from accounts_ui import run_open_service

        run_open_service(home_dir, args[1].strip().lower(), args[2] if len(args) >= 3 else "")
    elif cmd == "connect" and len(args) >= 2:
        from accounts_ui import run_connect

        run_connect(home_dir, args[1].strip().lower())
    elif cmd == "remote_mapper":
        from system_ui import run_remote_mapper

        run_remote_mapper()
    elif cmd == "dev_mode":
        from system_ui import run_dev_mode

        run_dev_mode(home_dir)
    elif cmd == "wifi_menu":
        from wifi_ui import run_wifi_menu

        run_wifi_menu()
    else:
        from accounts_ui import run_status
        from system_ui import run_dev_mode, run_remote_mapper

        run_status(home_dir, run_remote_mapper, run_dev_mode)


def main() -> None:
    """Entrypoint for Kodi RunScript(service.linuxbox.accounts, ...)."""
    dispatch_command(sys.argv[1:])


if __name__ == "__main__":
    main()
