"""Kodi dialogs for Streaming Accounts status and direct native add-on launchers."""

from __future__ import annotations

import contextlib
import json
import os
import time
from pathlib import Path
from typing import Any

import xbmc
import xbmcgui
from bridge_common import (
    clean_user_error,
    clear_qr_props,
    create_daemon_client,
    create_i18n,
    create_kodi_rpc,
    detect_lan_ip,
    ensure_addon_enabled,
    load_constants,
    set_home_prop,
)


def default_hub_url(status: dict[str, Any] | None = None) -> str:
    """Resolve LAN Web Hub /accounts URL from status payload or SSOT port."""
    if isinstance(status, dict):
        hub_url = str(status.get("hub_url") or "").strip()
        if hub_url:
            return hub_url
    port = int((load_constants().get("network") or {}).get("web_hub_port") or 8080)
    return f"http://{detect_lan_ip()}:{port}/accounts"


def fetch_status(client: dict[str, Any], home_dir: Any, no_rpc: bool = True) -> dict[str, Any]:
    """Query native streaming account connection status from linuxbox-daemon."""
    cmd = ["account-hub", "--home", str(home_dir), "--status-json"]
    if no_rpc:
        cmd.append("--no-rpc")
    rc, st, err = client["json"](cmd, timeout=8.0)
    if isinstance(st, dict) and "services" in st:
        return st
    return {
        "error": st.get("error") or err or f"rc={rc}",
        "services": [],
    }


def _find_service(status: dict[str, Any], service_id: str) -> dict[str, Any] | None:
    for svc in status.get("services") or []:
        if isinstance(svc, dict) and svc.get("id") == service_id:
            return svc
    return None


def _clear_stale_prime_lock(home_dir: Any) -> None:
    """Reset stale Amazon VOD loginlock flag when no modal input is active."""
    lock_path = Path(home_dir) / ".kodi/userdata/addon_data/plugin.video.amazon-test/config/loginlock"
    if not lock_path.is_file():
        return
    if xbmc.getCondVisibility(
        "Window.IsActive(virtualkeyboard) | Window.IsActive(okdialog) | Window.IsActive(progressdialog)"
    ):
        return
    with contextlib.suppress(OSError):
        if lock_path.read_text(encoding="utf-8", errors="ignore").strip().lower() == "true":
            lock_path.write_text("false", encoding="utf-8")


def _wait_youtube_signed_out(home_dir: Any, timeout_sec: float = 6.0) -> None:
    """Wait briefly for YouTube sign/out to clear cached OAuth slots before re-login."""
    am_path = Path(home_dir) / ".kodi/userdata/addon_data/plugin.video.youtube/access_manager.json"
    deadline = time.monotonic() + max(0.5, timeout_sec)
    while time.monotonic() < deadline:
        with contextlib.suppress(OSError, ValueError):
            if not am_path.is_file():
                return
            data = json.loads(am_path.read_text(encoding="utf-8", errors="ignore"))
            raw_am = data.get("access_manager") if isinstance(data, dict) else None
            am = raw_am if isinstance(raw_am, dict) else {}
            cur = str(am.get("current_user", "0"))
            raw_users = am.get("users")
            users = raw_users if isinstance(raw_users, dict) else {}
            raw_user = users.get(cur)
            user = raw_user if isinstance(raw_user, dict) else {}
            tokens = str(user.get("access_token") or "").replace("|", "").strip()
            if not tokens:
                return
        xbmc.sleep(250)


