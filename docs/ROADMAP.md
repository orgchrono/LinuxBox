# LinuxBox Roadmap & What's Next

> Language: **English** · [README](../../README.md) · [Architecture Blueprint](ABOUT.md) · [Contributing](../CONTRIBUTING.md)

This document tracks verified milestones in the LinuxBox migration and the active technical priorities ahead.

---

## Completed Foundation (`v2.x` LinuxBox SSOT Transition)

- **Canonical LinuxBox Identity & Unprefixed Userland**: unified CLI (`linuxbox`), `crates/linuxbox-schema`, `crates/linuxbox-cli`, `/etc/linuxbox/*`, OpenRC services (`box-performance`, `ir-remote`, `boot-ready`), and target binaries (`led-ctl`, `ir-mouse-daemon`, `linuxtv-init`, `start-linuxtv`, `linuxtv-setup`, `mode-switch`, `web-hub`, `account-hub`, `autologin`).
- **3 Declarative Editions + 3-Layer Rootfs Builder**: [`editions/*.toml`](../editions/) (`linuxbox`, `core`, `libreelec`) backed by cached `minirootfs` -> `core-rootfs` -> `tv-rootfs` + `pc-rootfs` assembly in [`builder/build-image.sh`](../builder/build-image.sh).
- **LinuxTV-First Dual Mode + PCBox Switching**: [`editions/linuxbox.toml`](../editions/linuxbox.toml) defaults boot and foreground runtime to **LinuxTV** (`DEFAULT LinuxTV_Kodi`) with seamless **PCBox** launch from Kodi Home, Kodi Power Menu (`DialogButtonMenu.xml`), headless JSON API `:8080`, or IR buttons (`KEY_F6`).
- **Dual-Mode IR Schema (`remotes/*.toml`)**: exported `schemas/remote.schema.json` + `ir-actions.json` binding mode-aware actions for both `linuxtv` and `pcbox`.
- **Host Bring-Up & QA Tooling**: live SSH subcommands `linuxbox screen`, `linuxbox ir {capture,map,test}`, and `linuxbox board {list,probe}`, alongside WSL2 `rkdeveloptool db` flash support and `.agents/skills/*`.

---

## Completed Milestones (`v0.2.0` Release)

- **Zero-Hardcode SSOT & Native i18n (`crates/linuxbox-i18n` + `catalog/defaults.toml`)**: centralized runtime ports, `/etc/linuxbox/` paths, IR/LED bounds, and 3-locale dictionaries (`en-US`, `pt-BR`, `es-ES`) verified by compile-time keys/placeholders, 8 exported JSON Schemas (`schemas/*.schema.json`), and anti-hardcode CI guards (`ssot_guard_tests`, `test_ssot_integrity.py`).
- **Multi-ARM Intra-Box Probing & Starter ARM64 Profiles**: implemented `/usr/local/bin/hw-probe` (`RK322x`/`RK33xx`/`RK35xx`, Allwinner `H3`/`H6`/`H616`/`H313`, Amlogic `S905*`, Broadcom), `linuxbox board match --host <IP>`, generalized `validate_gpio_pin` bounds, and starter manifests [`rk3318-box.toml`](../boards/rk3318-box.toml), [`h616-tvbox.toml`](../boards/h616-tvbox.toml), and [`amlogic-s905x3.toml`](../boards/amlogic-s905x3.toml).
- **Developer Mode & Live Headless Diagnostics (`/api/dev`)**: added `linuxbox dev {status,enable,disable,export-remote}`, Kodi Quick Menu Developer Mode entry (`$LOCALIZE[32098]`), native GTK3 `linuxbox-control --tab dev`, and headless JSON diagnostics (`/api/dev`, live IR capture, sanitized `/api/dev/logs`, and `board.toml`/`remote.toml` downloads).
- **Kodi-Embedded Dynamic 1-to-1 IR Mapper & `/dev/lirc0` Reliability**: direct `LIRC_MODE_SCANCODE` bypass, `elogind` `HandlePowerKey=ignore` drop-in, real BTV E9 NEC keymap fixes (`0x40404d` Power, `0x404047` Mouse, `0x404015` TV, `0x404054` Config, `0x40400c` BackSpace), window-aware `kodi:context_menu`, and hot-reloaded `/etc/linuxbox/ir-overrides.json` inside `DialogButtonMenu.xml` (`$LOCALIZE[32097]`).

---

## Completed Milestones (`v0.3.0` — Native Daemon, Clean Architecture & Streaming Polish)

