# Native Screen Mirroring & Zero-WebView Phone Remote (`LinuxBox`)

LinuxBox provides low-latency phone input control (mouse, touchpad, keyboard, TV navigation, virtual Xbox-layout gamepad) and bidirectional screen mirroring without requiring a heavy WebView wrapper on mobile devices.

---

## 1. Zero-WebView `/dev/uinput` Control Transports

All transports feed the shared kernel virtual devices managed by [`input_uinput.rs`](../crates/linuxbox-daemon/src/input_uinput.rs) (`"LinuxBox Virtual Mouse & Keyboard"` and `"LinuxBox Virtual Gamepad"`):

| Transport | Endpoint | Latency | Use Case |
| :--- | :--- | :--- | :--- |
| **Tokenized UDP Bridge** | `udp://<BOX_IP>:8086` | `< 2 ms` | Real-time pointer motion (`M dx dy`), wheel (`W d`), clicks (`B`), keys (`K`), typing (`T`), gamepad (`G`, `A`), `PING`/`PONG` |
| **In-Process ADB Fast-Path** | `tcp://127.0.0.1:5555` (always-on loopback) or `tcp://<BOX_IP>:5555` (opt-in Wi-Fi Dev Mode) | `< 1 ms` | Persistent `linuxbox:input` stream or zero-fork `adb shell input keyevent\|text\|mouse\|click\|gamepad` |
| **SSH / Local CLI Wrapper** | `/usr/local/bin/input` -> `linuxbox-daemon input-bridge --send` | `< 3 ms` | Direct SSH scripts and terminal shortcuts (`input keyevent DPAD_UP`, `input gamepad a 1`) |
| **Kodi Native Remote** | `tcp://<BOX_IP>:8085` + EventServer `udp://<BOX_IP>:9777` | `< 5 ms` | Official **Kore** (Android) and **Official Kodi Remote** (iOS), discovered via Avahi mDNS |
| **Headless JSON API** | `POST http://<BOX_IP>:8080/api/input` | `~5 ms` | Authenticated automation / companion JSON endpoint (`linuxbox://pair` QR in `linuxbox-control` & Kodi) |

### Wire Line Format (UDP `:8086` & ADB `linuxbox:input`)

For UDP `:8086`, each datagram prefixes the pairing token from `/run/linuxbox-input-bridge.token` (rotated in `linuxbox-control` -> Cast tab or `POST /api/cast` `rotate_input_token`):

```text
<token> PING                 -> replies "PONG\n"
<token> M <dx> <dy>          -> relative mouse move (-127..127)
<token> W <delta>            -> scroll wheel (-16..16)
<token> B <left|right|middle> <0|1|2>   (0=up, 1=down, 2=tap)
<token> K <key|KEYCODE_*> <0|1|2>
<token> T <utf8-text>        -> types US-QWERTY keystrokes (max 160 chars)
<token> G <a|b|x|y|lb|rb|start|select|mode|thumbl|thumbr|dpad_*> <0|1>
<token> A <lx|ly|rx|ry|lt|rt> <value>
```

ADB `linuxbox:input` accepts the exact same commands line-delimited without repeating the UDP token per line. On the host CLI:

```sh
linuxbox remote --host 192.168.100.21 --token <HEX> --ping
linuxbox remote --pair-uri "linuxbox://pair?..." --move 20,-10 --click left
linuxbox remote --host 127.0.0.1 --transport adb --gamepad a:1
```

### Native Pairing QR URI (`linuxbox://pair?...`)

Displayed natively in **GTK3 `linuxbox-control` (`--tab qr` / `--tab cast`)** and Kodi Home (`cast-ctl qr-png --pair`, zero browser):

```text
linuxbox://pair?host=<LAN_IP>&http=8080&udp=8086&adb=5555&vnc=5900&kodi=8085&token=<TOKEN>
```

---

## 2. Screen Mirroring Matrix (`PCBox` / `LinuxTV`)

| Direction | Stack | Notes |
| :--- | :--- | :--- |
| **iOS -> LinuxBox** | **`UxPlay`** + `avahi-daemon` | Uses AirPlay Screen Mirroring natively from iPhone/iPad Control Center (`PCBox` X11 display `:0`, `1280x720@30` software decode + ALSA/Pulse audio). |
| **Android -> LinuxBox (Full Screen)** | **`scrcpy`** + `android-tools-adb` | Requires Android 11+ Wireless Debugging (`adb pair` + `adb connect` once on `/cast`, zero root); Android encodes H.264 in hardware while the box decodes cleanly at `1280x720@30`. |
| **Android -> LinuxBox (Media)** | **Kodi UPnP / DLNA** | Enabled declaratively in `linuxtv_sync.rs` (`services.upnp`, `services.upnprenderer`). |
| **LinuxBox (`PCBox`) -> Phone** | **`x11vnc`** (`:5900` RFB) | One-time 6-digit VNC PIN (`/run/linuxbox-vnc.pass`), advertised via Avahi `_rfb._tcp`; open natively in **AVNC** (Android) or **RealVNC Viewer** (iOS) without a browser. |

---

## 3. Avahi mDNS Service Discovery

`cast_ctl::ensure_avahi_services` publishes `/etc/avahi/services/linuxbox-remote.service` at `web-hub` startup:

- `_http._tcp` (`8080`): Headless LinuxBox JSON API & native QR metadata
- `_xbmc-jsonrpc-h._tcp` (`8085`): Kore / Official Kodi Remote
- `_linuxbox-input._udp` (`8086`): Companion `/dev/uinput` mouse/keyboard/gamepad bridge
- `_rfb._tcp` (`5900`, written while VNC is active): PCBox desktop screen share
