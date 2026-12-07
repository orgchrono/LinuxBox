"""Shared SSOT constants, i18n, daemon RPC, and Kodi JSON-RPC helpers."""

from __future__ import annotations

import contextlib
import json
import os
import socket
import subprocess
import time
from collections.abc import Callable
from pathlib import Path
from typing import Any

import xbmc

CONSTANTS_JSON = Path("/etc/linuxbox/constants.json")
I18N_JSON = Path("/etc/linuxbox/i18n.json")
RUNTIME_ENV = Path("/etc/linuxbox/runtime.env")


def load_json(path: str | Path) -> dict[str, Any]:
    """Read a JSON object safely, returning {} on I/O or decode failure."""
    try:
        data = json.loads(Path(path).read_text(encoding="utf-8", errors="ignore"))
        return data if isinstance(data, dict) else {}
    except (OSError, ValueError):
        return {}


def load_constants(path: Path = CONSTANTS_JSON) -> dict[str, Any]:
    """Load canonical /etc/linuxbox/constants.json dictionary."""
    return load_json(path)


def ssot_paths(consts: dict[str, Any] | None = None) -> dict[str, Any]:
    """Return paths block from SSOT constants."""
    src = consts if consts is not None else load_constants()
    paths = src.get("paths")
    return paths if isinstance(paths, dict) else {}


def daemon_bin_path(consts: dict[str, Any] | None = None) -> str:
    """Resolve linuxbox-daemon binary path from SSOT constants."""
    return str(ssot_paths(consts).get("daemon_bin") or "/usr/local/bin/linuxbox-daemon")


def read_runtime_env(env_path: Path = RUNTIME_ENV) -> dict[str, str]:
    """Parse key=value pairs from runtime.env without executing shell code."""
    out: dict[str, str] = {}
    try:
        for line in env_path.read_text(encoding="utf-8", errors="ignore").splitlines():
            s = line.strip()
            if not s or s.startswith("#") or "=" not in s:
                continue
            k, v = s.split("=", 1)
            out[k.strip()] = v.strip().strip('"').strip("'")
    except OSError:
        pass
    return out


def resolve_home(env_path: Path = RUNTIME_ENV) -> Path:
    """Resolve target user home directory from environment or runtime.env."""
    for key in ("LINUXBOX_ACCOUNTS_HOME", "BTV_ACCOUNTS_HOME"):
        val = os.environ.get(key, "").strip()
        if val:
            return Path(val)
    user = os.environ.get("LINUXBOX_USER", "").strip() or read_runtime_env(env_path).get("LINUXBOX_USER", "").strip()
    if user:
        cand = Path("/home") / user
        if cand.is_dir():
            return cand
    return Path.home()


def detect_lan_ip() -> str:
    """Detect primary outbound LAN IPv4 address without hardcoding interfaces."""
    sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    try:
        sock.connect(("1.1.1.1", 80))
        ip = sock.getsockname()[0]
        return ip if ip and not ip.startswith("127.") else "127.0.0.1"
    except OSError:
        return "127.0.0.1"
    finally:
        sock.close()


def normalize_lang(raw: str) -> str:
    """Normalize OS/Kodi locale strings to canonical SSOT tags."""
    low = (raw or "").strip().split(".")[0].replace("_", "-").lower()
    if low == "pt" or low.startswith("pt-"):
        return "pt-BR"
    if low == "es" or low.startswith("es-"):
        return "es-ES"
    if low == "en" or low.startswith("en-"):
        return "en-US"
    return ""


def create_i18n(i18n_path: Path = I18N_JSON, env_path: Path = RUNTIME_ENV) -> Callable[..., str]:
    """Create a localized translator closure backed by /etc/linuxbox/i18n.json."""
    cache: dict[str, dict[str, Any]] = {}

    def translate(section: str, key: str, **fmt: Any) -> str:
        if "doc" not in cache:
            cache["doc"] = load_json(i18n_path)
        doc = cache["doc"]
        msgs = doc.get("messages") or {}
        lang = (
            normalize_lang(os.environ.get("LINUXBOX_LANG", ""))
            or normalize_lang(read_runtime_env(env_path).get("LINUXBOX_LOCALE", ""))
            or normalize_lang(xbmc.getLanguage(xbmc.ISO_639_1) or "")
            or normalize_lang(str(doc.get("default_locale", "")))
            or "en-US"
        )
        txt = ((msgs.get(lang) or {}).get(section) or {}).get(key)
        if not txt:
            txt = ((msgs.get("en-US") or {}).get(section) or {}).get(key) or key
        if fmt:
            try:
                return str(txt).format(**fmt)
            except (KeyError, ValueError, IndexError):
                pass
        return str(txt)

    return translate


