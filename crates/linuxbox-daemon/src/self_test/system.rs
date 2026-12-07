//! System-suite checks for native `linuxbox-daemon self-test`.

use std::path::Path;

use serde_json::Value;

use super::helpers::{
    CheckResult, SelfTestSpec, cmd_basename, format_utc_iso, get_ps_lines, is_executable,
    read_text, run_cmd, stat_uid_gid_mode, unix_secs_now, which_bin, with_user_passwd,
};

pub fn check_passwd_bash(spec: &SelfTestSpec) -> CheckResult {
    with_user_passwd(&spec.user, |pw| {
        let ok = pw.shell == "/bin/bash" && is_executable(Path::new("/bin/bash"));
        (ok, format!("uid={} shell={}", pw.uid, pw.shell))
    })
}

pub fn check_gnu_toolchain(_spec: &SelfTestSpec) -> CheckResult {
    let mut missing = Vec::new();
    let mut versions = Vec::new();
    for (tool, expect) in [("bash", "GNU bash"), ("ls", "GNU coreutils"), ("grep", "GNU grep")] {
        let Some(p) = which_bin(tool) else {
            missing.push(tool.to_string());
            continue;
        };
        let (_, stdout, stderr) = run_cmd(p.to_str().unwrap_or(tool), &["--version"]);
        let combined = if stdout.is_empty() { stderr } else { stdout };
        let first = combined.lines().next().unwrap_or("");
        if first.contains(expect) {
            versions.push(first.to_string());
        } else {
            missing.push(format!("{tool}(not {expect}: {first})"));
        }
    }
    for req_bin in ["su-exec", "sudo"] {
        if which_bin(req_bin).is_none() {
            missing.push(req_bin.to_string());
        }
    }
    if missing.is_empty() {
        (true, versions.into_iter().take(2).collect::<Vec<_>>().join("; "))
    } else {
        (false, format!("missing/mismatch: {}", missing.join(", ")))
    }
}

pub fn check_dir_permissions(_spec: &SelfTestSpec) -> CheckResult {
    let mut bad = Vec::new();
    for d in ["/etc/X11", "/etc/X11/xorg.conf.d", "/etc/init.d"] {
        let p = Path::new(d);
        if !p.is_dir() {
            bad.push(format!("{d}:missing"));
            continue;
        }
        let Some((_, _, mode)) = stat_uid_gid_mode(p) else {
            bad.push(format!("{d}:stat_err"));
            continue;
        };
        if (mode & 0o755) != 0o755 {
            bad.push(format!("{d}:mode=0o{mode:o}"));
        }
    }
    if bad.is_empty() {
        (true, "all >= 0755".into())
    } else {
        (false, bad.join(", "))
    }
}

pub fn check_home_ownership(spec: &SelfTestSpec) -> CheckResult {
    with_user_passwd(&spec.user, |pw| {
        let mut issues = Vec::new();
        match stat_uid_gid_mode(Path::new(&pw.home)) {
            Some((uid, gid, _)) if uid == pw.uid && gid == pw.gid => {}
            Some((uid, gid, _)) => issues.push(format!("{} uid={uid} gid={gid}", pw.home)),
            None => issues.push(format!("{} missing", pw.home)),
        }
        let xauth = Path::new(&pw.home).join(".Xauthority");
        if xauth.exists()
            && let Some((uid, _, _)) = stat_uid_gid_mode(&xauth)
            && uid != pw.uid
        {
            issues.push(format!(".Xauthority uid={uid}"));
        }
        if issues.is_empty() {
            (true, format!("{} uid={}", pw.home, pw.uid))
        } else {
            (false, issues.join("; "))
        }
    })
}

pub fn check_kernel_memory(_spec: &SelfTestSpec) -> CheckResult {
    let oom = read_text("/proc/sys/vm/oom_kill_allocating_task").trim().to_string();
    let has_zram = read_text("/proc/swaps").contains("zram");
    let zram_lz4 = read_text("/sys/block/zram0/comp_algorithm").contains("[lz4]");
    let ok = oom == "0" && has_zram && zram_lz4;
    (ok, format!("oom_kill_allocating_task={oom}, zram_swap={has_zram}, lz4={zram_lz4}"))
}

pub fn check_openrc_clean(_spec: &SelfTestSpec) -> CheckResult {
    let boot_ok = Path::new("/etc/runlevels/boot/box-performance").exists();
    let early_ok = Path::new("/etc/runlevels/sysinit/leds-early").exists();
    let ready_ok = Path::new("/etc/runlevels/default/boot-ready").exists();
    let default_conflict = Path::new("/etc/runlevels/default/box-performance").exists();
    let deptree_live = read_text("/run/openrc/deptree");
    let deptree_cache = read_text("/var/cache/rc/deptree");
    let deptree_ok = ["leds-early", "boot-ready"]
        .into_iter()
        .filter(|svc| Path::new(&format!("/etc/init.d/{svc}")).exists())
        .all(|svc| {
            deptree_live.contains(svc) && (deptree_cache.is_empty() || deptree_cache.contains(svc))
        });
    let (rc, stdout, stderr) = run_cmd("rc-service", &["box-performance", "status"]);
    let started = rc == 0 && (stdout.contains("started") || stderr.contains("started"));
    let clock_skew = Path::new("/run/openrc/clock-skewed").exists();
    let power_state = read_text("/run/linuxbox_power_state").trim().to_string();
    let ok = boot_ok && early_ok && ready_ok && !default_conflict && deptree_ok && started && !clock_skew && power_state != "booting";
    (
        ok,
        format!(
            "boot={boot_ok} early={early_ok} ready={ready_ok} default_conflict={default_conflict} \
             deptree_ok={deptree_ok} clock_skew={clock_skew} status_rc={rc} power_state={power_state}"
        ),
    )
}

