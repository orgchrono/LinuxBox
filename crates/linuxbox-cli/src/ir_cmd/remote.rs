use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;

use anyhow::{bail, Result};
use linuxbox_schema::{RemoteActionsSpec, RemoteSpec};
use serde::Deserialize;

use crate::context::AppContext;
use crate::ssh::{run_interactive_ssh, run_remote_python, run_ssh_command};

#[derive(Debug, Deserialize)]
struct CaptureJsonPayload {
    ok: bool,
    #[serde(default)]
    error: String,
    #[serde(default = "default_proto")]
    protocol: String,
    #[serde(default)]
    events: Vec<serde_json::Value>,
    #[serde(default)]
    scancodes: HashMap<String, String>,
}

fn default_proto() -> String {
    linuxbox_schema::DEFAULTS.ir.protocol.clone()
}

fn save_captured_remote_toml(
    ip: &str,
    remote_id: &str,
    protocol: &str,
    sorted: &[(&String, &String)],
    out_path: &Path,
) -> Result<()> {
    let mut scancodes_map = BTreeMap::new();
    let mut captured_power = Vec::new();
    for &(sc, key_name) in sorted {
        let eff_key = if key_name.trim().is_empty() {
            "KEY_UNKNOWN".to_string()
        } else {
            key_name.trim().to_string()
        };
        if eff_key == "KEY_POWER"
            && let Some(val) = linuxbox_schema::parse_hex_or_dec_u32(sc)
        {
            captured_power.push(val);
        }
        scancodes_map.insert(sc.clone(), eff_key);
    }
    let rem_spec = RemoteSpec {
        id: remote_id.to_string(),
        name: format!("Captured IR Remote ({remote_id})"),
        description: format!("Captured live from {ip}"),
        protocol: protocol.to_string(),
        variant: protocol.to_string(),
        keymap_file: format!("{remote_id}.toml"),
        power_scancodes: captured_power,
        scancodes: scancodes_map,
        actions: RemoteActionsSpec::default(),
    };
    if let Some(parent) = out_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let toml_txt = toml::to_string_pretty(&rem_spec)?;
    fs::write(out_path, toml_txt.replace("\r\n", "\n"))?;
    println!(
        "{}",
        linuxbox_i18n::tf(
            linuxbox_i18n::MsgKey::CliIrCaptureSaved,
            &[("path", &out_path.display().to_string())],
        )
    );
    Ok(())
}

pub(crate) fn run_ir_capture(
    ctx: &AppContext,
    ip: &str,
    duration: Option<u64>,
    remote_id: &str,
    out: Option<&Path>,
) -> Result<()> {
    let paths = &linuxbox_schema::DEFAULTS.paths;
    let dur = duration.unwrap_or(linuxbox_schema::DEFAULTS.ir.capture_default_sec);
    println!(
        "{}",
        linuxbox_i18n::tf(
            linuxbox_i18n::MsgKey::CliIrCapturePrompt,
            &[("host", ip), ("sec", &dur.to_string())],
        )
    );
    let ir_daemon = paths.ir_daemon_bin.as_str();
    let daemon_bin = paths.daemon_bin.as_str();
    let cap_base = format!(
        "if [ -x {daemon_bin} ]; then {daemon_bin} ir-daemon --capture-json {dur}; else /usr/bin/python3 -u {ir_daemon} --capture-json {dur}; fi"
    );
    let cap_cmd = if ctx.config.device.user == "root" {
        format!("{cap_base} > /tmp/linuxbox-ir-capture.raw")
    } else {
        format!("sudo sh -c '{cap_base}' > /tmp/linuxbox-ir-capture.raw")
    };
    run_interactive_ssh(ip, &ctx.config.device, Some(&cap_cmd))?;

    let fetched = run_ssh_command(
        ip,
        &ctx.config.device,
        "cat /tmp/linuxbox-ir-capture.raw 2>/dev/null; rm -f /tmp/linuxbox-ir-capture.raw 2>/dev/null || true",
    )?;
    let raw = String::from_utf8_lossy(&fetched.stdout);
    let json_line = raw
        .lines()
        .find_map(|l| l.strip_prefix("LINUXBOX_IR_CAPTURE_JSON:"))
        .ok_or_else(|| anyhow::anyhow!("{}", linuxbox_i18n::t(linuxbox_i18n::MsgKey::ErrorsIrCaptureMissing)))?;
    let parsed: CaptureJsonPayload = serde_json::from_str(json_line)?;
    if !parsed.ok {
        bail!(
            "{}: {}",
            linuxbox_i18n::tf(linuxbox_i18n::MsgKey::ErrorsIrCaptureFailed, &[("host", ip)]),
            parsed.error
        );
    }
    println!(
        "{}",
        linuxbox_i18n::tf(
            linuxbox_i18n::MsgKey::CliIrCaptureStats,
            &[
                ("protocol", &parsed.protocol),
                ("events", &parsed.events.len().to_string()),
                ("scancodes", &parsed.scancodes.len().to_string()),
            ],
        )
    );
    let mut sorted: Vec<(&String, &String)> = parsed.scancodes.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(b.0));
    for (sc, key_name) in &sorted {
        let disp = if key_name.is_empty() { "KEY_UNKNOWN" } else { key_name.as_str() };
        println!("  {sc:<12} -> {disp}");
    }
    if let Some(out_path) = out {
        save_captured_remote_toml(ip, remote_id, &parsed.protocol, &sorted, out_path)?;
    }
    Ok(())
}

