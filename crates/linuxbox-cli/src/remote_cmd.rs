//! Imperative zero-WebView CLI client (`linuxbox remote`) over UDP (:8086) or ADB TCP (:5555).

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use clap::{Args, ValueEnum};
use linuxbox_schema::DEFAULTS;

use crate::context::AppContext;
use crate::remote_core::{
    format_button, format_gamepad_btn, format_key, format_move, format_ping, format_text,
    format_wheel, pack_adb_frame, parse_move_pair, parse_pair_uri, unpack_adb_frame_header,
};
use crate::ssh::resolve_ssh_target;

const ADB_CNXN: u32 = 0x4e58_4e43;
const ADB_OPEN: u32 = 0x4e45_504f;
const ADB_OKAY: u32 = 0x5941_4b4f;
const ADB_CLSE: u32 = 0x4553_4c43;
const ADB_WRTE: u32 = 0x4554_5257;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum RemoteTransport {
    Udp,
    Adb,
}

#[derive(Debug, Args)]
pub struct RemoteArgs {
    /// Target host/IP (resolved from linuxbox.toml or --pair-uri if omitted)
    #[arg(long)]
    pub host: Option<String>,
    /// Target port (defaults to `DEFAULTS.network.input_udp_port` or `adb_tcp_port`)
    #[arg(long, default_value_t = 0)]
    pub port: u16,
    /// Native zero-WebView wire transport
    #[arg(long, value_enum, default_value_t = RemoteTransport::Udp)]
    pub transport: RemoteTransport,
    /// Pairing token from `/run/linuxbox-input-bridge.token` (UDP transport)
    #[arg(long)]
    pub token: Option<String>,
    /// Full `linuxbox://pair?...` URI copied from `/cast` QR card
    #[arg(long)]
    pub pair_uri: Option<String>,
    /// Measure round-trip latency with PING/PONG
    #[arg(long)]
    pub ping: bool,
    /// Relative mouse movement dx,dy
    #[arg(long = "move")]
    pub move_rel: Option<String>,
    /// Mouse click (left|right|middle)
    #[arg(long)]
    pub click: Option<String>,
    /// Mouse wheel ticks (-16..16)
    #[arg(long)]
    pub scroll: Option<i32>,
    /// Named key or Android keycode (`up`, `down`, `enter`, `back`, `DPAD_UP`, ...)
    #[arg(long)]
    pub key: Option<String>,
    /// Type UTF-8/ASCII text string
    #[arg(long = "type")]
    pub type_text: Option<String>,
    /// Gamepad button toggle (`a:1`, `a:0`, `dpad_up:1`, `start:1`, ...)
    #[arg(long)]
    pub gamepad: Option<String>,
}

fn collect_commands(args: &RemoteArgs, token: &str) -> Result<Vec<String>> {
    let mut cmds = Vec::new();
    if args.ping {
        cmds.push(format_ping(token));
    }
    if let Some(mv) = &args.move_rel {
        let (dx, dy) = parse_move_pair(mv).map_err(|e| anyhow::anyhow!("{e}"))?;
        cmds.push(format_move(token, dx, dy));
    }
    if let Some(btn) = &args.click {
        cmds.push(format_button(token, btn, 2).map_err(|e| anyhow::anyhow!("{e}"))?);
    }
    if let Some(wheel) = args.scroll {
        cmds.push(format_wheel(token, wheel));
    }
    if let Some(k) = &args.key {
        cmds.push(format_key(token, k, 2).map_err(|e| anyhow::anyhow!("{e}"))?);
    }
    if let Some(txt) = &args.type_text {
        cmds.push(format_text(token, txt).map_err(|e| anyhow::anyhow!("{e}"))?);
    }
    if let Some(gp) = &args.gamepad {
        cmds.push(format_gamepad_btn(token, gp).map_err(|e| anyhow::anyhow!("{e}"))?);
    }
    if cmds.is_empty() {
        cmds.push(format_ping(token));
    }
    Ok(cmds)
}

fn run_udp_remote(host: &str, port: u16, token: &str, args: &RemoteArgs) -> Result<()> {
    if token.is_empty() {
        bail!("UDP transport requires --token <hex> or --pair-uri <linuxbox://pair?...>");
    }
    let cmds = collect_commands(args, token)?;
    let sock = UdpSocket::bind("0.0.0.0:0")?;
    sock.set_read_timeout(Some(Duration::from_millis(1500)))?;
    let target = format!("{host}:{port}");
    for cmd in cmds {
        let started = Instant::now();
        sock.send_to(cmd.as_bytes(), &target)?;
        if cmd.ends_with(" PING") {
            let mut buf = [0u8; 64];
            let (n, src) = sock
                .recv_from(&mut buf)
                .with_context(|| format!("No PONG response from {target}"))?;
            let reply = String::from_utf8_lossy(&buf[..n]).trim().to_string();
            let ms = started.elapsed().as_secs_f64() * 1000.0;
            println!("{reply} from {src} in {ms:.2} ms");
        } else {
            println!("UDP sent to {target}");
        }
    }
    Ok(())
}

