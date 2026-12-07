"""Unit tests for NotifyAll command parsing and lazy RunScript dispatch in service.linuxbox.accounts."""

from __future__ import annotations

import json
import sys
import tempfile
import types
import unittest
from pathlib import Path
from typing import Any
from unittest import mock

ADDON_DIR = Path(__file__).resolve().parents[2] / "assets" / "kodi" / "addons" / "service.linuxbox.accounts"


def _fake_module(name: str, **attrs: Any) -> types.ModuleType:
    mod = types.ModuleType(name)
    for key, val in attrs.items():
        setattr(mod, key, val)
    return mod


def _load_manager() -> tuple[Any, dict[str, types.ModuleType | None], list[str]]:
    old_mods: dict[str, types.ModuleType | None] = {
        k: sys.modules.get(k)
        for k in ("xbmc", "xbmcgui", "xbmcaddon", "bridge_common", "manager", "system_ui", "accounts_ui")
    }
    sys.modules["xbmc"] = _fake_module("xbmc", LOGWARNING=2, log=lambda *_a: None)
    sys.modules["xbmcgui"] = _fake_module("xbmcgui")
    sys.modules["xbmcaddon"] = _fake_module("xbmcaddon")
    old_path = list(sys.path)
    sys.path.insert(0, str(ADDON_DIR))
    sys.modules.pop("bridge_common", None)
    sys.modules.pop("manager", None)
    sys.modules.pop("accounts_ui", None)
    import manager
    return manager, old_mods, old_path


def _restore(old_mods: dict[str, types.ModuleType | None], old_path: list[str]) -> None:
    sys.path[:] = old_path
    for k, v in old_mods.items():
        if v is None:
            sys.modules.pop(k, None)
        else:
            sys.modules[k] = v


