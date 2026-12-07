# Hardware Bench Debugging Guide (OBS, SSH, ADB & Optical LED Camera)

> **Language:** **English** · This guide unifies live bench capture, headless remote control, ADB forwarding, and smartphone camera LED calibration for LinuxBox devices.

---

## 1. Visual Verification via OBS / HDMI Capture (`linuxbox screen`)

When testing on a bench connected through an HDMI capture card (e.g., Blackmagic Design Intensity Pro / UltraStudio or USB UVC HDMI capture -> OBS Studio):

1. **EDID Auto-Protection (`linuxbox-daemon linuxtv-sync` / `linuxtv-init`)**:
   - LinuxBox reads `/sys/class/drm/card*-HDMI-A-*/{status,edid,modes}`.
   - Legacy capture sinks (`mfg == HXA`, `"BMD"` / `"BLACKMAGIC"`, or max DTD pixel clock `<= 75000 kHz`) stay locked to `1280x720@60` (`0128000720060.00000pstd`) with refresh-rate switching disabled (`adjustrefreshrate=0`), preventing "Invalid Format" dropouts in OBS.
   - Standard 1080p/4K TVs automatically enable `1920x1080@60` UI and a `4K@60/30/24 + 1080p@60/24 + 720p@60` Kodi whitelist with HDR flags.
   - Audio stays locked to **ALSA HDMI 48 kHz Fixed 2.0** (`channels=1`, `config=1`, `passthrough=false`, `streamsilence=1`).

2. **Capturing Live Screenshots (`OBS WebSocket v5` / Kodi / DRM / X11)**:
   ```sh
   linuxbox screen --mode obs --out .linuxbox/obs.png
   linuxbox screen --mode obs --obs-url http://127.0.0.1:4455/snapshot.png --out .linuxbox/obs.png
   linuxbox screen --mode auto --host <BOX_IP> --out .linuxbox/screen.png
   linuxbox screen --mode kodi --host <BOX_IP> --out .linuxbox/kodi.png
   ```
   - `--mode obs` *(no `--obs-url`)*: connects directly to **OBS Studio WebSocket v5** (`127.0.0.1:4455`, optional `LINUXBOX_OBS_PASSWORD`) and captures the active HDMI program scene PNG cleanly. Pass `--obs-url` only for HTTP snapshot URLs.
   - `--mode auto`: picks Kodi JSON-RPC/GBM screenshot in LinuxTV mode, or X11 root capture in PCBox mode.
   - `--mode drm`: grabs raw `/dev/fb0` or DRM framebuffer directly when neither Kodi nor X11 is responding.

---

## 2. SSH Diagnostics & Headless OTA Deployment

- **Clear stale askpass variables on Windows before SSH commands**:
  ```powershell
  Remove-Item Env:LINUXBOX_ASKPASS_*, Env:BTV_ASKPASS_* -ErrorAction SilentlyContinue
  linuxbox discover
  linuxbox dev status --host <BOX_IP>
  linuxbox test --host <BOX_IP> --suite all
  linuxbox logs --host <BOX_IP>
  ```
- **Live target daemon telemetry**:
  ```sh
  ssh box@<BOX_IP> "ps -eo pid,rss,args | grep -E 'linuxbox-daemon|kodi|Xorg'"
  ```
- **Fast OTA iteration (skipping apk downloads)**:
  ```sh
  linuxbox ota --host <BOX_IP> --skip-packages
  ```

---

## 3. Opt-In Android Debug Bridge (ADB TCP `:5555` & Pre-Flash)

LinuxBox embeds an opt-in native Rust **ADB TCP multiplexer (`linuxbox-daemon adb-daemon`, port `:5555`)** gated strictly by `/etc/linuxbox/dev-mode.json` (`enabled && adb_enabled`, closed by default). Once enabled via **`linuxbox dev enable --host <IP> --adb`**, Kodi Quick Menu -> Developer Mode, `linuxbox-control --tab dev`, or direct box CLI:

```sh
# Preferred host CLI workflow (mirrors Kodi Quick Menu & linuxbox-control --tab dev):
linuxbox dev enable --host <BOX_IP> --kodi-osd --adb
linuxbox dev status --host <BOX_IP>

# Or on-box over SSH:
sudo /usr/local/bin/linuxbox-daemon hw-probe --dev-enable --dev-set '{"adb_enabled":true}'

adb connect <BOX_IP>:5555
adb -s <BOX_IP>:5555 shell "id; uname -a; free -m"
adb -s <BOX_IP>:5555 exec-out "cat /etc/linuxbox/default-mode"
adb -s <BOX_IP>:5555 push local.bin /tmp/local.bin
adb -s <BOX_IP>:5555 pull /tmp/local.bin ./roundtrip.bin
adb -s <BOX_IP>:5555 forward tcp:18080 tcp:8080   # Headless JSON API tunnel
adb -s <BOX_IP>:5555 forward tcp:18085 tcp:8085   # Kodi JSON-RPC tunnel

# Always close ADB cleanly when finished:
linuxbox dev disable --host <BOX_IP>
```

For pre-flash stock Android TV Box extraction (`adb shell cat /proc/device-tree/compatible`, `dumpsys input`) or USB phone forwarding (`adb forward tcp:18080 tcp:8080`), standard `adb` works identically over Wi-Fi or USB.

---

## 4. Optical LED Matrix Calibration (`IP Webcam` / `iVCam`)

Every LED state (`green`, `lime`, `orange`, `red_weak`, `red_strong`, `off`) on common-cathode / charlieplexed / tri-state front panels is calibrated deterministically by toggling free GPIOs via `led-ctl --gpio-rpc` while sampling a smartphone HTTP camera stream:

1. Point a phone running **IP Webcam** (`http://<PHONE_IP>:8080/shot.jpg` or `/video`) or **e2eSoft iVCam** (exposed via a lightweight local Python/OpenCV HTTP snapshot bridge on `127.0.0.1:<PORT>/shot.jpg`) at the Box front-panel diffuser in dim ambient light.
2. Inspect pruned safe GPIO candidates (automatically excluding all SSOT `[[protected_gpios]]`, `RK322X_CRITICAL_BUS_PINS`, `gpiochip2:0..6`, and claimed `pinmux` pins):
   ```sh
   linuxbox leds inspect --host <BOX_IP>
   linuxbox leds electrical-probe --host <BOX_IP>
   ```
3. Run tri-state optical calibration and persist discovered states into `boards/<board>.toml`:
   ```sh
   linuxbox leds calibrate --host <BOX_IP> --camera http://<PHONE_IP>:8080/shot.jpg --apply-board
   # Or via ADB USB tunnel:
   linuxbox leds calibrate --host <BOX_IP> --camera http://127.0.0.1:18080/shot.jpg --apply-board
   # Re-calibrate only NET LEDs without touching Power states:
   linuxbox leds calibrate --host <BOX_IP> --window net --camera http://<PHONE_IP>:8080/shot.jpg --apply-board
   ```

---

## 5. UART Serial Console & Maskrom Recovery

- **UART Console (`115200 8N1`)**:
  ```sh
  linuxbox uart --port COM3 --baud 115200
  ```
- **U-Boot / Kernel Crash Triage**: confirm CMA reservation (`cma=128M`), VPU (`rk_vcodec` / `hantro-vpu`), GPU (`lima`), and Clockless OpenRC timestamps (`1970-01-01 00:00:01 UTC` inputs / `00:00:02 UTC` `deptree`).
- **USB Maskrom (`2207:320b`)**: hold Reset/Recovery button while connecting OTG USB, back up 4 MiB bootloader sectors first, then flash via `linuxbox flash`.