def _run_youtube_connect(home_dir: Any, svc: dict[str, Any]) -> None:
    """Launch YouTube OAuth when tokens are missing, or open YouTube Home idempotently."""
    raw_yt = svc.get("youtube_state")
    yt = raw_yt if isinstance(raw_yt, dict) else {}
    if bool(svc.get("connected")) or bool(yt.get("oauth_ready")):
        open_cmd = str(svc.get("open_builtin", "")).strip() or 'ActivateWindow(10025,"plugin://plugin.video.youtube/",return)'
        xbmc.executebuiltin(open_cmd)
        return
    missing = yt.get("missing_slots") if isinstance(yt.get("missing_slots"), list) else []
    api_ready = bool(yt.get("api_v3_ready"))
    if missing:
        xbmc.executebuiltin("RunPlugin(plugin://plugin.video.youtube/sign/in/)")
        return

    t = create_i18n()
    if not api_ready:
        options = [
            ("api_settings", t("accounts", "yt_opt_api_settings")),
            ("relogin", t("accounts", "yt_opt_relogin")),
            ("free", t("accounts", "yt_opt_free")),
            ("open_official", t("accounts", "yt_opt_open_official")),
        ]
    else:
        options = [
            ("open_official", t("accounts", "yt_opt_open_official")),
            ("relogin", t("accounts", "yt_opt_relogin")),
            ("api_settings", t("accounts", "yt_opt_api_settings")),
        ]
    idx = xbmcgui.Dialog().select(t("accounts", "yt_dialog_title"), [lbl for _, lbl in options])
    if idx < 0:
        return
    choice = options[idx][0]
    if choice == "api_settings":
        xbmc.executebuiltin("Addon.OpenSettings(plugin.video.youtube)")
    elif choice == "relogin":
        xbmc.executebuiltin("RunPlugin(plugin://plugin.video.youtube/sign/out/?confirmed=true)")
        _wait_youtube_signed_out(home_dir)
        xbmc.executebuiltin("RunPlugin(plugin://plugin.video.youtube/sign/in/)")
    elif choice == "free":
        xbmc.executebuiltin('ActivateWindow(10025,"plugin://plugin.video.linuxbox.ytfree/",return)')
    elif choice == "open_official":
        xbmc.executebuiltin('ActivateWindow(10025,"plugin://plugin.video.youtube/",return)')


def _prepare_service(home_dir: Any, service_id: str) -> tuple[dict[str, Any], str] | None:
    """Resolve streaming service metadata and ensure its Kodi add-on is enabled."""
    client = create_daemon_client()
    rpc = create_kodi_rpc()
    svc = _find_service(fetch_status(client, home_dir), service_id)
    if svc is None:
        return None
    if service_id == "prime":
        _clear_stale_prime_lock(home_dir)
    addon_id = str(svc.get("addon_id", "")).strip()
    if addon_id:
        ensure_addon_enabled(rpc, addon_id)
    return svc, addon_id


def run_open_service(home_dir: Any, service_id: str, subpath: str = "") -> None:
    """Enable and open a streaming service add-on directly inside Kodi."""
    prepared = _prepare_service(home_dir, service_id)
    if prepared is None:
        return
    svc, addon_id = prepared
    clean_sub = (subpath or "").lstrip("/")
    if clean_sub and addon_id:
        xbmc.executebuiltin(f'ActivateWindow(10025,"plugin://{addon_id}/{clean_sub}",return)')
        return
    open_cmd = str(svc.get("open_builtin", "")).strip()
    if open_cmd:
        xbmc.executebuiltin(open_cmd)


def _run_netflix_connect(home_dir: Any, svc: dict[str, Any]) -> None:
    """Show self-contained guided Netflix steps with side QR panel without external README pointers."""
    open_cmd = str(svc.get("open_builtin", "")).strip()
    if bool(svc.get("connected")) and open_cmd:
        xbmc.executebuiltin(open_cmd)
        return
    t = create_i18n()
    client = create_daemon_client()
    hub_url = default_hub_url(fetch_status(client, home_dir))
    dlg = xbmcgui.Dialog()
    idx = dlg.select(
        t("netflix", "auth_title"),
        [t("netflix", "auth_opt_qr"), t("netflix", "auth_opt_check"), t("netflix", "auth_opt_manual")],
    )
    if idx < 0:
        return
    if idx == 0:
        home_win = xbmcgui.Window(10000)
        qr_img = client["out"](["account-hub", "--qr-png", hub_url])
        if qr_img:
            set_home_prop(home_win, "LinuxBoxQR.Image", qr_img)
            set_home_prop(home_win, "LinuxBoxQR.Url", hub_url)
            set_home_prop(home_win, "LinuxBoxQR.Code", "NETFLIX")
            set_home_prop(home_win, "LinuxBoxQR.Heading", t("netflix", "qr_heading"))
            set_home_prop(home_win, "LinuxBoxQR.Hint", t("netflix", "qr_hint"))
            set_home_prop(home_win, "LinuxBoxQR.Kind", "manual")
        try:
            proceed = dlg.yesno(t("netflix", "qr_heading"), t("netflix", "no_key_alert", url=hub_url))
        finally:
            clear_qr_props(home_win)
        if not proceed:
            return
    if open_cmd:
        xbmc.executebuiltin(open_cmd)