fn read_adb_frame(stream: &mut TcpStream) -> Result<(u32, u32, u32, Vec<u8>)> {
    let mut hdr = [0u8; 24];
    stream.read_exact(&mut hdr)?;
    let (cmd, a0, a1, len) =
        unpack_adb_frame_header(&hdr).context("Invalid ADB header from peer")?;
    let mut data = vec![0u8; len];
    if len > 0 {
        stream.read_exact(&mut data)?;
    }
    Ok((cmd, a0, a1, data))
}

fn run_adb_remote(host: &str, port: u16, args: &RemoteArgs) -> Result<()> {
    let cmds = collect_commands(args, "")?;
    let target = format!("{host}:{port}");
    let addr = target
        .to_socket_addrs()?
        .next()
        .with_context(|| format!("Failed to resolve {target}"))?;
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(3))
        .with_context(|| format!("ADB connect {target} failed"))?;
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    stream.set_nodelay(true)?;

    stream.write_all(&pack_adb_frame(ADB_CNXN, 0x0100_0001, 65536, b"host::linuxbox-cli\0"))?;
    let (cmd, _, _, banner) = read_adb_frame(&mut stream)?;
    if cmd != ADB_CNXN {
        bail!("Expected ADB CNXN reply");
    }
    let banner_txt = String::from_utf8_lossy(&banner);
    let local_id = 1u32;
    stream.write_all(&pack_adb_frame(ADB_OPEN, local_id, 0, b"linuxbox:input\0"))?;
    let (ocmd, remote_id, _, _) = read_adb_frame(&mut stream)?;
    if ocmd != ADB_OKAY {
        bail!("Device rejected linuxbox:input stream (banner: {banner_txt})");
    }

    for line in cmds {
        let started = Instant::now();
        let payload = format!("{line}\n");
        stream.write_all(&pack_adb_frame(ADB_WRTE, local_id, remote_id, payload.as_bytes()))?;
        loop {
            let (rcmd, _, _, rdata) = read_adb_frame(&mut stream)?;
            if rcmd == ADB_WRTE {
                stream.write_all(&pack_adb_frame(ADB_OKAY, local_id, remote_id, &[]))?;
                let msg = String::from_utf8_lossy(&rdata).trim().to_string();
                let ms = started.elapsed().as_secs_f64() * 1000.0;
                println!("ADB {msg} ({ms:.2} ms)");
                break;
            }
            if rcmd == ADB_CLSE {
                bail!("ADB input stream closed prematurely");
            }
        }
    }
    let _ = stream.write_all(&pack_adb_frame(ADB_CLSE, local_id, remote_id, &[]));
    Ok(())
}

/// Executes a zero-WebView remote input command over UDP `:8086` or ADB TCP `:5555`.
///
/// # Errors
/// Returns an error if arguments are invalid, the host is unreachable, or transport fails.
pub fn run_remote(ctx: &mut AppContext, args: &RemoteArgs) -> Result<()> {
    let parsed_uri = args.pair_uri.as_deref().map(parse_pair_uri).transpose().map_err(|e| anyhow::anyhow!("{e}"))?;
    let host = if let Some(h) = args.host.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        h.to_string()
    } else if let Some(ref p) = parsed_uri {
        p.host.clone()
    } else if !ctx.state.last_discovered_ip.trim().is_empty() {
        ctx.state.last_discovered_ip.trim().to_string()
    } else if let Ok(Some(ip)) = crate::discover::discover_box(ctx, None) {
        ip
    } else {
        resolve_ssh_target(None, &ctx.config.device, &ctx.state.last_discovered_ip)
    };
    let port = if args.port > 0 {
        args.port
    } else {
        match args.transport {
            RemoteTransport::Udp => parsed_uri.as_ref().map_or(DEFAULTS.network.input_udp_port, |p| p.udp_port),
            RemoteTransport::Adb => parsed_uri.as_ref().map_or(DEFAULTS.network.adb_tcp_port, |p| p.adb_port),
        }
    };
    match args.transport {
        RemoteTransport::Udp => {
            let tok = args
                .token
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .or_else(|| parsed_uri.as_ref().map(|p| p.token.clone()))
                .unwrap_or_default();
            run_udp_remote(&host, port, &tok, args)
        }
        RemoteTransport::Adb => run_adb_remote(&host, port, args),
    }
}
