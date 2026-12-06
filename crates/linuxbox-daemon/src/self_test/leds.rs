//! LEDs-suite checks for native `linuxbox-daemon self-test`.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use serde_json::Value;

use super::helpers::{CheckResult, SelfTestSpec, get_ps_lines, is_executable, read_text, run_cmd};

fn led_ctl_run(arg: &str) -> (i32, String, String) {
    if is_executable(Path::new("/usr/local/bin/linuxbox-daemon")) {
        run_cmd("/usr/local/bin/linuxbox-daemon", &["led-ctl", arg])
    } else {
        run_cmd("/usr/bin/python3", &["/usr/local/bin/led-ctl", arg])
    }
}

pub fn check_led_daemon(_spec: &SelfTestSpec) -> CheckResult {
    let ps_rows = get_ps_lines();
    let has_rust = ps_rows
        .iter()
        .any(|(_, _, args)| args.contains("linuxbox-daemon") && args.contains("led-daemon"));
    let has_py = ps_rows.iter().any(|(_, _, args)| args.contains("led-ctl --daemon"));
    let has_proc = has_rust || has_py;
    let engine = if has_rust { "rust" } else if has_py { "python" } else { "none" };
    let pid_txt = read_text("/run/linuxbox-led-ctl.pid").trim().to_string();
    let pid_ok = !pid_txt.is_empty()
        && pid_txt.chars().all(|c| c.is_ascii_digit())
        && Path::new(&format!("/proc/{pid_txt}")).exists();
    let has_overlay = fs::read_dir("/sys/class/leds").is_ok_and(|rd| {
        rd.flatten().any(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            n.starts_with("linuxbox:") || n.starts_with("btv:")
        })
    });
    let unbound = has_overlay || !Path::new("/sys/bus/platform/drivers/leds-gpio/gpio-leds").exists();
    (
        has_proc && pid_ok && unbound,
        format!("proc={has_proc} engine={engine} pidfile_alive={pid_ok} kernel_working_unbound={unbound}"),
    )
}

#[must_use]
pub fn find_protected_gpio_violations(debug_gpio: &str, protected: &BTreeSet<&str>) -> Vec<String> {
    let mut cur_chip: Option<String> = None;
    let mut violations = Vec::new();
    for line in debug_gpio.lines() {
        let trimmed = line.trim();
        if let Some((chip, _)) = trimmed.split_once(':')
            && chip.starts_with("gpiochip")
            && chip[8..].chars().all(|c| c.is_ascii_digit())
            && !chip[8..].is_empty()
        {
            cur_chip = Some(chip.to_string());
            continue;
        }
        if let Some(ref chip) = cur_chip
            && let Some(after_gpio) = trimmed.strip_prefix("gpio-")
            && let Some((num_s, rest)) = after_gpio.split_once(char::is_whitespace)
            && let Ok(line_num) = num_s.parse::<u32>()
            && let Some((_, cons_raw)) = rest.split_once('|')
            && let Some((cons, _)) = cons_raw.split_once(')')
        {
            let key = format!("{chip}:{line_num}");
            let consumer = cons.trim();
            if protected.contains(key.as_str())
                && (consumer == "linuxbox-led" || consumer == "btv-led")
            {
                violations.push(key);
            }
        }
    }
    violations
}

pub fn check_protected_gpios(spec: &SelfTestSpec) -> CheckResult {
    let protected: BTreeSet<&str> = spec.protected_gpios.iter().map(String::as_str).collect();
    let violations = find_protected_gpio_violations(&read_text("/sys/kernel/debug/gpio"), &protected);
    if violations.is_empty() {
        (true, "protected untouched".into())
    } else {
        (false, format!("violations: {}", violations.join(", ")))
    }
}

pub fn check_pinmux_pruning(spec: &SelfTestSpec) -> CheckResult {
    let (rc, stdout, stderr) = led_ctl_run("--inspect-json");
    if rc != 0 {
        return (false, format!("rc={rc} {}", stderr.trim()));
    }
    let Ok(data) = serde_json::from_str::<Value>(&stdout) else {
        return (false, "invalid inspect-json output".into());
    };
    let protected: BTreeSet<&str> = spec.protected_gpios.iter().map(String::as_str).collect();
    let mut leaked = Vec::new();
    for bucket in ["known_led_candidates", "free_unclaimed"] {
        if let Some(arr) = data.get(bucket).and_then(Value::as_array) {
            for item in arr {
                let chip = item.get("chip").and_then(Value::as_str).unwrap_or("");
                let line = item.get("line").and_then(Value::as_u64).unwrap_or(0);
                let key = format!("{chip}:{line}");
                if protected.contains(key.as_str()) {
                    leaked.push(key);
                }
            }
        }
    }
    let cands = data.get("known_led_candidates").and_then(Value::as_array).map_or(0, Vec::len);
    let pruned = data.get("mux_claimed").and_then(Value::as_array).map_or(0, Vec::len);
    (
        cands > 0 && leaked.is_empty(),
        format!("known_candidates={cands} mux_pruned={pruned} leaked={leaked:?}"),
    )
}

pub fn check_electrical_readback(spec: &SelfTestSpec) -> CheckResult {
    let (rc, stdout, _) = led_ctl_run("--verify-electrical");
    let data: Value = serde_json::from_str(stdout.trim()).unwrap_or(Value::Null);
    let checked: BTreeSet<String> = data
        .get("states_checked")
        .and_then(Value::as_array)
        .map_or_default(|arr| {
            arr.iter()
                .filter_map(|s| s.get("state").and_then(Value::as_str).map(ToOwned::to_owned))
                .collect()
        });
    let missing: Vec<&str> = spec
        .expected_led_states
        .iter()
        .filter(|s| !checked.contains(s.as_str()))
        .map(String::as_str)
        .collect();
    let ok = rc == 0 && data.get("ok").and_then(Value::as_bool) == Some(true) && missing.is_empty();
    let mut detail = format!("checked={checked:?}");
    if !missing.is_empty() {
        let _ = write!(detail, " missing={missing:?}");
    }
    if let Some(errs) = data.get("errors").and_then(Value::as_array) && !errs.is_empty() {
        let _ = write!(detail, " errors={errs:?}");
    }
    (ok, detail)
}
