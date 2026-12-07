# LinuxBox — SSOT Multi-Board Platform & LinuxTV/PCBox OS for ARM TV Boxes

> Language: **English** · [Português (Brasil)](docs/i18n/pt-BR/README.md) · [Español](docs/i18n/es/README.md)

**LinuxBox** (<https://github.com/orgchrono/LinuxBox>) is a reproducible, zero-hardcode **Single Source of Truth (SSOT)** operating system and cross-platform CLI orchestrator (`Windows`, `Linux`, `macOS`) for Rockchip RK322x / ARM TV Boxes.

### Compatible Devices (`RK3228A / RK3228B / RK3229`)

| Tier | Supported Devices | SSOT Profile / Onboarding |
| :--- | :--- | :--- |
| **Verified** | **BTV E9**, **BTV E9+**, **R29 (`XT-MX5_V01`)** | [`boards/btv-e9-xt-mx5.toml`](boards/btv-e9-xt-mx5.toml) |
| **Included Profiles** | **A95X R1 / Nexbox**, **MXQ 4K / MXQ Pro / V88 Mars (`R329Q`)**, **XMS6 / H96 Mini**, **RK3318 (`aarch64`)**, **Allwinner H616 (`aarch64`)**, **Amlogic S905X3 (`aarch64`)**, **Generic x86_64 (`amd64`)** | [`a95x-r1.toml`](boards/a95x-r1.toml) · [`mxq-4k.toml`](boards/mxq-4k.toml) · [`rk3229-xms6.toml`](boards/rk3229-xms6.toml) · [`rk3318-box.toml`](boards/rk3318-box.toml) · [`h616-tvbox.toml`](boards/h616-tvbox.toml) · [`amlogic-s905x3.toml`](boards/amlogic-s905x3.toml) · [`generic-x86-64.toml`](boards/generic-x86-64.toml) |
| **Community Bring-Up** | **MXQ Pro 4K (`R329Q_V2/V3`)**, **Scishion V88 / Piano / Pro**, **TX2 / TX2-R2**, **T95D / T95Z / T95K**, **Mini M8S (RK3229)**, **Beelink X2**, **MK809V**, **Q+ / Q-Box (RK3229)**, **Sunvell R69**, **XT-MX4N / R28**, Multi-ARM boxes | [`docs/COMPATIBLE-DEVICES.md`](docs/COMPATIBLE-DEVICES.md) via `linuxbox board match` / `board probe` |

It boots directly from internal **eMMC** via USB Maskrom (`rkdeveloptool` — zero SD card required after initial flash) using a **3-layer rootfs pipeline** (`minirootfs` -> `core-rootfs` -> `tv-rootfs` / `pc-rootfs`) declared across **3 canonical SSOT editions**:

| Edition (`editions/*.toml`) | Default Mode | Rootfs Layers | Est. RAM | Purpose |
| :--- | :--- | :--- | :--- | :--- |
| **`linuxbox`** *(Default)* | `linuxtv` | `minirootfs`, `core-rootfs`, `tv-rootfs`, `pc-rootfs` | ~310 MB | Flagship dual-mode: boots directly into **LinuxTV** and switches to **PCBox** desktop on demand (~3s) |
| **`core`** | `headless` | `minirootfs`, `core-rootfs` | ~75 MB | Ultra-lean headless OpenRC appliance (`<80 MiB` RAM) for NAS, IoT, Print/AirPlay, or servers |
| **`libreelec`** | `libreelec` | `libreelec` | ~300 MB | Upstream LibreELEC RK322x image patched with board DTB, IR keymap, and `led-ctl` |

In **`LinuxBox`**, **LinuxTV (`Kodi 21 Omega GBM + V4L2-Request VPU + Mali-400`)** is the primary foreground session (`DEFAULT LinuxTV_Kodi`), and **PCBox (`Nura OS E16 Desktop + Native GTK3 Control + C11 SSOT HUD + Headless JSON/QR API :8080`)** opens on demand via the Kodi Home bar (`Open PCBox`), Kodi Power menu (`PCBox (Desktop)`), JSON API (`http://box.local:8080/action`), IR button (`KEY_F6`, the remote's Mouse button), or `sudo mode-switch pcbox`. Pressing `KEY_TV` / `KEY_VIDEO` or running `sudo mode-switch linuxtv` switches straight back to LinuxTV. Zero browser HTML/JS/CSS is shipped by LinuxBox.

---

## Documentation Map

| Guide | Focus |
| :--- | :--- |
| [**About LinuxBox**](ABOUT.md) · [**Release Guide**](RELEASE.md) · [**What's Next**](WHATSNEXT.md) | Executive architecture summary, `rev 1` fingerprint baseline, flashing/CI release runbook, and post-release roadmap |
| [**Feature Comparison Matrix**](docs/FEATURE-COMPARISON.md) | LinuxBox vs Android TV / Armbian / LibreELEC, 3 editions, SSH vs ADB vs Web Hub, and streaming add-on capabilities |
| [**Project Blueprint & Architecture Deep Dive**](docs/ABOUT.md) | Why Armbian + Alpine `minirootfs` + BusyBox/OpenRC + LibreELEC VPU + Rust SSOT, ARM hardware interfaces, and 1 GiB RAM optimization |
| [**SSOT Architecture & Multi-Board Ecosystem**](docs/architecture-ssot.md) | `boards/*.toml`, `editions/*.toml`, `remotes/*.toml`, `profiles/*.toml`, `catalog/defaults.toml`, `i18n/*.toml`, `sources.toml`, 8 JSON Schemas, runtime rendering |
| [**LinuxTV, Kodi 21 VPU & EDID Display**](docs/linuxtv-kodi-vpu.md) | V4L2-Request + CPU fallback, Mali-400 `50 ms`, `24 MiB` cache, `1080p60` TV vs `720p60` OBS, `48 kHz` audio, `skin.linuxbox`, 3-track Accounts, instant `NotifyAll` menus & continuity |
| [**Hardware Reference: BTV E9 (`XT-MX5_V01`)**](docs/hardware-btv-e9.md) | Protected GPIOs, 125 Hz root-cgroup `SCHED_FIFO` RT Rust PWM LEDs (`led-ctl`), U-Boot `2026.04` FIT `fdt-1` cold-boot `NET` LED fix, optical calibration |
| [**LED Architecture, Mixing, Runtime & Camera Capture**](docs/LEDS.md) | Front-panel PCB topologies, RK322x GPIO safety & Hi-Z latch rule, secondary color mixing, `mali` tricolor effect, IR feedback pulse, and live IP Webcam / `e2eSoft iVCam` capture |
| [**Hardware Bench Debugging (OBS, SSH, ADB & LED Camera)**](docs/HARDWARE-DEBUG.md) | OBS WebSocket v5 (`:4455`), `linuxbox screen`, opt-in `adb-daemon` (`:5555`), IP Webcam / `e2eSoft iVCam` LED calibration, UART |
| [**Direct eMMC Flashing & OTA Pipeline**](docs/flashing-and-pipeline.md) | `linuxbox build`, static multi-arch `build-daemon`, 3-layer rootfs cache, Maskrom `rkdeveloptool`, 4 MiB eMMC backup, transactional `linuxbox deploy`, CI/CD |
| [**Screen Mirroring & Zero-WebView Remote**](docs/mirroring-and-remote.md) | UDP `:8086` + ADB `linuxbox:input` `/dev/uinput` mouse/keyboard/gamepad bridge, `linuxbox remote`, `UxPlay` AirPlay, `scrcpy`, `x11vnc`, Avahi mDNS & Kodi UPnP |
| [**Upstream References Matrix**](docs/UPSTREAM-REFERENCES.md) | Armbian `rk322x-box`, Nura/Alpine, LibreELEC `ilmich`, Kodi repos, SHA-256 verification, licenses |
| [**Contributing**](CONTRIBUTING.md) · [**Changelog**](CHANGELOG.md) · [**Roadmap**](docs/ROADMAP.md) | Adding boards (`board match` / `board probe`), Developer Mode (`dev`), dynamic IR (`ir capture`), agent skills, releases & milestones |
| **User Guides (i18n)** | [Português (Brasil)](docs/i18n/pt-BR/README.md) · [Español](docs/i18n/es/README.md) |

---

## Repository Layout

```text
LinuxBox/
├── Cargo.toml                  # Rust workspace (linuxbox-i18n + linuxbox-schema + linuxbox-daemon + linuxbox-cli)
├── ABOUT.md                    # Executive architecture overview, security model, and hybrid hardware design
├── RELEASE.md                  # Release baseline (`rev 1`), build/flash/OTA procedures, and GitHub Actions release flow
├── WHATSNEXT.md                # Post-release roadmap (SSV6051P Wi-Fi, multi-board images, PCBox Wayland eval)
├── CHANGELOG.md                # Release history (Keep a Changelog)
├── AGENTS.md                   # SSOT operational rules, pin guardrails, verification gates
├── CONTRIBUTING.md             # Board/remote onboarding, schema hygiene, PR checks
├── linuxbox.example.toml       # Annotated user configuration template (git-ignored linuxbox.toml via init)
├── sources.toml                # Pinned upstream URLs, [armbian], [rootfs], SHA-256 digests, Kodi/Widevine repos
├── catalog/defaults.toml       # Technical SSOT constants rendered to /etc/linuxbox/constants.json
├── i18n/                       # Compile-time verified en-US, pt-BR, es-ES dictionaries + Kodi .po strings
├── boards/                     # Hardware SSOT specs (RK322x, RK3318, H616, S905X3, x86_64) & LED presets
├── editions/                   # OS editions (linuxbox, core, libreelec)
├── remotes/                    # IR definitions with dual-mode [actions.linuxtv] & [actions.pcbox]
├── profiles/                   # OpenRC & package bundles (base-desktop, hub-sala, linuxtv, nas-cloud, etc.)
├── schemas/                    # Auto-exported 8 JSON Schemas (board, config, defaults, edition, i18n, profile, remote, sources)
├── assets/                     # Thin POSIX shims + C11 helpers (`linuxbox-kodi-db`, `linuxbox-led-pwm`, `linuxbox-splash`, `linuxbox-cursor`, `linuxbox-perf-hud`, `linuxbox-control`) + Kodi/E16 assets
├── builder/                    # 3-layer image builder (`build-image.sh`, FFmpeg V4L2-Request, `check-image.sh`)
├── crates/
│   ├── linuxbox-i18n/          # Native localized dictionary compiler + i18n.json / Kodi .po exporter
│   ├── linuxbox-schema/        # Strongly typed TOML parser, validator, runtime renderer
│   ├── linuxbox-daemon/        # Static musl all-in-one device daemon (web-hub, led-daemon, ir-daemon, adb-daemon, linuxtv-*, hw-probe, self-test)
│   └── linuxbox-cli/           # Cross-platform host CLI (`linuxbox`) + TUI (`ratatui`) + OBS WS + vision calibration
├── docs/                       # Blueprint (`ABOUT.md`), Feature Comparison, Roadmap, English specs + i18n (`pt-BR`, `es`)
├── .agents/skills/             # AI coding agent workflows (deploy, board bring-up, LED optical calib, flash, QA, accounts)
└── tests/python/               # Offline unit tests for LinuxTV, Account Hub, LED PWM, IR daemon, Web Hub, and builder
```

---

## Quick Start (Install Prebuilt CLI or Build from Source)

0. **Install prebuilt host `linuxbox` binary (Linux / macOS / Windows, zero compile):**
   ```sh
   # Linux x86_64 or macOS Apple Silicon:
   sh scripts/install.sh
   ```
   ```powershell
   # Windows x86_64 (PowerShell):
   .\scripts\install.ps1 -AddToPath
   ```

1. **Generate & validate local machine config (`linuxbox.toml`, git-ignored):**
   ```sh
   cargo run --release -p linuxbox-cli -- init --edition linuxbox --board btv-e9-xt-mx5
   cargo run --release -p linuxbox-cli -- validate
   ```
   > [!WARNING]
   > **Use SSH keys and protect device access before deploying on a LAN:** pass `--ssh-pubkey ~/.ssh/id_ed25519.pub` during `linuxbox init` (without a key, `linuxbox.example.toml` ships placeholder bench credentials). On the device, user `box` uses least-privilege sudoers (`LINUXBOX_APPLIANCE` allowlist, never `NOPASSWD: ALL`); rotate passwords with `passwd box` / `passwd root` on first setup.

2. **Build a compressed LinuxBox image & flash straight to internal eMMC:**
   ```sh
   cargo run --release -p linuxbox-cli -- sources check
   cargo run --release -p linuxbox-cli -- build --target linuxbox --compress
   cargo run --release -p linuxbox-cli -- flash
   ```
   Supported builders: `--runner auto|native|wsl|docker` and `--target linuxbox|core|libreelec|armbian` (`--rootfs-cache` reuses the intermediate `core-rootfs` layer; `--uboot-fdt` patches U-Boot cold-boot EPHY LEDs). On Windows, `linuxbox flash` drives WSL2 + `usbipd-win` + `rkdeveloptool` (`db` -> `wl 0x0` -> `rd`, Rockchip Maskrom `2207:320b`). See [**Flashing & Pipeline**](docs/flashing-and-pipeline.md).

3. **Transactional OTA updates over SSH:**
   ```sh
   cargo run --release -p linuxbox-cli -- discover
   cargo run --release -p linuxbox-cli -- deploy --plan --host <BOX_IP>
   cargo run --release -p linuxbox-cli -- deploy --host <BOX_IP> --skip-packages --suite linuxtv
   ```
   `linuxbox deploy` works seamlessly even while **LinuxTV (Kodi)** is active: it saves a snapshot backup, switches safely if needed, renders `/etc/linuxbox/*`, syncs assets & OpenRC `deptree`, runs `Verify Gate`, and restores LinuxTV while preserving all Disney+, Netflix, and YouTube login databases.

---

## Common CLI Commands (`linuxbox`)

```sh
linuxbox                                     # Opens interactive TUI dashboard
linuxbox build-daemon --arch armv7           # Cross-compile static musl linuxbox-daemon (armv7/aarch64/x86_64, no Docker)
linuxbox schema export --out schemas         # Regenerate all 8 JSON Schemas from Rust structs
linuxbox validate                            # Validate board + edition + profiles + remote + sources
linuxbox board list                          # List supported SSOT boards and pin counts
linuxbox board match --host <IP>             # Rank matching boards via intra-box hw-probe
linuxbox board probe --host <IP> --out boards/new.toml
linuxbox dev status --host <IP>                    # Inspect on-device Developer Mode, ADB gate & SoC/arch probe
linuxbox dev enable --host <IP> --kodi-osd --adb   # Enable Developer Mode (+ Kodi OSD & opt-in ADB TCP :5555)
linuxbox dev disable --host <IP>                   # Close Developer Mode & ADB TCP gate cleanly
linuxbox dev export-remote --host <IP> --remote-id custom --out remotes/custom.toml
linuxbox ir map                              # Show dual-mode LinuxTV vs PCBox remote table
linuxbox ir capture --host <IP> --out remotes/custom.toml
linuxbox ir test --host <IP>                 # Audit live ir-daemon, keymaps, /dev/input/event*
linuxbox remote --host <IP> --ping           # Zero-WebView UDP :8086 / ADB :5555 input & latency probe
linuxbox screen --mode obs --out .linuxbox/obs.png   # Capture live OBS WebSocket v5 (:4455) scene (or --mode kodi|drm|auto)
linuxbox test --host <IP> --suite all        # Mode-aware E2E gate: LEDs + services + LinuxTV (33) or PCBox (31)
linuxbox leds status --host <IP>             # Live Power/Net semantic state & hardware backend
linuxbox leds inspect --host <IP>            # Pruned free GPIO candidates via pinmux + bus guard
linuxbox leds calibrate --host <IP> --camera http://<CAM>/shot.jpg --apply-board
linuxbox leds preset cinema --host <IP>      # standard | cinema | stealth | night_dim | diagnostic
linuxbox extract-dtb emmc_backup.img         # Pure-Rust DTB extractor (0xd00dfeed) without dtc
linuxbox uart --port COM3                    # Cross-platform serial console (COMx / /dev/ttyUSBx)
```

On the device itself:
- Switch modes at any time: `sudo mode-switch pcbox` / `sudo mode-switch linuxtv` (or `sudo mode-switch --default linuxtv`). In LinuxBox on BTV E9, measured idle RAM stays `207–239 MiB` in LinuxTV (`kodi-gbm` `141–175 MiB` PSS) and `~218 MiB` in PCBox.
- Map any IR button deterministically 1-to-1 inside **Kodi Quick Menu -> Mapear Controle IR** (blocking D-Pad/OK/Back/Backspace navigation keys, hot-reloaded from `/etc/linuxbox/ir-overrides.json`), via `linuxbox ir capture` / `POST /api/dev`, or via **E16 Desktop Menus** / `linuxbox-control` (QR pairing, Wi-Fi, LEDs, Cast, ADB toggle, mouse sensitivity, and TV-scaled C11 SSOT Performance HUD).
- Capture raw IR remote scancodes locally: `sudo /usr/local/bin/ir-mouse-daemon --capture` (`linuxbox-daemon ir-daemon`).
- Run local intra-box Multi-ARM probe: `/usr/local/bin/hw-probe --json` (`linuxbox-daemon hw-probe`).
- Silence cold-boot bright green `NET` LED in U-Boot FIT `fdt-1`: `linuxbox patch-dtb --uboot-fdt` (see [**Hardware Guide**](docs/hardware-btv-e9.md)).