pub fn check_no_bloat_daemons(spec: &SelfTestSpec) -> CheckResult {
    let ps_rows = get_ps_lines();
    let disallowed = ["sleep-inhibitor", "haveged", "mpd", "shairport-sync", "mosquitto"];
    let mut active = Vec::new();
    for name in disallowed {
        if spec.expected_default_services.iter().any(|s| s == name) {
            continue;
        }
        let found = ps_rows.iter().any(|(_, _, args)| {
            cmd_basename(args) == name || args.contains(&format!("/{name}"))
        });
        if found {
            active.push(name);
        }
    }
    if active.is_empty() {
        (true, "none".into())
    } else {
        (false, format!("running={}", active.join(",")))
    }
}

pub fn check_clock_valid(_spec: &SelfTestSpec) -> CheckResult {
    let secs = unix_secs_now();
    (secs >= 1_767_225_600, format_utc_iso(secs))
}

pub fn check_asound_default(spec: &SelfTestSpec) -> CheckResult {
    let path = Path::new("/etc/asound.conf");
    if !path.exists() {
        return (false, "missing /etc/asound.conf".into());
    }
    let raw = read_text("/etc/asound.conf");
    let card = if spec.audio_output.is_empty() { "HDMI" } else { spec.audio_output.as_str() };
    let ok = raw.contains(&format!("CARD={card}")) && raw.contains(&format!("card {card}"));
    (ok, format!("asound={card} found={ok}"))
}

pub fn check_etc_linuxbox_ownership(_spec: &SelfTestSpec) -> CheckResult {
    let mut bad = Vec::new();
    for p in [
        "/etc/linuxbox/leds.conf",
        "/etc/linuxbox/runtime.env",
        "/etc/linuxbox/constants.json",
        "/etc/linuxbox/i18n.json",
        "/etc/linuxbox/ir-actions.json",
        "/etc/linuxbox/profiles.json",
        "/etc/chrony/chrony.conf",
        "/usr/local/bin/led-ctl",
    ] {
        let path = Path::new(p);
        if !path.exists() {
            bad.push(format!("{p}:missing"));
            continue;
        }
        if let Some((uid, gid, _)) = stat_uid_gid_mode(path)
            && (uid != 0 || gid != 0)
        {
            bad.push(format!("{p}:uid={uid},gid={gid}"));
        }
    }
    for jp in ["/etc/linuxbox/constants.json", "/etc/linuxbox/i18n.json"] {
        if Path::new(jp).exists() && let Err(e) = serde_json::from_str::<Value>(&read_text(jp)) {
            bad.push(format!("{jp}:invalid_json:{e}"));
        }
    }
    if bad.is_empty() {
        (true, "root:root ok".into())
    } else {
        (false, bad.join("; "))
    }
}

pub fn check_ota_tmp_clean(_spec: &SelfTestSpec) -> CheckResult {
    let leftovers: Vec<&str> = [
        "/tmp/linuxbox_ota",
        "/run/linuxbox-ota.lock",
        "/tmp/btv_ota",
        "/run/btv-ota.lock",
    ]
    .into_iter()
    .filter(|p| Path::new(p).exists())
    .collect();
    if leftovers.is_empty() {
        (true, "clean".into())
    } else {
        (false, format!("leftover={}", leftovers.join(",")))
    }
}

pub fn check_eth0_no_apipa_conflict(_spec: &SelfTestSpec) -> CheckResult {
    let (_, stdout, _) = run_cmd("ip", &["-4", "-o", "addr", "show", "dev", "eth0"]);
    let addrs: Vec<String> = stdout
        .lines()
        .filter_map(|ln| {
            let mut toks = ln.split_whitespace();
            while let Some(t) = toks.next() {
                if t == "inet" {
                    return toks.next().map(ToOwned::to_owned);
                }
            }
            None
        })
        .collect();
    let has_lan = addrs.iter().any(|a| !a.starts_with("169.254.") && !a.starts_with("127."));
    let has_apipa = addrs.iter().any(|a| a.starts_with("169.254."));
    let ps_rows = get_ps_lines();
    let nm_running = ps_rows.iter().any(|(_, _, args)| cmd_basename(args) == "NetworkManager");
    let dhcpcd_running = ps_rows
        .iter()
        .any(|(_, _, args)| cmd_basename(args).trim_end_matches(':') == "dhcpcd");
    let legacy_nm = Path::new("/etc/NetworkManager/conf.d/10-btv-wifi-dhcp.conf").exists();
    let ok = !((has_lan && has_apipa) || (nm_running && dhcpcd_running) || legacy_nm);
    let addr_txt = if addrs.is_empty() { "no ipv4".into() } else { addrs.join(", ") };
    (ok, format!("{addr_txt} | nm={nm_running} dhcpcd={dhcpcd_running} legacy_nm={legacy_nm}"))
}