- **Native Static-Musl `linuxbox-daemon` + C11 Hardware Shims**: consolidated target services (`web-hub`, `led-daemon`, `ir-daemon`, `adb-daemon`, `linuxtv-{init,sync,setup}`, `account-hub`, `hw-probe`, `self-test`, `playback-plan`, `display-ctl`, `perf-hud`, `desktop-ctl`, `extlinux`) into one static multi-arch Rust binary cross-compiled via `linuxbox build-daemon --arch <armv7|aarch64|x86_64>`, eliminating heavy host-side Docker/WSL requirements for daemon updates and driving `leds`, `ir`, `web`, and `kodi-db` cleanly.
- **Strict FCIS, Zero-Clone & God-Module Decomposition**: zeroed `arch_guards.rs` ratchet (`<= 350` non-test LOC across all workspace files, `0.00%` `jscpd` duplication, `clippy::pedantic -D warnings` clean across host/`armv7`/`aarch64`, `#![forbid(unsafe_code)]` on all `*_core.rs` pure cores, `-Werror` clean C11 helpers, and zero HTML/JS/CSS assets).
- **200 Hz Real-Time PWM LEDs + Smooth Effects**: native `led-daemon` drives pre-opened GPIO line FDs at 200 Hz with gamma 2.0 dimming, dynamic LinuxTV activity colors, and complementary `dual_wave`/`breathe` crossfades without dimming LEDs off mid-transition.
- **OBS Studio WebSocket v5 + Opt-In ADB TCP (`:5555`)**: `crates/linuxbox-cli/src/obs_ws.rs` captures live HDMI scenes directly over OBS WebSocket v5 (`127.0.0.1:4455`), while `adb_daemon` provides opt-in `shell`, `exec-out`, `SYNC v1` (`push`/`pull`/`stat`/`list`), and `tcp:` forwarding when Developer Mode is enabled.
- **Playback Continuity, Add-on Speedups & Multi-Board Profiles**: added `playback_prompt.py` + `playback_tracks.py` (Skip Intro/Credits/Next Episode `[OK]` pills, DASH EOF overrun guard, cross-episode audio persistence), instant `NotifyAll` menu dispatch (zero invoker eviction), lazy `pycaption` & bounded `5s` Disney+ telemetry resume timeout, parallel cached `YouTube Livre` (`plugin.video.linuxbox.ytfree` with 256×256 icon), [`boards/generic-x86-64.toml`](../boards/generic-x86-64.toml), [`remotes/generic-android-tvbox.toml`](../remotes/generic-android-tvbox.toml), mode-aware `test --suite all`, and [`FEATURE-COMPARISON.md`](FEATURE-COMPARISON.md).

---

## Upcoming Milestones (`v0.4.0+`)

### 1. Multi-Arch Image Builder & Live ARM64 / x86_64 Hardware Bring-Up
- Parameterize `sources.toml` and `builder/build-image.sh` (`rootfs.arch`, `qemu-aarch64-static`, SoC bootloader LBA offsets) to emit native `.img` artifacts for `rk3318-box`, `h616-tvbox`, `amlogic-s905x3`, and `generic-x86-64`, and optically calibrate `a95x-r1`, `mxq-4k`, and `rk3229-xms6`.

### 2. Automated Golden Visual Regression Matrix
- Wire `linuxbox screen --mode obs` (WebSocket v5) into an automated golden screenshot regression runner verifying `en_gb`, `pt_br`, and `es_es` layouts, offline QR geometry (`LinuxBoxQR.*`), and zero overscan/clipping across `1080p60` TVs and `720p60` Blackmagic `BMD HDMI`.

### 3. Pre-Built Multi-Edition Release Artifacts & OTA Manifests
- Ship compressed `.img.xz` artifacts and SHA-256 verification metadata (`releases-manifest.json`) across all 3 editions (`linuxbox`, `core`, `libreelec`) via [`.github/workflows/build-image.yml`](../.github/workflows/build-image.yml) and [`.github/workflows/release.yml`](../.github/workflows/release.yml).
- Add `linuxbox flash --edition <linuxbox|core|libreelec>` remote artifact lookup using `releases-manifest.json` so end users can flash straight to eMMC without running Docker/WSL rootfs builds locally.

### 4. Community Remote & Wi-Fi Bring-Up
- Expand `remotes/` with pre-captured profiles for more retail TV Box handsets testable via `linuxbox ir capture` + `linuxbox ir test`, and validate optional onboard SDIO Wi-Fi (`ssv6051p`, `brcmfmac`, `rtl8*`) per board.

### 5. Lightweight DRM/Wayland Option for PCBox
- Evaluate minimal compositor (`cage` / `labwc` atop Mesa Lima DRM) as an optional alternative to `Xorg + E16` inside `pc-rootfs`, reducing mode-switch handoff latency and avoiding legacy X11 framebuffer overhead when Mesa Gallium supports the target SoC cleanly.
