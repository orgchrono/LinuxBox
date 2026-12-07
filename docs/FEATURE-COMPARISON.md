# LinuxBox Feature Comparison Matrix

> Language: **English** · [README](../README.md) · [Português (Brasil)](i18n/pt-BR/README.md) · [Español](i18n/es/README.md) · [SSOT Architecture](architecture-ssot.md)

This reference compares **LinuxBox** against alternative firmware stacks for low-cost ARM TV Boxes and details LinuxBox editions, control/debug channels, and streaming integrations. All LinuxBox runtime metrics below reflect the verified **BTV E9 (`XT-MX5_V01`, RK3229 / 1 GiB DDR3)** baseline alongside the declarative SSOT catalogs.

---

## 1. Platform Comparison (`RK322x / Multi-ARM TV Box` Stack)

| Dimension | LinuxBox | Stock Android TV Box | Armbian Minimal / Desktop | LibreELEC (`RK322x`) |
| :--- | :--- | :--- | :--- | :--- |
| **Boot Storage & Rootfs** | Direct **internal eMMC** (`rkdeveloptool` Maskrom), single-partition 3-layer Alpine (`minirootfs -> core-rootfs -> tv/pc-rootfs`), zero SD card after flash | Closed Android NAND/eMMC partitions (`system` / `vendor` / `userdata`) | Debian/Ubuntu on SD or eMMC; heavier `systemd` + glibc footprint | Dedicated SD/eMMC SquashFS read-only media appliance |
| **Measured / Idle RAM (`1 GiB` Box)** | **207–239 MiB** used in LinuxTV (`kodi-gbm` 141–175 MiB PSS); **~218 MiB** used in PCBox; `512 MiB` `zram` (`lz4`, `swappiness=80`, `vfs_cache_pressure=65`, `page-cluster=0`, MGLRU) | ~550–850 MiB used continuously by Android runtime & background APKs | ~320–550 MiB in X11/desktop; ~180 MiB minimal CLI | ~250–320 MiB dedicated Kodi only |
| **Video Decode & GPU** | Mainline **Kodi 21 Omega GBM** (`Mali-400` Lima `simple_ondemand`), `cma=128M`, isolated **FFmpeg 6.0.1 V4L2-Request** (`rkvdec` + `hantro`) + multi-core CPU fallback + **Widevine L3** | Vendor HAL + proprietary blobs frozen on old kernel | Manual Mesa/FFmpeg configuration; no pre-tuned Kodi GBM streaming isolation | Upstream Kodi GBM + V4L2-Request + Widevine |
| **Dual-Mode (TV + PC)** | **Built-in Dual-Mode:** boots directly into **LinuxTV** and switches hot to **PCBox** (`E16` + native GTK3 `linuxbox-control` + C11 `linuxbox-perf-hud` + native Linux tools + headless `:8080` JSON API) on one unified rootfs | Android launcher + mobile APKs only (no real X11 Linux workstation) | Desktop only unless manually scripted | Media center only (no general desktop browser/tools) |
| **Configuration & Schemas** | **100% SSOT (`TOML` -> 8 JSON Schemas)** across boards, editions, remotes, profiles, defaults, 3 locales (`i18n`), and `sources.toml` | Binary properties + undocumented APK overrides | Imperative `/etc/*` config per image | GUI settings + `advancedsettings.xml` |
| **Deployment & Rollback** | **7-phase transactional SSH OTA** (`linuxbox deploy`) with snapshot backup, `Verify Gate`, automatic rollback, and token preservation | Risky zip OTA / manual USB re-flash | Manual `apt` / `rsync` without Kodi-safe gate | `.tar` image update on reboot |
| **Front-Panel LEDs** | **200 Hz RT Rust PWM** (`linuxbox-daemon led-daemon`) + gamma 2.0 dimmer + optical calibration + protected GPIO & RK322x bus guards + U-Boot FIT silent `NET` | Closed kernel driver (often stays bright at standby) | Basic `gpio-leds` trigger only | Basic `gpio-leds` trigger only |
| **IR Remote Control** | **Dual-mode (`linuxtv` / `pcbox`)**, `/dev/lirc0` scancode bypass, virtual `/dev/uinput` mouse toggle, 1-to-1 Kodi & native/API live remapper | Fixed `kl` keylayout mapped to Android keycodes | Manual `ir-keytable` without Kodi OSD/PCBox toggle | LIRC / `ir-keytable` media keys only |
| **Access & Diagnostics** | **SSH (`:22`)**, **Headless JSON/QR/UDP API (`:8080`)**, **Kodi JSON-RPC (`:8085`)**, **opt-in ADB TCP (`:5555`)**, native **OBS WebSocket v5 (`:4455`)** screen capture | ADB (`:5555` often open or locked), no native OpenRC control API | SSH only unless extra web panels are installed | SSH + Kodi Web UI (`:8080`) |

---

## 2. LinuxBox Editions (`editions/*.toml`)

| Edition | Builder Target | Rootfs Layers | Default Mode | Runtime Mode Switch | RAM (`est.` / `measured`) | Primary Use Case |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **`linuxbox`** *(Default)* | `linuxbox` | `minirootfs`, `core-rootfs`, `tv-rootfs`, `pc-rootfs` | `linuxtv` | Yes (`LinuxTV <-> PCBox`) | `310 MB` est. (**207–239 MiB** LinuxTV / **~218 MiB** PCBox on BTV E9) | Flagship living-room OS: instant Kodi Smart TV on boot + on-demand Linux desktop |
| **`core`** | `core` | `minirootfs`, `core-rootfs` | `headless` | No | `75 MB` est. | Headless OpenRC node for `nas-cloud`, `iot-print-cam`, `jukebox`, or `kiosk` |
| **`libreelec`** | `libreelec` | `libreelec` | `libreelec` | No | `300 MB` est. | Upstream LibreELEC RK322x image patched with SSOT board DTB, IR keymap, and LED rules |

