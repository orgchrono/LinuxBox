"""Offline tests for Kodi Wi-Fi UI wizard and NotifyAll cmd:wifi_menu dispatch."""

from __future__ import annotations

import json
import sys
import types
import unittest
from collections.abc import Iterator
from pathlib import Path
from unittest import mock

REPO = Path(__file__).resolve().parents[2]
ADDON_DIR = REPO / "assets" / "kodi" / "addons" / "service.linuxbox.accounts"


def _fake_mod(name: str, **attrs: object) -> types.ModuleType:
    mod = types.ModuleType(name)
    for k, v in attrs.items():
        setattr(mod, k, v)
    return mod


class TestWifiUiWizard(unittest.TestCase):
    def test_wifi_menu_handles_missing_adapter_and_wpa_stdin_connect(self) -> None:
        old_mods = {k: sys.modules.get(k) for k in ("xbmc", "xbmcgui", "bridge_common", "wifi_ui", "manager")}
        old_path = list(sys.path)
        sys.path.insert(0, str(ADDON_DIR))
        try:
            scan_payloads: list[dict[str, object]] = [
                {
                    "wifi_hw_present": False,
                    "ethernet_connected": True,
                    "ethernet_device": "eth0",
                    "ethernet_ip": "192.168.100.21",
                    "hint_code": "ssv6051_kernel_unsupported",
                },
                {
                    "wifi_hw_present": True,
                    "wifi_device": "wlan0",
                    "active_ssid": "",
                    "ethernet_connected": True,
                    "ethernet_device": "eth0",
                    "ethernet_ip": "192.168.100.21",
                    "networks": [{"in_use": False, "ssid": "Casa5G", "signal": 88, "security": "WPA2", "open": False}],
                },
                {
                    "wifi_hw_present": True,
                    "wifi_device": "wlan0",
                    "active_ssid": "Casa5G",
                    "wifi_ip": "192.168.100.50",
                    "networks": [{"in_use": True, "ssid": "Casa5G", "signal": 88, "security": "WPA2", "open": False}],
                },
            ]
            scans: Iterator[dict[str, object]] = iter(scan_payloads)
            dlg_calls: list[tuple[str, list[str]]] = []
            notifs: list[str] = []
            select_answers = iter([0, 1, -1])

            class _FakeProg:
                def create(self, *_a: object) -> None:
                    pass

                def update(self, *_a: object) -> None:
                    pass

                def close(self) -> None:
                    pass

            class _FakeDlg:
                def select(self, title: str, items: list[str]) -> int:
                    dlg_calls.append((title, list(items)))
                    return next(select_answers, -1)

                def input(self, *_a: object, **_kw: object) -> str:
                    return "MinhaSenhaSegura"

                def notification(self, _h: str, msg: str, *_a: object) -> None:
                    notifs.append(msg)

                def ok(self, *_a: object) -> None:
                    raise AssertionError("Unexpected error dialog")

            sys.modules["xbmc"] = _fake_mod(
                "xbmc",
                LOGWARNING=2,
                ISO_639_1=0,
                sleep=lambda _ms: None,
                log=lambda *_a: None,
                getLanguage=lambda *_a: "pt",
            )
            sys.modules["xbmcgui"] = _fake_mod(
                "xbmcgui",
                Dialog=_FakeDlg,
                DialogProgress=_FakeProg,
                INPUT_ALPHANUM=0,
                ALPHANUM_HIDE_INPUT=2,
                NOTIFICATION_INFO=0,
            )
            for mod_name in ("bridge_common", "wifi_ui", "manager"):
                sys.modules.pop(mod_name, None)

            import manager
            import wifi_ui

            recorded_runs: list[tuple[list[str], str | None]] = []

            def fake_run_root_json(cmd: list[str], **_kw: object) -> tuple[int, dict[str, object], str]:
                if cmd[-1] in ("scan", "status"):
                    return 0, next(scans), ""
                return 0, {"ok": True}, ""

            def fake_subproc(cmd: list[str], input: str = "", **_kw: object) -> types.SimpleNamespace:
                recorded_runs.append((list(cmd), input))
                return types.SimpleNamespace(returncode=0, stdout=json.dumps({"ok": True}), stderr="")

            with mock.patch.multiple(
                wifi_ui,
                create_i18n=lambda: (lambda _s, k, **kw: f"{k}:{kw}" if kw else k),
                run_root_json=fake_run_root_json,
                subprocess=types.SimpleNamespace(run=fake_subproc, SubprocessError=OSError),
            ):
                manager.dispatch_command(["wifi_menu"])

            self.assertGreaterEqual(len(dlg_calls), 2)
            self.assertIn("wifi_ssv_hint", dlg_calls[0][1])
            self.assertEqual(len(recorded_runs), 1)
            self.assertEqual(recorded_runs[0][0][-5:], ["wifi-ctl", "connect", "--ssid", "Casa5G", "--password-stdin"])
            self.assertEqual(recorded_runs[0][1], "MinhaSenhaSegura\n")
            self.assertTrue(any("wifi_connected_ok" in m for m in notifs))
        finally:
            sys.path[:] = old_path
            for k, v in old_mods.items():
                if v is None:
                    sys.modules.pop(k, None)
                else:
                    sys.modules[k] = v


if __name__ == "__main__":
    unittest.main()
