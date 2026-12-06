from __future__ import annotations

import importlib.util
import py_compile
import re
import sys
import tempfile
import tomllib
import types
import unittest
from pathlib import Path
from typing import Any

REPO_ROOT = Path(__file__).resolve().parents[2]


def _fake_module(name: str, **attrs: Any) -> types.ModuleType:
    mod = types.ModuleType(name)
    for key, val in attrs.items():
        setattr(mod, key, val)
    return mod
I18N_DIR = REPO_ROOT / "i18n"
DEFAULTS_TOML = REPO_ROOT / "catalog" / "defaults.toml"
LOCALES = ("en-US", "pt-BR", "es-ES")
EXPECTED_SECTIONS = {"cli", "tui", "errors", "ir", "netflix", "webhub", "kodi", "splash", "accounts"}
PLACEHOLDER_RE = re.compile(r"\{([A-Za-z0-9_]+)\}")


def _extract_placeholders(text: str) -> list[str]:
    return sorted(PLACEHOLDER_RE.findall(text))


class TestSsotIntegrity(unittest.TestCase):
    def test_defaults_and_i18n_tomls_valid_and_pure_lf(self) -> None:
        self.assertTrue(DEFAULTS_TOML.is_file(), "catalog/defaults.toml missing")
        raw_def = DEFAULTS_TOML.read_bytes()
        self.assertNotIn(b"\r\n", raw_def, "CRLF forbidden in catalog/defaults.toml")
        defaults = tomllib.loads(raw_def.decode("utf-8"))
        for sec in ("defaults", "network", "paths", "ir", "leds", "hardware"):
            self.assertIn(sec, defaults, f"catalog/defaults.toml missing section [{sec}]")

        dicts: dict[str, dict] = {}
        for loc in LOCALES:
            path = I18N_DIR / f"{loc}.toml"
            self.assertTrue(path.is_file(), f"Missing dictionary {path}")
            raw = path.read_bytes()
            self.assertNotIn(b"\r\n", raw, f"CRLF forbidden in {path}")
            parsed = tomllib.loads(raw.decode("utf-8"))
            self.assertEqual(set(parsed.keys()), EXPECTED_SECTIONS, f"Section mismatch in {loc}")
            dicts[loc] = parsed

        base = dicts["en-US"]
        kodi_keys = set(base["kodi"].keys())
        self.assertEqual(kodi_keys, {f"s{i}" for i in range(32001, 32106)})

        for loc, doc in dicts.items():
            for sec, base_map in base.items():
                cur_map = doc[sec]
                self.assertEqual(set(cur_map.keys()), set(base_map.keys()), f"Key mismatch in {loc} [{sec}]")
                for key, base_val in base_map.items():
                    cur_val = cur_map[key]
                    self.assertIsInstance(cur_val, str)
                    self.assertTrue(cur_val.strip(), f"Empty string {loc} [{sec}].{key}")
                    self.assertEqual(
                        _extract_placeholders(cur_val),
                        _extract_placeholders(base_val),
                        f"Placeholder mismatch in {loc} [{sec}].{key}",
                    )

    def test_usr_local_bin_has_only_posix_scripts_and_home_xml_guards_netflix(self) -> None:
        bin_dir = REPO_ROOT / "assets" / "usr-local-bin"
        for path in sorted(bin_dir.iterdir()):
            if not path.is_file():
                continue
            raw = path.read_bytes()
            self.assertNotIn(b"\r\n", raw, f"CRLF forbidden in {path.name}")
            first_line = raw.splitlines()[0].decode("utf-8", errors="ignore") if raw else ""
            self.assertTrue(
                first_line.startswith(("#!/bin/sh", "#!/bin/bash")),
                f"Non-POSIX target binary in assets/usr-local-bin/{path.name}: {first_line!r}",
            )

        home_xml = (REPO_ROOT / "assets" / "kodi" / "skin" / "home.xml").read_text(encoding="utf-8")
        for line in home_xml.splitlines():
            self.assertFalse(
                "plugin.video.netflix" in line and "ActivateWindow(" in line,
                f"Unguarded direct Netflix ActivateWindow in home.xml: {line.strip()}",
            )

    def test_kodi_python_bridges_compile_clean_without_legacy_ipc_or_imports(self) -> None:
        addons_dir = REPO_ROOT / "assets" / "kodi" / "addons"
        py_files = sorted(addons_dir.rglob("*.py"))
        self.assertGreaterEqual(len(py_files), 4)
        with tempfile.TemporaryDirectory() as td:
            for idx, py_path in enumerate(py_files):
                txt = py_path.read_text(encoding="utf-8")
                legacy_root_ipc = "/".join(["", "tmp", "linuxbox-kodi-action.json"])
                self.assertNotIn(
                    legacy_root_ipc,
                    txt,
                    f"Forbidden legacy root IPC file in {py_path}",
                )
                self.assertNotIn(
                    "importlib",
                    txt,
                    f"Legacy importlib loading of /usr/local/bin/account-hub forbidden in {py_path}",
                )
                self.assertNotIn(
                    "/usr/local/bin/account-hub",
                    txt,
                    f"Kodi bridge must invoke linuxbox-daemon directly, not {py_path}",
                )
                py_compile.compile(str(py_path), cfile=str(Path(td) / f"{idx}.pyc"), doraise=True)

    def test_accounts_manager_parses_multiline_json_and_returns_clean_errors(self) -> None:
        addon_dir = REPO_ROOT / "assets" / "kodi" / "addons" / "service.linuxbox.accounts"
        mgr_path = addon_dir / "manager.py"
        xbmc_mod = _fake_module("xbmc", LOGWARNING=2, log=lambda *a, **k: None)
        xbmcgui_mod = _fake_module("xbmcgui")
        old_mods: dict[str, types.ModuleType | None] = {
            k: sys.modules.get(k) for k in ("xbmc", "xbmcgui", "bridge_common", "manager", "test_mgr")
        }
        sys.modules["xbmc"] = xbmc_mod
        sys.modules["xbmcgui"] = xbmcgui_mod
        sys.modules.pop("bridge_common", None)
        sys.modules.pop("manager", None)
        old_sys_path = list(sys.path)
        sys.path.insert(0, str(addon_dir))
        try:
            spec = importlib.util.spec_from_file_location("test_mgr", mgr_path)
            if spec is None or spec.loader is None:
                raise RuntimeError(f"Unable to load module spec from {mgr_path}")
            mgr_mod = importlib.util.module_from_spec(spec)
            sys.modules["test_mgr"] = mgr_mod
            spec.loader.exec_module(mgr_mod)
        finally:
            sys.path[:] = old_sys_path
            for k, prev in old_mods.items():
                if prev is None:
                    sys.modules.pop(k, None)
                else:
                    sys.modules[k] = prev

        pretty_out = 'warn line\n{\n  "services": [\n    {"id": "disney"}\n  ],\n  "ok": true\n}\n'
        parsed = mgr_mod._parse_json_object(pretty_out)
        self.assertIsInstance(parsed, dict)
        self.assertEqual(parsed["services"][0]["id"], "disney")

        broken_json = '{\n  "active_qr": null,\n  "discovered_accounts": [\n    {\n'
        clean = mgr_mod._clean_user_error(broken_json, "Indisponível")
        self.assertEqual(clean, "Indisponível")
        self.assertNotIn("{", clean)

    def test_no_forbidden_hardcodes_or_legacy_root_ipc_in_target_scripts(self) -> None:
        bin_dir = REPO_ROOT / "assets" / "usr-local-bin"
        legacy_root_ipc = "/".join(["", "tmp", "linuxbox-kodi-action.json"])
        for path in bin_dir.iterdir():
            if not path.is_file():
                continue
            txt = path.read_text(encoding="utf-8", errors="ignore")
            self.assertNotIn(
                'uid = "1000"',
                txt,
                f"Forbidden hardcoded fallback uid=\"1000\" in {path.name}",
            )
            self.assertNotIn(
                legacy_root_ipc,
                txt,
                f"Forbidden legacy root IPC file {legacy_root_ipc} in {path.name}",
            )


if __name__ == "__main__":
    unittest.main()
