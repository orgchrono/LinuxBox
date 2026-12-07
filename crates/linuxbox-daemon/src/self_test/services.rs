//! Services-suite checks for native `linuxbox-daemon self-test`.

use std::fmt::Write as _;
use std::path::Path;

use serde_json::Value;

use super::helpers::{
    CheckResult, SelfTestSpec, cmd_basename, get_ps_lines, http_request, read_text, run_cmd,
};

pub fn check_web_hub_head_get(spec: &SelfTestSpec) -> CheckResult {
    let mut statuses = Vec::new();
    for (method, path) in [
        ("HEAD", "/"),
        ("GET", "/"),
        ("GET", "/health"),
        ("GET", "/api/auth/status"),
        ("GET", "/api/leds"),
        ("GET", "/api/settings"),
        ("GET", "/api/accounts"),
        ("GET", "/api/cast"),
        ("GET", "/api/perf-hud"),
        ("GET", "/api/telemetry"),
    ] {
        match http_request("127.0.0.1", spec.web_hub_port, method, path, &[], "", 4000) {
            Ok((code, _)) => statuses.push((method, path, code)),
            Err(e) => return (false, format!("{method} {path} error: {e}")),
        }
    }
    let ok = statuses.iter().all(|(_, _, s)| *s == 200);
    let txt = statuses
        .iter()
        .map(|(m, p, s)| format!("{m} {p}={s}"))
        .collect::<Vec<_>>()
        .join(", ");
    (ok, txt)
}

pub fn check_web_hub_csrf(spec: &SelfTestSpec) -> CheckResult {
    let mut results = Vec::new();
    for (path, body, ctype) in [
        ("/api/leds", "{}", "application/json"),
        ("/api/settings", "{}", "application/json"),
        ("/api/accounts", "{}", "application/json"),
        ("/api/cast", "{}", "application/json"),
        ("/api/dev", "{}", "application/json"),
        ("/api/wifi", "{}", "application/json"),
    ] {
        match http_request(
            "127.0.0.1",
            spec.web_hub_port,
            "POST",
            path,
            &[("Content-Type", ctype)],
            body,
            4000,
        ) {
            Ok((code, _)) => results.push((path, code)),
            Err(e) => return (false, format!("POST {path} error: {e}")),
        }
    }
    let ok = results.iter().all(|(_, s)| *s == 403);
    let txt = results
        .iter()
        .map(|(p, s)| format!("POST {p}->{s}"))
        .collect::<Vec<_>>()
        .join(", ");
    (ok, txt)
}

pub fn check_ir_daemon(_spec: &SelfTestSpec) -> CheckResult {
    let ps_rows = get_ps_lines();
    let has_rust = ps_rows
        .iter()
        .any(|(_, _, args)| args.contains("linuxbox-daemon") && args.contains("ir-daemon"));
    let has_py = ps_rows.iter().any(|(_, _, args)| args.contains("ir-mouse-daemon"));
    let has_proc = has_rust || has_py;
    let engine = if has_rust { "rust" } else if has_py { "python" } else { "none" };
    let (rc, _, _) = run_cmd("rc-service", &["ir-remote", "status"]);
    (has_proc && rc == 0, format!("proc={has_proc} engine={engine} rc_status={rc}"))
}

pub fn check_ir_actions_loaded(_spec: &SelfTestSpec) -> CheckResult {
    let path = Path::new("/etc/linuxbox/ir-actions.json");
    if !path.exists() {
        return (false, "missing /etc/linuxbox/ir-actions.json".into());
    }
    let val: Value = match serde_json::from_str(&read_text("/etc/linuxbox/ir-actions.json")) {
        Ok(v) => v,
        Err(e) => return (false, format!("invalid json: {e}")),
    };
    let modes_ok = val.get("linuxtv").is_some_and(Value::is_object)
        && val.get("pcbox").is_some_and(Value::is_object);
    let has_proc = get_ps_lines().iter().any(|(_, _, args)| {
        (args.contains("linuxbox-daemon") && args.contains("ir-daemon"))
            || args.contains("ir-mouse-daemon")
    });
    (modes_ok && has_proc, format!("modes_ok={modes_ok} ir_proc={has_proc}"))
}

pub fn check_hdmi_connected(_spec: &SelfTestSpec) -> CheckResult {
    let p = "/sys/class/drm/card0-HDMI-A-1/status";
    if !Path::new(p).exists() {
        return (false, format!("missing {p}"));
    }
    let st = read_text(p).trim().to_string();
    (st == "connected", format!("card0-HDMI-A-1={st}"))
}

pub fn check_chronyd_running(_spec: &SelfTestSpec) -> CheckResult {
    let conf_ok = std::fs::metadata("/etc/chrony/chrony.conf").is_ok_and(|m| m.len() > 0);
    let (rc, stdout, stderr) = run_cmd("rc-service", &["chronyd", "status"]);
    let started = rc == 0 && (stdout.contains("started") || stderr.contains("started"));
    let has_proc = get_ps_lines().iter().any(|(_, _, args)| cmd_basename(args) == "chronyd");
    (conf_ok && started && has_proc, format!("conf_ok={conf_ok} rc_started={started} proc={has_proc}"))
}

pub fn check_default_services_healthy(spec: &SelfTestSpec) -> CheckResult {
    let mut unhealthy = Vec::new();
    let mut checked = 0usize;
    let mut skipped = Vec::new();
    for svc in &spec.expected_default_services {
        if !Path::new(&format!("/etc/init.d/{svc}")).exists() {
            skipped.push(svc.as_str());
            continue;
        }
        let linked = Path::new(&format!("/etc/runlevels/default/{svc}")).exists();
        let (rc, stdout, stderr) = run_cmd("rc-service", &[svc, "status"]);
        let started = rc == 0 && (stdout.contains("started") || stderr.contains("started"));
        checked += 1;
        if !linked || !started {
            unhealthy.push(format!("{svc}(linked={linked},rc={rc})"));
        }
    }
    let mut detail = format!("ok={checked} skipped={skipped:?}");
    if !unhealthy.is_empty() {
        let _ = write!(detail, " unhealthy={}", unhealthy.join(","));
    }
    (unhealthy.is_empty(), detail)
}
