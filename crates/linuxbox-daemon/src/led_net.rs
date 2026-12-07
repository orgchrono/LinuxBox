//! Sysfs LED fallback, kernel gpio-leds release, `SoC` thermal sensor, and net interface probes.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::thread;
use std::time::Duration;

use crate::common::read_trimmed;
use crate::led_config_core::{DriveState, DriveTarget, LedConfig, PinKey};
use crate::led_effects_core::{NetHealth, NetIfaceInfo};

const LEDS_GPIO_DRIVER_DIR: &str = "/sys/bus/platform/drivers/leds-gpio";

const VIRTUAL_NET_PREFIXES: &[&str] = &[
    "br-", "docker", "veth", "virbr", "tun", "tap", "wg", "tailscale", "sit", "ip6tnl", "dummy",
];

pub fn sysfs_led_exists(label: &str) -> bool {
    !label.is_empty() && Path::new("/sys/class/leds").join(label).is_dir()
}

pub fn release_kernel_gpio_leds() {
    if let Ok(entries) = fs::read_dir("/sys/class/leds") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("linuxbox:") || name.starts_with("btv:") {
                return;
            }
        }
    }
    let driver = Path::new(LEDS_GPIO_DRIVER_DIR);
    if driver.join("gpio-leds").exists() && driver.join("unbind").exists() {
        let _ = fs::write(driver.join("unbind"), b"gpio-leds");
        thread::sleep(Duration::from_millis(30));
    }
}

pub fn gpio_only_targets(
    cfg: &LedConfig,
    targets: BTreeMap<PinKey, DriveTarget>,
) -> BTreeMap<PinKey, DriveTarget> {
    let sysfs_pins: BTreeSet<PinKey> = cfg
        .leds
        .values()
        .filter(|l| sysfs_led_exists(&l.label))
        .map(|l| (l.chip.clone(), l.line))
        .collect();
    if sysfs_pins.is_empty() {
        return targets;
    }
    targets
        .into_iter()
        .filter(|(k, _)| !sysfs_pins.contains(k))
        .collect()
}

pub fn apply_sysfs_fallback_if_any(
    cfg: &LedConfig,
    targets: &BTreeMap<PinKey, DriveTarget>,
    health: &NetHealth,
) {
    for (role, led) in &cfg.leds {
        if !sysfs_led_exists(&led.label) {
            continue;
        }
        let dir = Path::new("/sys/class/leds").join(&led.label);
        let trig_f = dir.join("trigger");
        let bri_f = dir.join("brightness");
        let max_b = read_trimmed(dir.join("max_brightness"))
            .and_then(|s| s.parse::<i32>().ok())
            .unwrap_or(1)
            .max(1);
        if role == "net_link"
            && cfg.net_mode == "activity"
            && health.status == "ok"
            && !health.active_iface.is_empty()
            && let Ok(avail) = fs::read_to_string(&trig_f)
            && avail.contains("netdev")
        {
            let _ = fs::write(&trig_f, b"netdev");
            let _ = fs::write(dir.join("device_name"), health.active_iface.as_bytes());
            for attr in ["link", "tx", "rx"] {
                let ap = dir.join(attr);
                if ap.exists() {
                    let _ = fs::write(ap, b"1");
                }
            }
            continue;
        }
        let key = (led.chip.clone(), led.line);
        let (st, duty) = targets.get(&key).copied().unwrap_or((led.off_state, None));
        let active = if led.active_low {
            st == DriveState::Low
        } else {
            st == DriveState::High
        };
        let pct = i64::from(duty.unwrap_or(100));
        let val = if active {
            let scaled = (i64::from(max_b).saturating_mul(pct).saturating_add(50)) / 100;
            i32::try_from(scaled).unwrap_or(max_b).max(1)
        } else {
            0
        };
        if trig_f.exists() {
            let _ = fs::write(&trig_f, b"none");
        }
        let _ = fs::write(bri_f, val.to_string().as_bytes());
    }
}

fn classify_net_iface(name: &str, sys_net: &Path) -> Option<&'static str> {
    if name.is_empty()
        || name == "lo"
        || VIRTUAL_NET_PREFIXES.iter().any(|p| name.starts_with(p))
    {
        return None;
    }
    let dir = sys_net.join(name);
    if dir.join("wireless").is_dir()
        || dir.join("phy80211").exists()
        || ["wlan", "wlp", "wlx"].iter().any(|p| name.starts_with(p))
    {
        return Some("wifi");
    }
    if ["eth", "end", "enp", "eno", "ens", "enx", "usb"]
        .iter()
        .any(|p| name.starts_with(p))
        || dir.join("device").exists()
    {
        return Some("wired");
    }
    None
}