class TestAccountsManagerDispatch(unittest.TestCase):
    def test_parse_notify_cmd_supports_builtin_and_jsonrpc(self) -> None:
        manager, old_mods, old_path = _load_manager()
        try:
            self.assertEqual(manager.parse_notify_cmd("Other.cmd:player_menu"), ["player_menu"])
            self.assertEqual(
                manager.parse_notify_cmd("Other.cmd:open:netflix:directory/video_list/continueWatching/"),
                ["open", "netflix", "directory/video_list/continueWatching/"],
            )
            self.assertEqual(manager.parse_notify_cmd("linuxbox.linuxbox_cmd", '["remote_mapper"]'), ["remote_mapper"])
            self.assertEqual(manager.parse_notify_cmd("Other.linuxbox_cmd", '{"cmd":"mode:pcbox"}'), ["mode", "pcbox"])
            self.assertEqual(manager.parse_notify_cmd("GUI.OnScreensaverActivated", "{}"), [])
        finally:
            _restore(old_mods, old_path)

    def test_dispatch_command_lazily_imports_only_needed_ui_module(self) -> None:
        manager, old_mods, old_path = _load_manager()
        called: list[str] = []
        try:
            sys.modules["system_ui"] = _fake_module(
                "system_ui",
                run_player_menu=lambda: called.append("player_menu"),
                run_mode_switch=lambda m: called.append(f"mode:{m}"),
                run_perf_hud_toggle=lambda: None,
                run_display_menu=lambda: None,
                run_remote_mapper=lambda: None,
                run_dev_mode=lambda _h: None,
            )
            sys.modules.pop("accounts_ui", None)
            manager.dispatch_command(["player_menu"])
            manager.dispatch_command(["mode", "pcbox"])
            self.assertEqual(called, ["player_menu", "mode:pcbox"])
            self.assertNotIn("accounts_ui", sys.modules)
        finally:
            _restore(old_mods, old_path)

    def test_extract_plugin_addon_id_handles_all_builtin_forms(self) -> None:
        _manager, old_mods, old_path = _load_manager()
        try:
            import bridge_common

            self.assertEqual(
                bridge_common.extract_plugin_addon_id("RunPlugin(plugin://plugin.video.youtube/sign/in/)"),
                "plugin.video.youtube",
            )
            self.assertEqual(
                bridge_common.extract_plugin_addon_id('ActivateWindow(10025,"plugin://plugin.video.netflix/",return)'),
                "plugin.video.netflix",
            )
            self.assertEqual(
                bridge_common.extract_plugin_addon_id("PlayMedia(plugin://plugin.video.youtube/play/?video_id=abc12345678)"),
                "plugin.video.youtube",
            )
            self.assertEqual(bridge_common.extract_plugin_addon_id("Addon.OpenSettings(plugin.video.youtube)"), "")
        finally:
            _restore(old_mods, old_path)

    def test_ensure_addon_enabled_activates_slyguy_parent_and_waits_for_netflix(self) -> None:
        _manager, old_mods, old_path = _load_manager()
        enabled_calls: list[str] = []
        poll_count = {"n": 0}
        try:
            class _FakeWin:
                def __init__(self, _wid: int = 10000) -> None:
                    pass

                def getProperty(self, key: str) -> str:
                    if key == "netflix_Master_user_service_status":
                        poll_count["n"] += 1
                        return '{"status":"running"}' if poll_count["n"] >= 2 else '{"status":"startup"}'
                    return ""

            sys.modules["xbmcgui"] = _fake_module("xbmcgui", Window=_FakeWin)
            import bridge_common

            enabled_set = {"plugin.video.netflix": False, "script.module.slyguy": False, "slyguy.max": False}

            def fake_rpc(method: str, params: dict[str, Any] | None = None) -> dict[str, Any]:
                p = params or {}
                if method == "Addons.GetAddonDetails":
                    return {"result": {"addon": {"enabled": enabled_set.get(str(p.get("addonid")), False)}}}
                if method == "Addons.SetAddonEnabled":
                    aid = str(p.get("addonid"))
                    enabled_set[aid] = bool(p.get("enabled"))
                    enabled_calls.append(aid)
                    return {"result": "OK"}
                if method == "Profiles.GetCurrentProfile":
                    return {"result": {"label": "Master user"}}
                return {}

            with mock.patch.object(bridge_common.time, "sleep", return_value=None):
                bridge_common.ensure_addon_enabled(fake_rpc, "slyguy.max")
                self.assertEqual(enabled_calls, ["script.module.slyguy", "slyguy.max"])

                enabled_calls.clear()
                bridge_common.ensure_addon_enabled(fake_rpc, "plugin.video.netflix")
                self.assertEqual(enabled_calls, ["plugin.video.netflix"])
                self.assertGreaterEqual(poll_count["n"], 2)
        finally:
            _restore(old_mods, old_path)

    def test_clear_stale_prime_lock_resets_true_when_no_modal(self) -> None:
        _manager, old_mods, old_path = _load_manager()
        try:
            modal_state = {"open": True}
            sys.modules["xbmc"] = _fake_module(
                "xbmc",
                LOGWARNING=2,
                log=lambda *_a: None,
                getCondVisibility=lambda _cond: modal_state["open"],
            )
            import accounts_ui

            with tempfile.TemporaryDirectory() as td:
                lock_file = Path(td) / ".kodi/userdata/addon_data/plugin.video.amazon-test/config/loginlock"
                lock_file.parent.mkdir(parents=True, exist_ok=True)
                lock_file.write_text("true", encoding="utf-8")

                accounts_ui._clear_stale_prime_lock(Path(td))
                self.assertEqual(lock_file.read_text(encoding="utf-8"), "true")

                modal_state["open"] = False
                accounts_ui._clear_stale_prime_lock(Path(td))
                self.assertEqual(lock_file.read_text(encoding="utf-8"), "false")
        finally:
            _restore(old_mods, old_path)

    def test_run_connect_youtube_routes_direct_or_native_dialog(self) -> None:
        _manager, old_mods, old_path = _load_manager()
        builtins: list[str] = []
        choice = {"idx": 1}
        try:
            with tempfile.TemporaryDirectory() as td:
                am_file = Path(td) / ".kodi/userdata/addon_data/plugin.video.youtube/access_manager.json"
                am_file.parent.mkdir(parents=True, exist_ok=True)
                am_file.write_text(
                    json.dumps({"access_manager": {"current_user": 0, "users": {"0": {"access_token": "tok||vr"}}}}),
                    encoding="utf-8",
                )

                def fake_exec(cmd: str) -> None:
                    builtins.append(cmd)
                    if "sign/out" in cmd:
                        am_file.write_text(
                            json.dumps({"access_manager": {"current_user": 0, "users": {"0": {"access_token": "||"}}}}),
                            encoding="utf-8",
                        )

                class _FakeDialog:
                    def select(self, _title: str, _items: list[str]) -> int:
                        return choice["idx"]

                sys.modules["xbmc"] = _fake_module(
                    "xbmc",
                    LOGWARNING=2,
                    ISO_639_1=0,
                    log=lambda *_a: None,
                    sleep=lambda _ms: None,
                    executebuiltin=fake_exec,
                    getLanguage=lambda *_a: "pt",
                )
                sys.modules["xbmcgui"] = _fake_module("xbmcgui", Dialog=_FakeDialog)
                import accounts_ui
                import bridge_common

                svc_missing = {
                    "id": "youtube",
                    "addon_id": "plugin.video.youtube",
                    "youtube_state": {"api_v3_ready": False, "missing_slots": ["tv", "vr"]},
                }
                svc_partial_full_slots = {
                    "id": "youtube",
                    "addon_id": "plugin.video.youtube",
                    "youtube_state": {"api_v3_ready": False, "missing_slots": []},
                }
                with (
                    mock.patch.object(bridge_common, "xbmc", sys.modules["xbmc"]),
                    mock.patch.multiple(
                        accounts_ui,
                        create_daemon_client=lambda *_a: {"out": lambda *_args: "", "json": lambda *_args: (0, {}, "")},
                        create_kodi_rpc=lambda *_a: (lambda *_args: {}),
                        ensure_addon_enabled=lambda *_a: None,
                        create_i18n=lambda: (lambda _sec, k, **_kw: k),
                    ),
                ):
                    with mock.patch.object(accounts_ui, "fetch_status", return_value={"services": [svc_missing]}):
                        accounts_ui.run_connect(Path(td), "youtube")
                        self.assertEqual(builtins, ["RunPlugin(plugin://plugin.video.youtube/sign/in/)"])

                    builtins.clear()
                    with mock.patch.object(
                        accounts_ui, "fetch_status", return_value={"services": [svc_partial_full_slots]}
                    ):
                        choice["idx"] = 1  # relogin
                        accounts_ui.run_connect(Path(td), "youtube")
                        self.assertEqual(
                            builtins,
                            [
                                "RunPlugin(plugin://plugin.video.youtube/sign/out/?confirmed=true)",
                                "RunPlugin(plugin://plugin.video.youtube/sign/in/)",
                            ],
                        )

                        builtins.clear()
                        choice["idx"] = 0  # api_settings
                        accounts_ui.run_connect(Path(td), "youtube")
                        self.assertEqual(builtins, ["Addon.OpenSettings(plugin.video.youtube)"])

                    builtins.clear()
                    props: dict[str, str] = {}
                    class _FakeNfWin:
                        def __init__(self, _wid: int = 10000) -> None:
                            pass
                        def setProperty(self, k: str, v: str) -> None:
                            props[k] = v
                        def clearProperty(self, k: str) -> None:
                            props.pop(k, None)
                    class _FakeNfDlg:
                        def select(self, _t: str, _opts: list[str]) -> int:
                            return 0
                        def yesno(self, _t: str, _b: str) -> bool:
                            return True
                    fake_nf_ui = _fake_module("xbmcgui", Dialog=_FakeNfDlg, Window=_FakeNfWin)
                    sys.modules["xbmcgui"] = fake_nf_ui
                    svc_nf = {
                        "id": "netflix",
                        "addon_id": "plugin.video.netflix",
                        "connected": False,
                        "open_builtin": 'ActivateWindow(10025,"plugin://plugin.video.netflix/",return)',
                    }
                    qr_tmp = str(Path(td) / "qr.png")
                    acc_json = {"services": [svc_nf], "hub_url": "http://192.168.100.21:8080/accounts"}
                    with mock.patch.multiple(
                        accounts_ui,
                        xbmcgui=fake_nf_ui,
                        create_daemon_client=lambda *_a: {
                            "out": lambda *_args, **_kw: qr_tmp,
                            "json": lambda *_args, **_kw: (0, acc_json, ""),
                        },
                        create_kodi_rpc=lambda *_a: (lambda *_args, **_kw: {}),
                        ensure_addon_enabled=lambda *_a: None,
                        create_i18n=lambda: (lambda _sec, k, **kw: f"{k}:{kw.get('url','')}"),
                    ):
                        accounts_ui.run_connect(Path(td), "netflix")
                        self.assertEqual(builtins, ['ActivateWindow(10025,"plugin://plugin.video.netflix/",return)'])
                        self.assertEqual(props, {})

                    builtins.clear()
                    enabled_ids: list[str] = []
                    with mock.patch.multiple(
                        bridge_common,
                        create_kodi_rpc=lambda *_a: (lambda *_args, **_kw: {}),
                        ensure_addon_enabled=lambda _rpc, aid: enabled_ids.append(aid),
                        load_constants=lambda: {"network": {"kodi_jsonrpc_port": 8085}},
                    ):
                        _manager.dispatch_command(["addon_settings", "plugin.video.youtube"])
                    self.assertEqual(enabled_ids, ["plugin.video.youtube"])
                    self.assertEqual(builtins, ["Addon.OpenSettings(plugin.video.youtube)"])
        finally:
            _restore(old_mods, old_path)

    def test_sync_login_qr_props_extracts_youtube_qr_and_clears_on_close(self) -> None:
        _manager, old_mods, old_path = _load_manager()
        try:
            with tempfile.TemporaryDirectory() as td:
                qr_demo = str(Path(td) / "linuxbox-qr-login-demo.png")
                props: dict[str, str] = {}
                daemon_calls: list[list[str]] = []

                class _FakeWin:
                    def getProperty(self, k: str) -> str:
                        return props.get(k, "")

                    def setProperty(self, k: str, v: str) -> None:
                        props[k] = v

                    def clearProperty(self, k: str) -> None:
                        props.pop(k, None)

                labels = {
                    "Control.GetLabel(1)": "Logar",
                    "Control.GetLabel(9)": (
                        "Ir para [B]google.com/device[/B][CR]e entre com o seguinte codigo: [B]GSG-VDN-PXX[/B]"
                    ),
                }
                fake_xbmc = _fake_module(
                    "xbmc", LOGWARNING=2, log=lambda *_a: None, getInfoLabel=lambda k: labels.get(k, "")
                )
                sys.modules["xbmc"] = fake_xbmc
                import accounts_ui
                import bridge_common

                def fake_out(args: list[str], **_kw: Any) -> str:
                    daemon_calls.append(args)
                    if "--extract-login" in args:
                        return json.dumps({
                            "image_path": qr_demo,
                            "url": "google.com/device",
                            "code": "GSG-VDN-PXX",
                            "heading": "Logar",
                            "hint": "Step 1/2: YouTube on TV",
                            "kind": "youtube_oauth",
                        })
                    return "ok"

                win = _FakeWin()
                client = {"out": fake_out}
                hub_url = "http://192.168.100.21:8080"
                with (
                    mock.patch.object(accounts_ui, "xbmc", fake_xbmc),
                    mock.patch.object(bridge_common, "xbmc", fake_xbmc),
                ):
                    key = accounts_ui.sync_login_qr_props(win, Path(td), client, hub_url, None, True)
                    self.assertEqual(key, (labels["Control.GetLabel(1)"], labels["Control.GetLabel(9)"], hub_url))
                    self.assertIn("--hub-url", daemon_calls[0])
                    self.assertEqual(daemon_calls[0][daemon_calls[0].index("--hub-url") + 1], hub_url)
                    self.assertEqual(props["LinuxBoxQR.Image"], qr_demo)
                    self.assertEqual(props["LinuxBoxQR.Code"], "GSG-VDN-PXX")

                    # Memoized repeat tick must not re-invoke the daemon.
                    key2 = accounts_ui.sync_login_qr_props(win, Path(td), client, hub_url, key, True)
                    self.assertEqual(key2, key)
                    self.assertEqual(len(daemon_calls), 1)

                    # Closing the dialog clears LinuxBoxQR.* properties and daemon active-qr file.
                    key3 = accounts_ui.sync_login_qr_props(win, Path(td), client, hub_url, key2, False)
                    self.assertIsNone(key3)
                    self.assertEqual(daemon_calls[1], ["account-hub", "--clear-qr"])
                    self.assertNotIn("LinuxBoxQR.Image", props)

                service_src = (ADDON_DIR / "service.py").read_text(encoding="utf-8")
                self.assertNotIn('state["last_hub_url"]', service_src)
                self.assertIn("sync_login_qr_props", service_src)

                # Graphical Perf HUD property sync sets Img path & Visible without per-core text spam.
                perf_props: dict[str, str] = {}
                perf_win = types.SimpleNamespace(
                    setProperty=lambda k, v: perf_props.__setitem__(k, v),
                    clearProperty=lambda k: perf_props.pop(k, None),
                )
                bridge_common.sync_perf_props(
                    perf_win, {"visible": True, "img_path": "/run/linuxbox-perf-hud-0.png"}
                )
                self.assertEqual(perf_props["LinuxBoxPerf.Visible"], "1")
                self.assertEqual(perf_props["LinuxBoxPerf.Img"], "/run/linuxbox-perf-hud-0.png")
                bridge_common.clear_perf_props(perf_win)
                self.assertEqual(perf_props, {})
        finally:
            _restore(old_mods, old_path)


if __name__ == "__main__":
    unittest.main()