def parse_json_object(raw: str) -> dict[str, Any] | None:
    """Extract the first JSON object from stdout that may include log warnings."""
    text = (raw or "").strip()
    if not text:
        return None
    try:
        parsed = json.loads(text)
        if isinstance(parsed, dict):
            return parsed
    except ValueError:
        pass
    dec = json.JSONDecoder()
    idx = 0
    while idx < len(text):
        pos = text.find("{", idx)
        if pos < 0:
            break
        try:
            obj, _ = dec.raw_decode(text, pos)
            if isinstance(obj, dict):
                return obj
        except ValueError:
            pass
        idx = pos + 1
    return None


def clean_user_error(raw: Any, fallback: str = "Service temporarily unavailable.") -> str:
    """Strip stack traces and raw JSON payloads before surfacing errors in Kodi dialogs."""
    text = str(raw or "").strip()
    if not text:
        return fallback
    brace_pos = text.find("{")
    if brace_pos >= 0 and ("\n" in text[brace_pos:] or '":' in text[brace_pos:]):
        with contextlib.suppress(OSError, AttributeError):
            xbmc.log(
                f"[LinuxBoxAccounts] suppressed raw error payload: {text[:400]}",
                getattr(xbmc, "LOGWARNING", 2),
            )
        text = text[:brace_pos].strip().rstrip(":- ")
    lines = [
        ln.strip()
        for ln in text.splitlines()
        if ln.strip() and not ln.strip().startswith(("Traceback", 'File "', "[", "]", '"'))
    ]
    msg = " ".join(lines).strip()
    if not msg or msg.lower() in ("linuxbox-daemon error", "error"):
        return fallback
    return msg[:160] + ("..." if len(msg) > 160 else "")


def create_daemon_client(daemon_bin: str | None = None) -> dict[str, Any]:
    """Create closure-backed helpers for calling linuxbox-daemon cleanly."""
    bin_path = daemon_bin or daemon_bin_path()

    def out(args: list[str], timeout: float = 6.0) -> str:
        if not os.path.isfile(bin_path):
            return ""
        try:
            res = subprocess.run([bin_path, *args], capture_output=True, text=True, timeout=timeout)
            return (res.stdout or "").strip()
        except (OSError, subprocess.SubprocessError):
            return ""

    def json_call(args: list[str], timeout: float = 6.0) -> tuple[int, dict[str, Any], str]:
        if not os.path.isfile(bin_path):
            return 1, {"ok": False, "error": "linuxbox-daemon missing"}, ""
        try:
            res = subprocess.run([bin_path, *args], capture_output=True, text=True, timeout=timeout)
            parsed = parse_json_object(res.stdout)
            if parsed is not None:
                return res.returncode, parsed, res.stderr or ""
            return res.returncode, {"ok": False, "error": (res.stderr or res.stdout or "").strip()}, res.stderr or ""
        except (OSError, subprocess.SubprocessError, ValueError) as exc:
            return 1, {"ok": False, "error": str(exc)}, str(exc)

    return {"bin": bin_path, "out": out, "json": json_call}


def create_kodi_rpc(port: int | None = None) -> Callable[..., dict[str, Any]]:
    """Create a Kodi JSON-RPC closure bound to the SSOT localhost port."""
    consts = load_constants()
    rpc_port = int(port or (consts.get("network") or {}).get("kodi_jsonrpc_port") or 8085)

    def call(method: str, params: dict[str, Any] | None = None, timeout: float = 2.5) -> dict[str, Any]:
        import http.client

        body: dict[str, Any] = {"jsonrpc": "2.0", "id": 1, "method": method}
        if params is not None:
            body["params"] = params
        conn = http.client.HTTPConnection("127.0.0.1", rpc_port, timeout=timeout)
        try:
            conn.request(
                "POST",
                "/jsonrpc",
                body=json.dumps(body).encode("utf-8"),
                headers={"Content-Type": "application/json"},
            )
            resp = conn.getresponse()
            data = json.loads(resp.read().decode("utf-8", errors="ignore"))
            return data if isinstance(data, dict) else {}
        finally:
            conn.close()

    return call


def set_home_prop(win: Any, key: str, val: Any) -> None:
    """Set or clear a Kodi Home window property safely."""
    win.setProperty(key, str(val)) if val else win.clearProperty(key)

def clear_qr_props(home_win: Any) -> None:
    """Clear all LinuxBoxQR.* properties from Home window."""
    for prop in ("Image", "Url", "Code", "Heading", "Hint", "Kind"):
        home_win.clearProperty(f"LinuxBoxQR.{prop}")


