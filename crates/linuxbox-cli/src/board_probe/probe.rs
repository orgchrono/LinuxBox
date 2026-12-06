use anyhow::{bail, Result};

use crate::context::AppContext;
use crate::ssh::run_remote_python;

use super::BoardProbeReport;

pub(crate) fn probe_host_report(ctx: &AppContext, ip: &str) -> Result<BoardProbeReport> {
    let led_ctl_bin = linuxbox_schema::DEFAULTS.paths.led_ctl_bin.as_str();
    let hw_probe_bin = linuxbox_schema::DEFAULTS.paths.hw_probe_bin.as_str();
    let daemon_bin = linuxbox_schema::DEFAULTS.paths.daemon_bin.as_str();
    let py = format!(
        r#"import glob, json, os, platform, re, subprocess
HW_PROBE_BIN = {hw_probe_bin:?}
LED_CTL_BIN = {led_ctl_bin:?}
DAEMON_BIN = {daemon_bin:?}
for cmd in ([DAEMON_BIN, "hw-probe", "--json"], ["/usr/bin/python3", HW_PROBE_BIN, "--json"]):
    if os.path.isfile(cmd[0]) and (cmd[0] == "/usr/bin/python3" and os.path.isfile(HW_PROBE_BIN) or cmd[0] != "/usr/bin/python3"):
        hw = subprocess.run(cmd, capture_output=True, text=True)
        if hw.returncode == 0 and hw.stdout.strip().startswith("{{"):
            print("LINUXBOX_BOARD_PROBE_JSON:" + hw.stdout.strip())
            raise SystemExit(0)

def read_str(p):
    try:
        return open(p, "rb").read().replace(b"\x00", b"\n").decode("utf-8", errors="ignore").strip()
    except OSError:
        return ""
model = read_str("/proc/device-tree/model").splitlines()[0] if os.path.exists("/proc/device-tree/model") else "unknown"
compat = [s for s in read_str("/proc/device-tree/compatible").splitlines() if s]
ram_mb = 0
if os.path.exists("/proc/meminfo"):
    for ln in open("/proc/meminfo", encoding="utf-8", errors="ignore"):
        if ln.startswith("MemTotal:"):
            kb = int(re.findall(r"\d+", ln)[0])
            ram_mb = max(1, round(kb / 1024))
            break
blocks = []
storage_kind = "emmc"
has_mmc = False
has_sd = False
for b in sorted(glob.glob("/sys/block/*")):
    bn = os.path.basename(b)
    if bn.startswith(("loop", "ram", "zram")):
        continue
    sz = int(open(f"{{b}}/size").read().strip()) if os.path.exists(f"{{b}}/size") else 0
    dt_f = f"{{b}}/device/type"
    if os.path.isfile(dt_f):
        tv = open(dt_f, encoding="utf-8", errors="ignore").read().strip().upper()
        if tv == "MMC":
            has_mmc = True
        elif tv == "SD":
            has_sd = True
    blocks.append(f"{{bn}}({{round(sz * 512 / (1024**3), 2)}}GiB)")
if not has_mmc and has_sd:
    storage_kind = "sd"
alsa = []
ap = subprocess.run(["aplay", "-l"], capture_output=True, text=True)
if ap.returncode == 0:
    alsa = [ln.strip() for ln in ap.stdout.splitlines() if ln.strip().startswith("card ")]
nets = []
mac_ouis = []
for n in sorted(glob.glob("/sys/class/net/*")):
    bn = os.path.basename(n)
    if bn == "lo":
        continue
    nets.append(bn)
    af = f"{{n}}/address"
    if os.path.isfile(af):
        mac = open(af, encoding="utf-8", errors="ignore").read().strip().lower()
        pts = mac.split(":")
        if len(pts) == 6 and not mac.startswith("00:00:00"):
            oui = ":".join(pts[:3])
            if oui not in mac_ouis:
                mac_ouis.append(oui)
bts = [os.path.basename(b) for b in sorted(glob.glob("/sys/class/bluetooth/hci*"))]
inputs = []
for ev in sorted(glob.glob("/dev/input/event*")):
    nf = f"/sys/class/input/{{os.path.basename(ev)}}/device/name"
    nm = open(nf, encoding="utf-8", errors="ignore").read().strip() if os.path.isfile(nf) else ""
    inputs.append(f"{{os.path.basename(ev)}}:{{nm}}")
led_insp = None
for lcmd in ([DAEMON_BIN, "led-ctl", "--inspect-json"], ["/usr/bin/python3", LED_CTL_BIN, "--inspect-json"]):
    if os.path.isfile(lcmd[0]) and (lcmd[0] != "/usr/bin/python3" or os.path.exists(LED_CTL_BIN)):
        lr = subprocess.run(lcmd, capture_output=True, text=True)
        if lr.returncode == 0 and lr.stdout.strip().startswith("{{"):
            led_insp = json.loads(lr.stdout); break
rep = {{
    "model": model,
    "compatible": compat,
    "uname_arch": platform.machine(),
    "storage_kind": storage_kind,
    "mac_ouis": mac_ouis,
    "ram_mb": ram_mb,
    "blocks": blocks,
    "alsa_cards": alsa,
    "net_ifaces": nets,
    "bt_adapters": bts,
    "input_devices": inputs,
    "led_inspect": led_insp,
}}
print("LINUXBOX_BOARD_PROBE_JSON:" + json.dumps(rep))
"#
    );
    let res = run_remote_python(ip, &ctx.config.device, &py, true)?;
    if !res.status.success() {
        bail!(
            "{}",
            linuxbox_i18n::tf(
                linuxbox_i18n::MsgKey::ErrorsBoardProbeFailed,
                &[
                    ("host", ip),
                    ("stderr", &String::from_utf8_lossy(&res.stderr)),
                ],
            )
        );
    }
    let stdout = String::from_utf8_lossy(&res.stdout);
    let json_line = stdout
        .lines()
        .find_map(|l| l.strip_prefix("LINUXBOX_BOARD_PROBE_JSON:"))
        .ok_or_else(|| {
            anyhow::anyhow!(
                "{}",
                linuxbox_i18n::t(linuxbox_i18n::MsgKey::ErrorsBoardProbeMissing)
            )
        })?;
    Ok(serde_json::from_str(json_line)?)
}