fn build_ir_audit_py() -> String {
    let paths = &linuxbox_schema::DEFAULTS.paths;
    let actions_path = paths.ir_actions_json.as_str();
    let last_events_path = paths.ir_last_events_file.as_str();
    let keymaps_dir = paths.rc_keymaps_dir.as_str();
    format!(
        r#"import glob, json, os, subprocess
ACTIONS_PATH = {actions_path:?}
LAST_EVENTS_PATH = {last_events_path:?}
KEYMAPS_DIR = {keymaps_dir:?}
out = {{
    "daemon_running": False,
    "init_default": os.path.islink("/etc/runlevels/default/ir-remote"),
    "ir_actions_exists": os.path.isfile(ACTIONS_PATH),
    "linuxtv_keys": 0,
    "pcbox_keys": 0,
    "keymaps": sorted(os.listdir(KEYMAPS_DIR)) if os.path.isdir(KEYMAPS_DIR) else [],
    "devices": [],
    "last_events": [],
}}
ps = subprocess.run(["pgrep", "-af", "ir-mouse-daemon|linuxbox-daemon ir-daemon"], capture_output=True, text=True)
out["daemon_running"] = (ps.returncode == 0 and bool(ps.stdout.strip()))
if out["ir_actions_exists"]:
    data = json.load(open(ACTIONS_PATH, encoding="utf-8"))
    modes = data.get("modes") if isinstance(data.get("modes"), dict) else data
    out["linuxtv_keys"] = len(modes.get("linuxtv", {{}}))
    out["pcbox_keys"] = len(modes.get("pcbox", {{}}))
if os.path.isfile(LAST_EVENTS_PATH):
    try:
        ev = json.load(open(LAST_EVENTS_PATH, encoding="utf-8", errors="ignore"))
        if isinstance(ev, list):
            out["last_events"] = ev[-5:]
    except Exception:
        pass
for ev in sorted(glob.glob("/dev/input/event*")):
    name_f = f"/sys/class/input/{{os.path.basename(ev)}}/device/name"
    real = os.path.realpath(f"/sys/class/input/{{os.path.basename(ev)}}/device").lower()
    nm = open(name_f, encoding="utf-8", errors="ignore").read().strip() if os.path.isfile(name_f) else ""
    if "/rc/" in real or any(t in nm.lower() for t in ("ir", "rockchip", "meson-ir", "sunxi-ir", "pwm-ir", "gpio-keys", "adc-keys")):
        out["devices"].append({{"event": ev, "name": nm}})
print("LINUXBOX_IR_TEST_JSON:" + json.dumps(out))
"#
    )
}

pub(crate) fn run_ir_audit(ctx: &AppContext, ip: &str) -> Result<()> {
    let py = build_ir_audit_py();
    let res = run_remote_python(ip, &ctx.config.device, &py, true)?;
    if !res.status.success() {
        bail!(
            "{}",
            linuxbox_i18n::tf(
                linuxbox_i18n::MsgKey::ErrorsIrTestFailed,
                &[("host", ip), ("stderr", &String::from_utf8_lossy(&res.stderr))],
            )
        );
    }
    let stdout = String::from_utf8_lossy(&res.stdout);
    let line = stdout
        .lines()
        .find_map(|l| l.strip_prefix("LINUXBOX_IR_TEST_JSON:"))
        .ok_or_else(|| anyhow::anyhow!("{}", linuxbox_i18n::t(linuxbox_i18n::MsgKey::ErrorsIrTestMissing)))?;
    let val: serde_json::Value = serde_json::from_str(line)?;
    let daemon_ok = val["daemon_running"].as_bool().unwrap_or(false);
    let actions_ok = val["ir_actions_exists"].as_bool().unwrap_or(false);
    let ltv_k = val["linuxtv_keys"].as_u64().unwrap_or(0);
    let pc_k = val["pcbox_keys"].as_u64().unwrap_or(0);
    println!(
        "{}",
        linuxbox_i18n::tf(
            linuxbox_i18n::MsgKey::CliIrTestSummary,
            &[
                ("host", ip),
                ("daemon", &daemon_ok.to_string()),
                ("init_default", &val["init_default"].as_bool().unwrap_or(false).to_string()),
                ("actions", &actions_ok.to_string()),
                ("linuxtv_keys", &ltv_k.to_string()),
                ("pcbox_keys", &pc_k.to_string()),
            ],
        )
    );
    println!("{}", linuxbox_i18n::tf(linuxbox_i18n::MsgKey::CliIrTestKeymaps, &[("keymaps", &val["keymaps"].to_string())]));
    println!("{}", linuxbox_i18n::tf(linuxbox_i18n::MsgKey::CliIrTestDevices, &[("devices", &val["devices"].to_string())]));
    if val["last_events"].as_array().is_some_and(|a| !a.is_empty()) {
        println!("{}", linuxbox_i18n::tf(linuxbox_i18n::MsgKey::CliIrTestLastEvents, &[("events", &val["last_events"].to_string())]));
    }
    if !daemon_ok || !actions_ok || ltv_k == 0 || pc_k == 0 {
        bail!("{}", linuxbox_i18n::tf(linuxbox_i18n::MsgKey::ErrorsIrAuditFailed, &[("host", ip)]));
    }
    Ok(())
}
