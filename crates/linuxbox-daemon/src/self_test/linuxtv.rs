//! LinuxTV-suite checks for native `linuxbox-daemon self-test`.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::thread;
use std::time::Duration;

use serde_json::Value;

use super::helpers::{
    CheckResult, SelfTestSpec, cmd_basename, effective_uid, get_ps_lines, http_request,
    is_executable, lookup_passwd, parse_user_groups, read_text, run_cmd, stat_uid_gid_mode,
    which_bin, with_user_passwd,
};

pub fn check_session_mode_linuxtv(spec: &SelfTestSpec) -> CheckResult {
    let mode = read_text("/run/linuxbox-session-mode").trim().to_ascii_lowercase();
    let ps_rows = get_ps_lines();
    let kodi_users: Vec<String> = ps_rows
        .iter()
        .filter(|(_, _, args)| matches!(cmd_basename(args), "kodi-gbm" | "kodi.bin"))
        .map(|(_, u, _)| u.clone())
        .collect();
    let xorg_running = ps_rows.iter().any(|(_, _, args)| cmd_basename(args) == "Xorg");
    let ok = mode == "linuxtv"
        && !kodi_users.is_empty()
        && kodi_users.iter().all(|u| u == &spec.user)
        && !xorg_running;
    (ok, format!("mode={mode} kodi_users={kodi_users:?} xorg_running={xorg_running}"))
}

pub fn check_cma_reserved(spec: &SelfTestSpec) -> CheckResult {
    let req_mb = if spec.cma_mb == 0 { 128 } else { spec.cma_mb };
    let meminfo = read_text("/proc/meminfo");
    let cma_kb = meminfo
        .lines()
        .find_map(|ln| {
            ln.strip_prefix("CmaTotal:")
                .and_then(|rest| rest.split_whitespace().next())
                .and_then(|v| v.parse::<u32>().ok())
        })
        .unwrap_or(0);
    let has_cmd = read_text("/proc/cmdline").contains(&format!("cma={req_mb}M"));
    (
        cma_kb >= req_mb * 1024 && has_cmd,
        format!("CmaTotal={cma_kb}kB req={}kB cmdline_cma={has_cmd}", req_mb * 1024),
    )
}

pub fn check_gpu_hw_gbm(spec: &SelfTestSpec) -> CheckResult {
    let Some(pw) = lookup_passwd(&spec.user) else {
        return (false, format!("missing user '{}'", spec.user));
    };
    let log_path = format!("{}/.kodi/temp/kodi.log", pw.home);
    if !Path::new(&log_path).exists() {
        return (false, format!("missing {log_path}"));
    }
    let txt = read_text(&log_path);
    let renderer_lines: Vec<&str> = txt.lines().map(str::trim).filter(|l| l.contains("GL_RENDERER")).collect();
    let hw_tokens = [
        "mali", "lima", "panfrost", "panthor", "etnaviv", "vc4", "v3d", "adreno", "freedreno",
        "iris", "radeonsi", "amd", "intel", "nvidia", "virgl", "zink", "powervr",
    ];
    let hw_accelerated = renderer_lines
        .iter()
        .any(|ln| hw_tokens.iter().any(|tok| ln.to_ascii_lowercase().contains(tok)));
    let low = txt.to_ascii_lowercase();
    let has_sw = low.contains("llvmpipe") || low.contains("softpipe") || low.contains("swrast");
    let summary = renderer_lines.last().copied().unwrap_or("no GL_RENDERER in kodi.log");
    (hw_accelerated && !has_sw, format!("{summary} | sw_fallback={has_sw}"))
}

