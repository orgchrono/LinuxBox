use super::ScreenMode;

const CAPTURE_PY_BODY: &str = r#"PNG_MAGIC = b"\x89PNG\r\n\x1a\n"

def pids_of(name):
    res = subprocess.run(["pgrep", "-x", name], capture_output=True, text=True)
    return res.returncode == 0 and bool(res.stdout.strip())

def detect_mode():
    if REQ_MODE != "auto":
        return REQ_MODE
    if pids_of("kodi-gbm") or pids_of("kodi.bin"):
        return "kodi"
    if pids_of("Xorg") or pids_of("X"):
        return "x11"
    return "drm"

def capture_kodi():
    import pwd
    shot_path = "/tmp/linuxbox-shot.png"
    ipc_dir = IPC_DIR
    action_path = ACTION_PATH
    os.makedirs(ipc_dir, exist_ok=True)
    try:
        pw = pwd.getpwnam(BOX_USER)
        uid, gid = pw.pw_uid, pw.pw_gid
    except KeyError:
        uid, gid = os.getuid(), os.getgid()
    try:
        os.chown(ipc_dir, uid, gid)
        os.chmod(ipc_dir, 0o755)
    except OSError:
        pass
    try:
        os.unlink(shot_path)
    except OSError:
        pass
    payload = {"builtin": f"TakeScreenshot({shot_path})", "label": ""}
    tmp_act = action_path + ".tmp"
    with open(tmp_act, "w", encoding="utf-8") as fh:
        json.dump(payload, fh)
    try:
        os.chown(tmp_act, uid, gid)
        os.chmod(tmp_act, 0o644)
    except OSError:
        pass
    os.replace(tmp_act, action_path)
    try:
        os.chown(action_path, uid, gid)
        os.chmod(action_path, 0o644)
    except OSError:
        pass

    deadline = time.time() + 8.0
    last_len = -1
    while time.time() < deadline:
        if os.path.isfile(shot_path):
            try:
                sz = os.path.getsize(shot_path)
                if sz > 64 and sz == last_len:
                    data = open(shot_path, "rb").read()
                    if data.startswith(PNG_MAGIC):
                        try:
                            os.unlink(shot_path)
                        except OSError:
                            pass
                        return data
                last_len = sz
            except OSError:
                pass
        time.sleep(0.25)

    tail = ""
    klog = f"/home/{BOX_USER}/.kodi/temp/kodi.log"
    if os.path.isfile(klog):
        try:
            lines = open(klog, "r", encoding="utf-8", errors="ignore").read().splitlines()
            tail = " | ".join(lines[-5:])
        except OSError:
            pass
    raise RuntimeError(f"Timeout waiting for Kodi TakeScreenshot at {shot_path} (tail: {tail})")

def capture_x11():
    shot_path = "/tmp/linuxbox-x11-shot.png"
    try:
        os.unlink(shot_path)
    except OSError:
        pass
    su_exec = shutil.which("su-exec")
    tool = shutil.which("scrot") or shutil.which("import")
    if not tool:
        raise RuntimeError("Neither scrot nor ImageMagick 'import' is installed for X11 capture")
    cmd = ["scrot", "-o", shot_path] if os.path.basename(tool) == "scrot" else ["import", "-window", "root", shot_path]
    if os.geteuid() == 0 and su_exec and BOX_USER:
        cmd = [su_exec, BOX_USER, "env", "DISPLAY=:0", f"XAUTHORITY=/home/{BOX_USER}/.Xauthority"] + cmd
    else:
        os.environ.setdefault("DISPLAY", ":0")
        os.environ.setdefault("XAUTHORITY", f"/home/{BOX_USER}/.Xauthority")
    res = subprocess.run(cmd, capture_output=True, text=True)
    if res.returncode != 0 or not os.path.isfile(shot_path):
        raise RuntimeError(f"X11 capture failed (rc={res.returncode}): {res.stderr.strip()}")
    data = open(shot_path, "rb").read()
    try:
        os.unlink(shot_path)
    except OSError:
        pass
    return data

def _png_chunk(tag, data):
    return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)

def encode_rgb24_png(width, height, rgb_rows):
    ihdr = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    raw = bytearray()
    for row in rgb_rows:
        raw.append(0)
        raw.extend(row)
    idat = zlib.compress(bytes(raw), level=6)
    return PNG_MAGIC + _png_chunk(b"IHDR", ihdr) + _png_chunk(b"IDAT", idat) + _png_chunk(b"IEND", b"")

def capture_drm():
    if os.path.exists("/usr/local/bin/linuxbox-fbgrab"):
        try:
            data = subprocess.check_output(["/usr/local/bin/linuxbox-fbgrab"], timeout=4)
            if data.startswith(PNG_MAGIC):
                return data
        except Exception:
            pass
    vsz = open("/sys/class/graphics/fb0/virtual_size").read().strip()
    bpp = int(open("/sys/class/graphics/fb0/bits_per_pixel").read().strip())
    stride_path = "/sys/class/graphics/fb0/stride"
    width, height = [int(x) for x in vsz.split(",")[:2]]
    stride = int(open(stride_path).read().strip()) if os.path.exists(stride_path) else width * (bpp // 8)
    raw = open("/dev/fb0", "rb").read(stride * height)
    rows = []
    for y in range(height):
        line = raw[y * stride : y * stride + width * (bpp // 8)]
        if bpp == 32:
            out = bytearray(width * 3)
            out[0::3] = line[2::4]
            out[1::3] = line[1::4]
            out[2::3] = line[0::4]
            rows.append(bytes(out))
        elif bpp == 24:
            out = bytearray(width * 3)
            out[0::3] = line[2::3]
            out[1::3] = line[1::3]
            out[2::3] = line[0::3]
            rows.append(bytes(out))
        elif bpp == 16:
            out = bytearray()
            for x in range(0, len(line), 2):
                px = int.from_bytes(line[x : x + 2], "little")
                out.extend((((px >> 11) & 0x1F) * 255 // 31, ((px >> 5) & 0x3F) * 255 // 63, (px & 0x1F) * 255 // 31))
            rows.append(bytes(out))
        else:
            raise RuntimeError(f"Unsupported /dev/fb0 bpp={bpp}")
    return encode_rgb24_png(width, height, rows)

eff_mode = detect_mode()
if eff_mode == "kodi":
    png = capture_kodi()
elif eff_mode == "x11":
    png = capture_x11()
elif eff_mode == "drm":
    png = capture_drm()
else:
    raise RuntimeError(f"Unsupported remote screen mode: {eff_mode}")

print("LINUXBOX_SCREEN_MODE:" + eff_mode)
print("LINUXBOX_SCREEN_PNG_B64:" + base64.b64encode(png).decode("ascii"))
"#;

pub(crate) fn build_remote_capture_py(mode: ScreenMode, kodi_user: &str) -> String {
    let mode_str = mode.as_str();
    let ipc_dir = linuxbox_schema::DEFAULTS.paths.kodi_ipc_dir.as_str();
    let action_path = linuxbox_schema::DEFAULTS.paths.kodi_action_file.as_str();
    format!(
        "import base64, json, os, shutil, struct, subprocess, time, zlib\n\n\
         REQ_MODE = {mode_str:?}\n\
         BOX_USER = {kodi_user:?}\n\
         IPC_DIR = {ipc_dir:?}\n\
         ACTION_PATH = {action_path:?}\n\
         {CAPTURE_PY_BODY}"
    )
}