pub fn read_net_ifaces() -> BTreeMap<String, NetIfaceInfo> {
    let mut out = BTreeMap::new();
    let sys_net = Path::new("/sys/class/net");
    let Ok(entries) = fs::read_dir(sys_net) else {
        return out;
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    names.sort();

    for name in names {
        let Some(kind) = classify_net_iface(&name, sys_net) else {
            continue;
        };
        let dir = sys_net.join(&name);
        let carrier = read_trimmed(dir.join("carrier")).is_some_and(|v| v == "1");
        let operstate = read_trimmed(dir.join("operstate"))
            .unwrap_or_else(|| "unknown".to_string())
            .to_ascii_lowercase();
        let rx = read_trimmed(dir.join("statistics/rx_bytes"))
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0);
        let tx = read_trimmed(dir.join("statistics/tx_bytes"))
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0);
        out.insert(
            name,
            NetIfaceInfo {
                kind: kind.to_string(),
                carrier,
                operstate,
                bytes: rx.saturating_add(tx),
            },
        );
    }
    out
}

pub fn iface_sig(ifaces: &BTreeMap<String, NetIfaceInfo>) -> Vec<(String, bool, String)> {
    ifaces
        .iter()
        .map(|(k, v)| (k.clone(), v.carrier, v.operstate.clone()))
        .collect()
}

pub fn read_ifaces_with_ipv4() -> Option<BTreeSet<String>> {
    #[cfg(target_os = "linux")]
    {
        let Ok(entries) = fs::read_dir("/sys/class/net") else {
            return None;
        };
        // SAFETY: Opening an AF_INET DGRAM socket requires no pointers and returns a valid fd or -1.
        let sock = unsafe { libc::socket(libc::AF_INET, libc::SOCK_DGRAM, 0) };
        if sock < 0 {
            return None;
        }
        let mut ok_ifaces = BTreeSet::new();
        for entry in entries.flatten() {
            let Ok(ifname) = entry.file_name().into_string() else {
                continue;
            };
            if ifname == "lo" || VIRTUAL_NET_PREFIXES.iter().any(|p| ifname.starts_with(p)) {
                continue;
            }
            // SAFETY: `libc::ifreq` is plain-old-data and zero-initialization is valid before setting `ifr_name`.
            let mut ifr: libc::ifreq = unsafe { std::mem::zeroed() };
            let bytes = ifname.as_bytes();
            let copy_len = bytes.len().min(ifr.ifr_name.len().saturating_sub(1));
            for i in 0..copy_len {
                ifr.ifr_name[i] = libc::c_char::from_ne_bytes([bytes[i]]);
            }
            // SAFETY: `sock` is an open AF_INET socket and `&mut ifr` points to initialized stack `ifreq` storage for SIOCGIFADDR (`0x8915`).
            let rc = unsafe { libc::ioctl(sock, 0x8915 as _, &mut ifr) };
            if rc == 0 {
                // SAFETY: `libc::sockaddr_in` is plain-old-data initialized to zero before byte copy.
                let mut sa_in: libc::sockaddr_in = unsafe { std::mem::zeroed() };
                // SAFETY: Copy `sockaddr_in` bytes out of packed/unaligned union storage safely on strict ARMv7.
                unsafe {
                    let src = std::ptr::from_ref(&ifr.ifr_ifru.ifru_addr).cast::<u8>();
                    std::ptr::copy_nonoverlapping(
                        src,
                        std::ptr::from_mut(&mut sa_in).cast::<u8>(),
                        std::mem::size_of::<libc::sockaddr_in>()
                            .min(std::mem::size_of::<libc::sockaddr>()),
                    );
                }
                let ip = std::net::Ipv4Addr::from(u32::from_be(sa_in.sin_addr.s_addr));
                let oct = ip.octets();
                if oct[0] != 0 && oct[0] != 127 && !(oct[0] == 169 && oct[1] == 254) {
                    ok_ifaces.insert(ifname);
                }
            }
        }
        // SAFETY: `sock` is a valid open file descriptor owned exclusively by this function.
        unsafe { libc::close(sock) };
        Some(ok_ifaces)
    }
    #[cfg(not(target_os = "linux"))]
    None
}

pub fn read_default_route_ifaces() -> Option<Vec<String>> {
    let txt = fs::read_to_string("/proc/net/route").ok()?;
    let mut routes: Vec<(u64, usize, String)> = Vec::new();
    for (order_idx, ln) in txt.lines().skip(1).enumerate() {
        let cols: Vec<&str> = ln.split_whitespace().collect();
        if cols.len() < 8 || cols[1] != "00000000" {
            continue;
        }
        let Ok(flags) = u32::from_str_radix(cols[3], 16) else { continue };
        let Ok(metric) = cols[6].parse::<u64>() else { continue };
        if (flags & 0x1) != 0 {
            routes.push((metric, order_idx, cols[0].to_string()));
        }
    }
    routes.sort();
    let mut ordered = Vec::new();
    for (_, _, name) in routes {
        if !ordered.contains(&name) {
            ordered.push(name);
        }
    }
    Some(ordered)
}

pub fn read_soc_temp_mc() -> Option<i32> {
    let mut best: Option<i32> = None;
    let Ok(entries) = fs::read_dir("/sys/class/thermal") else {
        return None;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("thermal_zone") {
            continue;
        }
        if let Some(raw) = read_trimmed(entry.path().join("temp"))
            && let Ok(val) = raw.parse::<i32>()
        {
            best = Some(best.map_or(val, |b| b.max(val)));
        }
    }
    best
}