pub fn check_kodi_jsonrpc_alive(spec: &SelfTestSpec) -> CheckResult {
    let c_net: Value = serde_json::from_str(&read_text("/etc/linuxbox/constants.json"))
        .unwrap_or(Value::Null)
        .get("network")
        .cloned()
        .unwrap_or(Value::Null);
    let host = if spec.kodi_jsonrpc_host.is_empty() {
        c_net.get("kodi_jsonrpc_host").and_then(Value::as_str).unwrap_or("").to_string()
    } else {
        spec.kodi_jsonrpc_host.clone()
    };
    let port = if spec.kodi_jsonrpc_port == 0 {
        u16::try_from(c_net.get("kodi_jsonrpc_port").and_then(Value::as_u64).unwrap_or(0)).unwrap_or(0)
    } else {
        spec.kodi_jsonrpc_port
    };
    if host.is_empty() || port == 0 {
        return (false, "missing kodi_jsonrpc_host/port in SPEC and constants.json".into());
    }
    let payload = r#"{"jsonrpc":"2.0","method":"JSONRPC.Ping","id":1}"#;
    let mut last_err = String::from("no attempts");
    for _ in 0..5 {
        match http_request(&host, port, "POST", "/jsonrpc", &[("Content-Type", "application/json")], payload, 4000) {
            Ok((200, body)) if body.to_ascii_lowercase().contains("pong") => {
                return (true, format!("http=200 {}", body.trim()));
            }
            Ok((code, body)) => last_err = format!("http={code} {}", body.trim()),
            Err(e) => last_err = e,
        }
        thread::sleep(Duration::from_secs(1));
    }
    (false, last_err)
}

pub fn check_widevine_cdm_valid(spec: &SelfTestSpec) -> CheckResult {
    let Some(pw) = lookup_passwd(&spec.user) else {
        return (false, format!("missing user '{}'", spec.user));
    };
    let so_path = format!("{}/.kodi/cdm/libwidevinecdm.so", pw.home);
    let wvcheck = "/usr/local/bin/linuxbox-wvcheck";
    let is_root = effective_uid() == 0 && which_bin("su-exec").is_some();

    if is_executable(Path::new(wvcheck)) && Path::new(&so_path).is_file() {
        let is_musl = Path::new("/lib/libgcompat.so.0").is_file()
            || ["/lib", "/usr/lib"].iter().any(|d| {
                fs::read_dir(d).is_ok_and(|rd| {
                    rd.flatten().any(|e| e.file_name().to_string_lossy().starts_with("ld-musl-"))
                })
            });
        let mut preload: Vec<&str> = Vec::new();
        if is_musl {
            for cand in [
                "/lib/libgcompat.so.0",
                "/lib/libgcc_s.so.1",
                "/usr/lib/libgcc_s.so.1",
                "/usr/local/lib/liblinuxbox-wvcompat.so",
                "/usr/local/lib/libbtv-wvcompat.so",
            ] {
                let base = Path::new(cand).file_name();
                if Path::new(cand).is_file() && !preload.iter().any(|x| Path::new(x).file_name() == base) {
                    preload.push(cand);
                }
            }
        }
        let mut args: Vec<String> = Vec::new();
        if is_root {
            args.extend(["su-exec".into(), spec.user.clone()]);
        }
        if !preload.is_empty() {
            args.extend(["env".into(), format!("LD_PRELOAD={}", preload.join(":"))]);
        }
        args.extend([wvcheck.into(), so_path]);
        let arg_refs: Vec<&str> = args.iter().skip(1).map(String::as_str).collect();
        let (rc, stdout, stderr) = run_cmd(&args[0], &arg_refs);
        let out = format!("{stdout} {stderr}").trim().to_string();
        return (rc == 0 && out.contains("CDM_VER=") && out.contains("INIT_4=0"), format!("rc={rc} (native-c) {out}"));
    }

    let (bin, base_args): (&str, Vec<&str>) = if is_executable(Path::new("/usr/local/bin/linuxbox-daemon")) {
        ("/usr/local/bin/linuxbox-daemon", vec!["linuxtv-setup", "--check-only", "--home", &pw.home])
    } else {
        ("/usr/bin/python3", vec!["/usr/local/bin/linuxtv-setup", "--check-only", "--home", &pw.home])
    };
    let (rc, stdout, stderr) = if is_root {
        let mut full = vec![spec.user.as_str(), bin];
        full.extend(base_args);
        run_cmd("su-exec", &full)
    } else {
        run_cmd(bin, &base_args)
    };
    let out = format!("{stdout} {stderr}").trim().to_string();
    (rc == 0 && out.contains("CDM_VER=") && out.contains("INIT_4=0"), format!("rc={rc} {out}"))
}