---

## 3. Control, Transport & Debugging Channels

| Channel | Default Port / Transport | Security & Lifecycle | Supported Capabilities | Best Fit |
| :--- | :--- | :--- | :--- | :--- |
| **SSH (`OpenSSH`)** | `:22` / LAN or USB Ethernet | Always available (`ssh_password` / ED25519 key via `linuxbox.toml`) | `linuxbox deploy` transactional OTA, `board match/probe`, `ir capture/test`, `leds calibrate`, `test --suite all`, `logs` | Full host orchestration, OTA updates, automated CI/E2E verification |
| **Opt-in ADB TCP (`linuxbox-daemon adb-daemon`)** | `:5555` / TCP | **Closed by default**; enabled only via `linuxbox dev enable --adb`, `hw-probe --dev-enable --dev-set '{"adb_enabled":true}'`, `linuxbox-control --tab dev`, or Kodi Dev Menu | Standard ADB `CNXN`, `OPEN` interactive/command `shell:` & `exec:`, `SYNC v1` (`push`/`pull`/`stat`/`list`), and `tcp:` port forwarding (`adb forward tcp:18080 tcp:8080`) | Android toolchain compatibility (`adb push/pull/forward`), quick JSON API / JSON-RPC tunneling |
| **Headless Control API (`linuxbox-daemon web-hub`)** | `:8080` / HTTP JSON | LAN loopback + CSRF + LAN session auth (`/api/auth/status`) + blind password rotation (`auth-ctl`) | Zero HTML/JS/CSS: pure JSON API (`/api/accounts`, `/api/leds`, `/api/settings`, `/api/dev`, `/api/cast`, `/api/telemetry`) powering native E16/GTK3 `linuxbox-control`, Kodi, CLI, and `linuxbox://pair` mobile companion | Native TV/desktop control & companion apps with minimal RAM/CPU overhead |
| **Kodi JSON-RPC (`kodi-gbm`)** | `:8085` / HTTP | Active while LinuxTV (`kodi-gbm`) is foreground | `JSONRPC.Ping`, navigation, `Files.GetDirectory`, `Player.GetProperties`/`SetAudioStream`, `NotifyAll` zero-eviction commands, framebuffer screenshot | Remote control scripting, E2E playback QA, add-on automation |
| **OBS Studio WebSocket v5** | `:4455` / Host WebSocket | Runs on host workstation (`127.0.0.1:4455`) | Native scene capture (`linuxbox screen --mode obs` without needing `--obs-url`) capturing true HDMI capture card output (`BMD HDMI` `720p60` / UVC) | Visual UI/subtitle/playback regression checking on real HDMI signal |
| **Serial UART** | `115200 8N1` (`COMx` / `/dev/ttyUSBx`) | Physical PCB header (`uart_console`) | Pre-network U-Boot FIT logs, early kernel panics, emergency root shell via `linuxbox uart` | Bootloader bring-up and Maskrom recovery |

---

## 4. Streaming & Free TV Ecosystem (`skin.linuxbox` + `service.linuxbox.accounts`)

| Platform / Provider | Add-on ID | Auth Track & Companion Flow | LinuxBox UX, Continuity & DRM Features |
| :--- | :--- | :--- | :--- |
| **Disney+** | `slyguy.disney.plus` | Track 2 — Native in-add-on TV login + mirrored official QR overlay + ephemeral TV keyboard | Brand card clearlogos + Wall `500` titles, **Skip Intro / Credits / Next Episode (`[OK]` prompt)**, DASH EOF stall/overrun guard, cross-episode audio-track persistence, lazy `pycaption` & bounded `5s` resume timeout, Widevine L3 |
| **Netflix** | `plugin.video.netflix` | Track 2 — Native in-add-on TV login + ephemeral TV keyboard | Wall `500` defaults across all views, VP9/HEVC hardware profile flags, session preserved across OTA (`nf_*.sqlite3`) |
| **Prime Video** | `plugin.video.amazon-test` | Track 2 — Native in-add-on TV login + ephemeral TV keyboard (deferred in `Addons33.db` until configured) | Episode thumbnails, Wall `6` view alignment |
| **HBO Max** | `slyguy.max` | Track 2 — Native in-add-on TV login + mirrored official QR overlay | Widevine L3 (`1080p` / `2160p` cap via VPU/CDM settings), `video_view_menus=false` tile layout |
| **Paramount+** | `slyguy.paramount.plus` | Track 2 — Native in-add-on TV login + mirrored official QR overlay | Shared SlyGuy proxy + lazy subtitle/metadata startup optimization |
| **YouTube (Official)** | `plugin.video.youtube` | Track 1 — Native in-add-on TV sign-in / OAuth flow | High-res (`5`) thumbnails, `access_manager.json` & `api_keys.json` preserved on OTA |
| **YouTube Livre (`ytfree`)** | `plugin.video.linuxbox.ytfree` | **No API Key required** (Track 3) | Native Rust InnerTube scraper (`Em Alta`, `Music`, `Gaming`, `News`, `Sports`, Search, Favorites, History), 3-way parallel `trending` fetch + 180s feed cache |
| **Pluto TV / Samsung TV Plus / Plex Live** | `slyguy.pluto.tv.provider`, `slyguy.samsung.tv.plus`, `slyguy.plex.live` | **Free / No login required** (Track 3) | Accessible from Streaming hub & IR `KEY_TV` shortcut (`kodi:free_tv`), hardware/CPU adaptive HLS playback |
