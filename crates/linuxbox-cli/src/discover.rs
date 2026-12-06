use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::thread;
use std::time::Duration;

use anyhow::Result;

use crate::context::AppContext;
use crate::ssh::run_ssh_command;

#[must_use]
pub fn has_ssh_banner(ip: IpAddr, timeout: Duration) -> bool {
    let addr = SocketAddr::new(ip, linuxbox_schema::DEFAULTS.network.ssh_port);
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, timeout) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(timeout));
    let mut buf = [0u8; 32];
    match stream.read(&mut buf) {
        Ok(n) if n >= 4 => buf[..n].windows(4).any(|w| w == b"SSH-"),
        _ => false,
    }
}

#[must_use]
pub fn verify_box_signature(ctx: &AppContext, ip: &str) -> bool {
    let Ok(parsed_ip) = ip.parse::<IpAddr>() else {
        return false;
    };
    if !has_ssh_banner(parsed_ip, Duration::from_millis(500)) {
        return false;
    }
    let check_cmd = "echo LINUXBOX_SIG_OK:$(cat /etc/hostname 2>/dev/null):$(uname -m 2>/dev/null)";
    if let Ok(out) = run_ssh_command(ip, &ctx.config.device, check_cmd)
        && out.status.success()
    {
        let stdout = String::from_utf8_lossy(&out.stdout);
        return stdout.contains("LINUXBOX_SIG_OK:");
    }
    false
}

fn detect_local_ipv4() -> Option<Ipv4Addr> {
    let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("8.8.8.8:80").ok()?;
    match sock.local_addr().ok()?.ip() {
        IpAddr::V4(v4) if !v4.is_loopback() => Some(v4),
        _ => None,
    }
}

fn resolve_hostname_candidates(ctx: &AppContext) -> Vec<String> {
    let mut cands = Vec::new();
    let dev = &ctx.config.device;
    let hosts = [
        dev.hostname.clone(),
        dev.mdns_hostname.clone(),
        format!("{}.lan", dev.hostname),
        format!("{}.home", dev.hostname),
    ];

    for h in hosts {
        if h.trim().is_empty() {
            continue;
        }
        if let Ok(addrs) = (h.as_str(), linuxbox_schema::DEFAULTS.network.ssh_port).to_socket_addrs() {
            for sa in addrs {
                if let IpAddr::V4(v4) = sa.ip()
                    && !v4.is_loopback()
                {
                    let s = v4.to_string();
                    if !cands.contains(&s) {
                        cands.push(s);
                    }
                }
            }
        }
    }

    for extra in [&ctx.state.last_discovered_ip, &dev.usb_gadget_ip] {
        let trimmed = extra.trim();
        if !trimmed.is_empty() && !cands.iter().any(|c| c == trimmed) {
            cands.push(trimmed.to_string());
        }
    }
    cands
}

fn emit_log(logs: &mut Vec<String>, quiet: bool, line: impl Into<String>) {
    let s = line.into();
    if !quiet {
        println!("{s}");
    }
    logs.push(s);
}

/// Discovers the target `LinuxBox` device via mDNS, state cache, or parallel LAN port-22 scan.
///
/// # Errors
/// Returns an error if persisting the discovered host state fails.
pub fn discover_box_with_options(
    ctx: &mut AppContext,
    subnet_override: Option<&str>,
    quiet: bool,
) -> Result<(Option<String>, Vec<String>)> {
    let mut logs = Vec::new();
    emit_log(
        &mut logs,
        quiet,
        "[sherlock] Checking hostname/mDNS and last known IP...",
    );
    for cand in resolve_hostname_candidates(ctx) {
        if verify_box_signature(ctx, &cand) {
            emit_log(
                &mut logs,
                quiet,
                format!("[sherlock] Box authenticated via SSH at {cand}"),
            );
            ctx.state.last_discovered_ip.clone_from(&cand);
            ctx.state.last_board.clone_from(&ctx.board.id);
            ctx.save_state()?;
            return Ok((Some(cand), logs));
        }
    }

    let (a, b, c, local_last) = if let Some(sub) = subnet_override {
        let parts: Vec<&str> = sub.trim().trim_end_matches('.').split('.').collect();
        if parts.len() == 3 {
            (
                parts[0].parse().unwrap_or(192),
                parts[1].parse().unwrap_or(168),
                parts[2].parse().unwrap_or(1),
                0u8,
            )
        } else {
            (192, 168, 1, 0)
        }
    } else if let Some(v4) = detect_local_ipv4() {
        let o = v4.octets();
        (o[0], o[1], o[2], o[3])
    } else {
        (192, 168, 1, 0)
    };

    emit_log(
        &mut logs,
        quiet,
        format!("[sherlock] Scanning subnet {a}.{b}.{c}.1..254 on port 22..."),
    );
    let targets: Vec<Ipv4Addr> = (1..=254u8)
        .filter(|&d| d != local_last)
        .map(|d| Ipv4Addr::new(a, b, c, d))
        .collect();

    let chunk_size = targets.len().div_ceil(32).max(1);
    let mut open_ips = Vec::new();
    thread::scope(|s| {
        let mut handles = Vec::new();
        for chunk in targets.chunks(chunk_size) {
            handles.push(s.spawn(move || {
                let mut found = Vec::new();
                for &ip in chunk {
                    if has_ssh_banner(IpAddr::V4(ip), Duration::from_millis(380)) {
                        found.push(ip.to_string());
                    }
                }
                found
            }));
        }
        for h in handles {
            if let Ok(mut part) = h.join() {
                open_ips.append(&mut part);
            }
        }
    });

    for ip in &open_ips {
        if verify_box_signature(ctx, ip) {
            emit_log(
                &mut logs,
                quiet,
                format!("[sherlock] Box authenticated via SSH at {ip}"),
            );
            ctx.state.last_discovered_ip.clone_from(ip);
            ctx.state.last_board.clone_from(&ctx.board.id);
            ctx.save_state()?;
            return Ok((Some(ip.clone()), logs));
        }
    }

    if open_ips.is_empty() {
        emit_log(
            &mut logs,
            quiet,
            format!("[sherlock] No host responded on port 22 in {a}.{b}.{c}.0/24."),
        );
    } else {
        emit_log(
            &mut logs,
            quiet,
            format!(
                "[sherlock] Hosts with SSH open on subnet (unverified signature): {}",
                open_ips.join(", ")
            ),
        );
    }
    Ok((None, logs))
}

/// Runs LAN discovery writing progress to stdout and returns the resolved IPv4 host if found.
///
/// # Errors
/// Returns an error if discovery or saving state fails.
pub fn discover_box(ctx: &mut AppContext, subnet_override: Option<&str>) -> Result<Option<String>> {
    discover_box_with_options(ctx, subnet_override, false).map(|(ip, _)| ip)
}

/// Resolves the target host from an explicit CLI override, LAN discovery, or config fallback.
///
/// # Errors
/// Returns an error if discovery fails.
pub fn pick_target_host(
    ctx: &mut AppContext,
    host_opt: Option<&str>,
    quiet: bool,
) -> Result<String> {
    match host_opt {
        Some(h) if !h.trim().is_empty() => Ok(h.trim().to_string()),
        _ => Ok(discover_box_with_options(ctx, None, quiet)?
            .0
            .unwrap_or_else(|| {
                crate::ssh::resolve_ssh_target(
                    None,
                    &ctx.config.device,
                    &ctx.state.last_discovered_ip,
                )
            })),
    }
}