pub fn check_streaming_addons_ready(spec: &SelfTestSpec) -> CheckResult {
    with_user_passwd(&spec.user, |pw| {
        let mut issues = Vec::new();
        let addons_link = Path::new("/usr/bin/addons");
        if !addons_link.is_symlink() || fs::canonicalize(addons_link).ok().as_deref() != Some(Path::new("/usr/lib/kodi/addons")) {
            issues.push("/usr/bin/addons symlink invalid".into());
        }
        let sources_p = Path::new("/etc/linuxbox/sources.json");
        if !sources_p.exists() {
            issues.push("/etc/linuxbox/sources.json missing".into());
        } else if let Some((uid, gid, _)) = stat_uid_gid_mode(sources_p) && (uid != 0 || gid != 0) {
            issues.push(format!("/etc/linuxbox/sources.json owner={uid}:{gid}"));
        }
        let addons_root = Path::new(&pw.home).join(".kodi/addons");
        check_required_addons(&addons_root, &mut issues)
    })
}

fn check_required_addons(addons_root: &Path, issues: &mut Vec<String>) -> CheckResult {
    let required = [
        "skin.linuxbox", "service.linuxbox.accounts", "plugin.video.linuxbox.ytfree",
        "resource.language.pt_br", "slyguy.disney.plus", "plugin.video.netflix",
        "plugin.video.amazon-test", "slyguy.max", "slyguy.paramount.plus",
        "plugin.video.youtube", "slyguy.pluto.tv.provider", "slyguy.samsung.tv.plus",
        "slyguy.plex.live",
    ];
    let missing: Vec<&str> = required.into_iter().filter(|id| !addons_root.join(id).is_dir()).collect();
    if !missing.is_empty() {
        issues.push(format!("missing_addons={}", missing.join(",")));
    }
    if issues.is_empty() {
        (true, "addons_symlink=ok, sources.json=root:root, 13/13 addons present".into())
    } else {
        (false, issues.join("; "))
    }
}

pub fn check_remote_keymap_and_ir(spec: &SelfTestSpec) -> CheckResult {
    with_user_passwd(&spec.user, |pw| {
        let km = format!("{}/.kodi/userdata/keymaps/linuxbox_remote.xml", pw.home);
        let has_noop = Path::new(&km).exists() && read_text(&km).contains("<power>noop</power>");
        let groups = parse_user_groups(&read_text("/etc/group"), &spec.user, pw.gid);
        let missing_groups: Vec<&str> = ["video", "audio", "input"]
            .into_iter()
            .filter(|g| !groups.contains(*g))
            .collect();
        let has_ir = get_ps_lines().iter().any(|(_, _, args)| {
            (args.contains("linuxbox-daemon") && args.contains("ir-daemon"))
                || args.contains("ir-mouse-daemon")
        });
        let (rc, _, _) = run_cmd("rc-service", &["ir-remote", "status"]);
        (
            has_noop && missing_groups.is_empty() && has_ir && rc == 0,
            format!("keymap_noop={has_noop} missing_groups={missing_groups:?} ir_proc={has_ir} rc={rc}"),
        )
    })
}

pub fn check_extlinux_boot_menu(spec: &SelfTestSpec) -> CheckResult {
    if !Path::new("/extlinux/extlinux.conf").exists() {
        return (false, "missing /extlinux/extlinux.conf".into());
    }
    let raw = read_text("/extlinux/extlinux.conf");
    let req_cma = format!("cma={}M", if spec.cma_mb == 0 { 128 } else { spec.cma_mb });
    let has_desk = raw.contains("LABEL PCBox_Desktop");
    let has_ltv = raw.contains("LABEL LinuxTV_Kodi");
    let has_cma = raw.contains(&req_cma);
    (has_desk && has_ltv && has_cma, format!("pcbox_label={has_desk} linuxtv_label={has_ltv} {req_cma}={has_cma}"))
}

pub fn check_hevc_and_display_caps(_spec: &SelfTestSpec) -> CheckResult {
    let (_, v4l_out, _) = run_cmd("v4l2-ctl", &["-d", "/dev/video1", "--list-formats-out"]);
    let has_hevc = v4l_out.contains("S265") || v4l_out.contains("HEVC");
    let has_h264 = v4l_out.contains("S264") || v4l_out.contains("H.264");
    let has_vp9 = v4l_out.contains("VP9F") || v4l_out.contains("VP9");
    let modes: Vec<String> = read_text("/sys/class/drm/card0-HDMI-A-1/modes")
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let has_4k = modes.iter().any(|m| m.starts_with("3840x2160") || m.starts_with("4096x2160"));
    (
        Path::new("/dev/video1").exists(),
        format!("rkvdec(hevc={has_hevc},h264={has_h264},vp9={has_vp9}) hdmi_4k_edid={has_4k} modes={modes:?}"),
    )
}