def extract_plugin_addon_id(builtin: str) -> str:
    """Extract `<addon_id>` from `plugin://<addon_id>/...` inside a Kodi builtin string."""
    raw = str(builtin or "").strip()
    idx = raw.find("plugin://")
    if idx < 0:
        return ""
    rest = raw[idx + len("plugin://") :]
    return rest.split("/", 1)[0].split('"', 1)[0].split("'", 1)[0].split(")", 1)[0].strip()


def _wait_netflix_service_ready(rpc_call: Callable[..., dict[str, Any]], timeout_sec: float = 8.0) -> None:
    """Poll Netflix background service status property until running or timeout."""
    try:
        import xbmcgui
    except ImportError:
        time.sleep(1.5)
        return
    prof = "Master_user"
    with contextlib.suppress(OSError, ValueError, RuntimeError):
        res = rpc_call("Profiles.GetCurrentProfile", {"properties": ["thumbnail"]}).get("result") or {}
        lbl = str(res.get("label") or "").strip()
        if lbl:
            prof = lbl.replace(" ", "_")
    prop_name = f"netflix_{prof}_service_status"
    home_win = xbmcgui.Window(10000)
    deadline = time.monotonic() + max(0.5, timeout_sec)
    while time.monotonic() < deadline:
        raw = str(home_win.getProperty(prop_name) or "").strip()
        if raw:
            st = parse_json_object(raw) or {}
            if st.get("status") in ("running", "error"):
                return
        time.sleep(0.25)


def ensure_addon_enabled(rpc_call: Callable[..., dict[str, Any]], addon_id: str) -> None:
    """Enable deferred add-ons via JSON-RPC on first explicit user launch."""
    if not addon_id:
        return
    if addon_id.startswith("slyguy."):
        ensure_addon_enabled(rpc_call, "script.module.slyguy")
    try:
        res = rpc_call("Addons.GetAddonDetails", {"addonid": addon_id, "properties": ["enabled"]}).get("result") or {}
        already = (res.get("addon") or {}).get("enabled") is True
        if not already:
            rpc_call("Addons.SetAddonEnabled", {"addonid": addon_id, "enabled": True})
        if addon_id == "plugin.video.netflix":
            _wait_netflix_service_ready(rpc_call)
        elif not already:
            time.sleep(1.0)
    except (OSError, ValueError):
        pass


def root_cmd(cmd: list[str]) -> list[str]:
    """Wrap command in sudo -n when running as non-root user."""
    if hasattr(os, "geteuid") and os.geteuid() != 0:
        return ["sudo", "-n", *cmd]
    return list(cmd)


def run_root_text(cmd: list[str], timeout: float = 8.0) -> tuple[int, str, str]:
    """Run privileged command capturing stdout/stderr without shell invocation."""
    try:
        res = subprocess.run(root_cmd(cmd), capture_output=True, text=True, timeout=timeout)
        return res.returncode, res.stdout, res.stderr
    except (OSError, subprocess.SubprocessError) as exc:
        return 1, "", str(exc)


def run_root_json(cmd: list[str], timeout: float = 8.0) -> tuple[int, dict[str, Any], str]:
    """Run privileged command and extract structured JSON object."""
    rc, out, err = run_root_text(cmd, timeout=timeout)
    parsed = parse_json_object(out)
    if parsed is not None:
        return rc, parsed, err
    return rc, parsed if parsed is not None else {"ok": False, "error": (err or out).strip()}, err

def clear_perf_props(win: Any) -> None:
    """Clear all LinuxBoxPerf.* Home window properties."""
    for suffix in ("Visible", "CpuMeta", "Core0", "Core1", "Core2", "Core3", "Gpu", "Vpu", "Net", "Mem", "Uptime"):
        win.clearProperty(f"LinuxBoxPerf.{suffix}")

def sync_perf_props(win: Any, pdata: dict[str, Any]) -> None:
    """Populate or clear LinuxBoxPerf.* Home properties from a perf-hud snapshot dict."""
    if not pdata or not pdata.get("visible", True):
        clear_perf_props(win)
        return
    set_home_prop(win, "LinuxBoxPerf.Visible", "1")
    for prop, key in (("CpuMeta", "cpu_meta"), ("Gpu", "gpu"), ("Vpu", "vpu"), ("Net", "net"), ("Mem", "mem")):
        set_home_prop(win, f"LinuxBoxPerf.{prop}", pdata.get(key, ""))
    set_home_prop(win, "LinuxBoxPerf.Uptime", pdata.get("uptime", ""))
    cores = pdata.get("cores") or []
    for idx in range(4):
        set_home_prop(win, f"LinuxBoxPerf.Core{idx}", cores[idx] if idx < len(cores) else "")