fn run_checked_remote_py(ctx: &AppContext, ip: &str, py: &str) -> Result<std::process::Output> {
    let res = run_remote_python(ip, &ctx.config.device, py, true)?;
    if !res.status.success() {
        bail!(
            "{}",
            linuxbox_i18n::tf(
                linuxbox_i18n::MsgKey::ErrorsDevCmdFailed,
                &[
                    ("host", ip),
                    ("stderr", &String::from_utf8_lossy(&res.stderr)),
                ],
            )
        );
    }
    Ok(res)
}

pub(crate) fn run_dev_toggle(ctx: &AppContext, ip: &str, args_py: &str) -> Result<()> {
    let hw_probe_bin = linuxbox_schema::DEFAULTS.paths.hw_probe_bin.as_str();
    let daemon_bin = linuxbox_schema::DEFAULTS.paths.daemon_bin.as_str();
    let py = format!(
        "import os, subprocess, sys\ncmd = [{daemon_bin:?}, 'hw-probe', {args_py}] if os.path.isfile({daemon_bin:?}) else ['/usr/bin/python3', {hw_probe_bin:?}, {args_py}]\nres = subprocess.run(cmd, capture_output=True, text=True)\nsys.stdout.write(res.stdout); sys.stderr.write(res.stderr); sys.exit(res.returncode)"
    );
    let _ = run_checked_remote_py(ctx, ip, &py)?;
    Ok(())
}

pub(crate) fn fetch_remote_exported_toml(
    ctx: &AppContext,
    ip: &str,
    remote_id: &str,
) -> Result<String> {
    let hw_probe_bin = linuxbox_schema::DEFAULTS.paths.hw_probe_bin.as_str();
    let daemon_bin = linuxbox_schema::DEFAULTS.paths.daemon_bin.as_str();
    let py = format!(
        concat!(
            "import importlib.machinery, importlib.util, os, subprocess, sys\n",
            "if os.path.isfile({daemon_bin:?}):\n",
            "    r = subprocess.run([{daemon_bin:?}, 'hw-probe', '--export-remote', '-', '--remote-id', {remote_id:?}], capture_output=True, text=True)\n",
            "    if r.returncode == 0 and r.stdout:\n",
            "        sys.stdout.write(r.stdout); raise SystemExit(0)\n",
            "loader = importlib.machinery.SourceFileLoader('linuxbox_hw_probe', {hw_probe_bin:?})\n",
            "spec = importlib.util.spec_from_loader('linuxbox_hw_probe', loader)\n",
            "mod = importlib.util.module_from_spec(spec); loader.exec_module(mod)\n",
            "print(mod.export_merged_remote_toml(remote_id={remote_id:?}), end='')",
        ),
        daemon_bin = daemon_bin,
        remote_id = remote_id,
        hw_probe_bin = hw_probe_bin,
    );
    let res = run_checked_remote_py(ctx, ip, &py)?;
    Ok(String::from_utf8_lossy(&res.stdout).replace("\r\n", "\n"))
}