def run_connect(home_dir: Any, service_id: str) -> None:
    """Open the service add-on's native TV login or entry flow directly."""
    prepared = _prepare_service(home_dir, service_id)
    if prepared is None:
        return
    svc, _addon_id = prepared
    if service_id == "youtube":
        _run_youtube_connect(home_dir, svc)
        return
    if service_id == "netflix":
        _run_netflix_connect(home_dir, svc)
        return
    target = (
        str(svc.get("open_builtin", ""))
        if svc.get("auth_kind") == "free"
        else str(svc.get("login_builtin", "") or svc.get("open_builtin", ""))
    ).strip()
    if target:
        xbmc.executebuiltin(target)


def run_status(home_dir: Any, on_remote_mapper: Any, on_dev_mode: Any) -> None:
    """Display Streaming Accounts status dialog and launch native add-on logins on select."""
    client = create_daemon_client()
    t = create_i18n()
    status = fetch_status(client, home_dir)
    services = status.get("services") or []
    if not services:
        xbmc.log(f"[LinuxBoxAccounts] status error: {status.get('error', '')}", xbmc.LOGWARNING)
        xbmcgui.Dialog().ok(
            "LinuxBox",
            clean_user_error(status.get("error"), t("accounts", "accounts_status_err")),
        )
        return

    items: list[str] = []
    actions: list[tuple[str, str]] = []
    for svc in services:
        st = svc.get("status")
        if st == "connected":
            acc = svc.get("account_label")
            tag = (
                f"[{t('accounts', 'status_connected_acc', account=acc)}]"
                if acc
                else f"[{t('accounts', 'status_connected')}]"
            )
        elif st == "partial":
            tag = f"[{svc.get('detail') or t('accounts', 'status_partial')}]"
        elif st == "free":
            tag = f"[{t('accounts', 'status_free')}]"
        elif st == "not_installed":
            tag = f"[{t('accounts', 'status_not_installed')}]"
        else:
            tag = f"[{t('accounts', 'status_disconnected')}]"
        items.append(f"{svc['name']}  {tag}")
        actions.append(("connect", str(svc["id"])))

    items.extend([t("ir", "remote_mapper_label"), t("ir", "dev_mode_label")])
    actions.extend([("remote_mapper", ""), ("dev_mode", "")])

    idx = xbmcgui.Dialog().select(t("accounts", "header"), items)
    if idx < 0:
        return
    kind, target = actions[idx]
    if kind == "remote_mapper":
        on_remote_mapper()
    elif kind == "dev_mode":
        on_dev_mode(home_dir)
    elif kind == "connect":
        run_connect(home_dir, target)


def sync_auth_props(home_win: Any, home_dir: Any, client: dict[str, Any], last_sig: Any) -> Any:
    """Sync LinuxBoxAuth.{YouTube,Disney,Netflix} Home properties when credential files change."""
    ad = Path(home_dir) / ".kodi/userdata/addon_data"
    probes = (
        ad / "plugin.video.youtube/access_manager.json",
        ad / "script.module.slyguy/settings.db",
        ad / "plugin.video.netflix/database/nf_local.sqlite3",
    )
    sig_parts: list[Any] = []
    for p in probes:
        try:
            st = os.stat(p)
            sig_parts.append((getattr(st, "st_mtime_ns", int(st.st_mtime * 1e9)), st.st_size))
        except OSError:
            sig_parts.append(None)
    sig = tuple(sig_parts)
    if sig == last_sig:
        return last_sig
    st_json = fetch_status(client, home_dir)
    for sid, prop in (("youtube", "YouTube"), ("disney", "Disney"), ("netflix", "Netflix")):
        svc = _find_service(st_json, sid)
        set_home_prop(home_win, f"LinuxBoxAuth.{prop}", "1" if (svc and svc.get("connected")) else "")
    return sig


def sync_login_qr_props(
    home_win: Any,
    home_dir: Any,
    client: dict[str, Any],
    hub_url: str,
    last_qr_key: Any,
    dialog_active: bool,
) -> Any:
    """Extract active device login URLs/codes into LinuxBoxQR.* properties cleanly."""
    manual_qr = home_win.getProperty("LinuxBoxQR.Kind") == "manual"
    if dialog_active and not manual_qr:
        heading = xbmc.getInfoLabel("Control.GetLabel(1)") or ""
        body = xbmc.getInfoLabel("Control.GetLabel(9)") or ""
        cur_key = (heading, body, hub_url)
        if cur_key != last_qr_key:
            qr_args = [
                "account-hub", "--home", str(home_dir), "--extract-login",
                "--heading", heading, "--body", body, "--hub-url", hub_url,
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
        return cur_key
    if not dialog_active and last_qr_key is not None and not manual_qr:
        clear_qr_props(home_win)
        client["out"](["account-hub", "--clear-qr"], timeout=2.0)
        return None
    return last_qr_key
