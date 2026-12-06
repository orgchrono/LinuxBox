"""Kodi TV wizard for Wi-Fi network scanning, credential entry, and connection management."""

from __future__ import annotations

import contextlib
import subprocess
from typing import Any

import xbmc
import xbmcgui
from bridge_common import (
    clean_user_error,
    create_i18n,
    daemon_bin_path,
    parse_json_object,
    root_cmd,
    run_root_json,
)


def _wifi_cmd(*args: str) -> list[str]:
    return [daemon_bin_path(), "wifi-ctl", *args]


def _connect_with_stdin(ssid: str, password: str, is_open: bool) -> tuple[int, dict[str, Any], str]:
    args = ["wifi-ctl", "connect", "--ssid", ssid]
    if is_open:
        args.append("--open")
    else:
        args.append("--password-stdin")
    try:
        res = subprocess.run(
            root_cmd([daemon_bin_path(), *args]),
            input="" if is_open else f"{password}\n",
            capture_output=True,
            text=True,
            timeout=28.0,
        )
        parsed = parse_json_object(res.stdout)
        return res.returncode, (parsed if parsed is not None else {"ok": False}), res.stderr
    except (OSError, subprocess.SubprocessError) as exc:
        return 1, {"ok": False, "error": str(exc)}, str(exc)


def _scan_with_progress(title: str, scanning_msg: str) -> dict[str, Any]:
    prog = xbmcgui.DialogProgress()
    prog.create(title, scanning_msg)
    prog.update(35, scanning_msg)
    try:
        rc, data, err = run_root_json(_wifi_cmd("scan"), timeout=18.0)
        if rc != 0 and not isinstance(data, dict):
            return {"error": err}
        return data if isinstance(data, dict) else {}
    finally:
        with contextlib.suppress(RuntimeError, OSError):
            prog.close()


def _format_network_row(net: dict[str, Any], open_tag: str) -> str:
    ssid = str(net.get("ssid") or "")
    sig = int(net.get("signal") or 0)
    sec = open_tag if net.get("open") else str(net.get("security") or "WPA2")
    prefix = "* " if net.get("in_use") else ""
    return f"{prefix}{ssid}  [{sig}% • {sec}]"


def _handle_missing_adapter(dlg: Any, st: dict[str, Any], title: str, t: Any) -> bool:
    lines = []
    if st.get("ethernet_connected"):
        iface = str(st.get("ethernet_device") or "eth0")
        ip = str(st.get("ethernet_ip") or "--")
        lines.append(t("accounts", "wifi_eth_row", iface=iface, ip=ip))
    lines.append(t("accounts", "wifi_no_adapter"))
    if str(st.get("hint_code") or "") == "ssv6051_kernel_unsupported":
        lines.append(t("accounts", "wifi_ssv_hint"))
    opts = [t("accounts", "wifi_rescan"), *lines]
    idx = dlg.select(title, opts)
    return idx == 0


def run_wifi_menu() -> None:
    """Interactive TV menu for Wi-Fi detection, scanning, WPA2 login, and status."""
    t = create_i18n()
    title = t("accounts", "wifi_title")
    dlg = xbmcgui.Dialog()
    first = True

    while True:
        st = (
            _scan_with_progress(title, t("accounts", "wifi_scanning"))
            if first
            else run_root_json(_wifi_cmd("status"), timeout=8.0)[1]
        )
        first = False
        if not isinstance(st, dict) or not st:
            dlg.ok(title, t("accounts", "service_unavailable"))
            return
        if not st.get("wifi_hw_present"):
            if _handle_missing_adapter(dlg, st, title, t):
                st = _scan_with_progress(title, t("accounts", "wifi_scanning"))
                if not isinstance(st, dict) or not st.get("wifi_hw_present"):
                    continue
            else:
                return

        items: list[str] = []
        actions: list[tuple[str, Any]] = []
        active_ssid = str(st.get("active_ssid") or "").strip()
        if active_ssid:
            ip = str(st.get("wifi_ip") or "--")
            items.append(f"* {t('accounts', 'wifi_connected_row', ssid=active_ssid, ip=ip)}")
            actions.append(("disconnect", active_ssid))
        elif st.get("ethernet_connected"):
            iface = str(st.get("ethernet_device") or "eth0")
            items.append(t("accounts", "wifi_eth_row", iface=iface, ip=str(st.get("ethernet_ip") or "--")))
            actions.append(("noop", None))

        raw_nets = st.get("networks")
        nets: list[Any] = raw_nets if isinstance(raw_nets, list) else []
        open_tag = t("accounts", "wifi_open_tag")
        for net in nets:
            if isinstance(net, dict) and net.get("ssid"):
                items.append(_format_network_row(net, open_tag))
                actions.append(("connect", net))
        items.append(t("accounts", "wifi_rescan"))
        actions.append(("rescan", None))
        if active_ssid:
            items.append(t("accounts", "wifi_forget", ssid=active_ssid))
            actions.append(("forget", active_ssid))

        idx = dlg.select(title, items)
        if idx < 0:
            return
        act, payload = actions[idx]
        if act == "rescan":
            first = True
        elif act == "disconnect":
            run_root_json(_wifi_cmd("disconnect"), timeout=12.0)
        elif act == "forget" and payload:
            run_root_json(_wifi_cmd("forget", "--ssid", str(payload)), timeout=10.0)
        elif act == "connect" and isinstance(payload, dict):
            ssid = str(payload.get("ssid") or "")
            is_open = bool(payload.get("open"))
            pw = ""
            if not is_open:
                pw = str(
                    dlg.input(
                        t("accounts", "wifi_pass_prompt", ssid=ssid),
                        "",
                        type=getattr(xbmcgui, "INPUT_ALPHANUM", 0),
                        option=getattr(xbmcgui, "ALPHANUM_HIDE_INPUT", 2),
                    )
                    or ""
                )
                if not pw:
                    continue
            dlg.notification("LinuxBox", t("accounts", "wifi_connecting", ssid=ssid), xbmcgui.NOTIFICATION_INFO, 2000)
            rc, res, err = _connect_with_stdin(ssid, pw, is_open)
            if rc == 0 and res.get("ok"):
                dlg.notification(
                    "LinuxBox",
                    t("accounts", "wifi_connected_ok", ssid=ssid),
                    xbmcgui.NOTIFICATION_INFO,
                    2500,
                )
            else:
                reason = clean_user_error(str(res.get("error") or err or "nmcli"), "nmcli")
                dlg.ok(title, t("accounts", "wifi_connect_fail", err=reason))
            xbmc.sleep(250)
