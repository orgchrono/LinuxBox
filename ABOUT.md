# About LinuxBox

**LinuxBox** is a reproducible, Single Source of Truth (SSOT) embedded Linux firmware and dual-mode entertainment OS built for Rockchip RK322x and multi-architecture ARM/x86 TV boxes (reference board: `BTV E9` / RK3229 ARMv7, `1 GiB` RAM).

---

## Core Design Principles

1. **Single Source of Truth (SSOT) & Zero Hardcode**
   - Every hardware limit, GPIO assignment, LED semantic state, IR scancode, network port, locale string, build source, and runtime default lives declaratively in TOML under [`catalog/defaults.toml`](catalog/defaults.toml), [`boards/`](boards/), [`editions/`](editions/), [`remotes/`](remotes/), [`profiles/`](profiles/), [`sources.toml`](sources.toml), and [`i18n/`](i18n/).
   - Struct definitions in [`crates/linuxbox-schema`](crates/linuxbox-schema/) and [`crates/linuxbox-i18n`](crates/linuxbox-i18n/) export 8 canonical JSON Schemas to [`schemas/`](schemas/) (`board`, `config`, `defaults`, `edition`, `i18n`, `profile`, `remote`, `sources`).
   - All target daemons, C helpers, and scripts consume compiled Rust constants or rendered JSON/env artifacts under `/etc/linuxbox/` (`constants.json`, `i18n.json`, `ir-actions.json`, `sources.json`, `runtime.env`).

2. **Hybrid Rust + C11 Architecture**
   - **Pure Domain Core (`#![forbid(unsafe_code)]`)**: [`linuxbox-schema`](crates/linuxbox-schema/) and [`linuxbox-i18n`](crates/linuxbox-i18n/) follow Functional Core / Imperative Shell (FCIS) with zero I/O side effects.
   - **Host Orchestrator (`linuxbox-cli`)**: Cross-platform Rust CLI (`linuxbox`) supporting identical host workflows on Windows PowerShell and Linux Bash (`init`, `validate`, `schema export`, `build-daemon`, `flash`, `deploy`, `dev`, `leds`, `screen`, `test`).
   - **Single Static-Musl Target Daemon (`linuxbox-daemon`)**: Cross-compiled natively from host via `rustup` + `rust-lld` (no Docker or WSL required) for `armv7`, `aarch64`, `x86_64`, and `riscv64`. Unifies runtime subcommands (`led-daemon`, `ir-daemon`, `adb-daemon`, `perf-hud`, `display-ctl`, `hw-probe`, `session-ctl`, `splash`, `ytfree`).
   - **Thin C11 Helpers (`assets/c/`)**: Direct-ABI system micro-helpers for early framebuffer splash (`linuxbox-splash`), framebuffer capture (`linuxbox-fbgrab`), LED PWM test/helper (`linuxbox-led-pwm`), desktop wallpaper (`linuxbox-wallpaper`), and Widevine L3 verification (`linuxbox-wvcheck`).

3. **3 Editions & 3-Layer Rootfs**
   - **`linuxbox` (default)**: Dual-mode OS booting directly into **LinuxTV** (`kodi-gbm` with hardware VPU, Widevine L3, and fixed `48 kHz` 2.0 ALSA HDMI audio), with fast on-demand switching to **PCBox** (`E16` desktop + GTK3 `linuxbox-control` + headless `:8080` JSON API) via Kodi menu, E16 menus, IR (`KEY_F6`), or `mode-switch`.
   - **`core`** and **`libreelec`**: Headless base (`core`) and upstream LibreELEC (`libreelec`) builds composed cleanly alongside the 3-layer cached rootfs pipeline (`minirootfs` -> `core-rootfs` -> `tv-rootfs` + `pc-rootfs`).

---

## Hardware & Runtime Guarantees

- **Real-Time LED Control (`125 Hz` Zero-Flash PWM)**:
  - `led-daemon` unbinds kernel `gpio-leds` and enforces strict protection for `[[protected_gpios]]`, `RK322X_CRITICAL_BUS_PINS`, banned `gpiochip2:0..6` pads, and active pinmux owners, alongside the RK3229 Hi-Z release rule (`low -> high -> hiz`).
  - To avoid CFS preemption flashes and kernel `CONFIG_RT_GROUP_SCHED` sub-cgroup `EPERM` blocks on OpenRC, the PWM worker escapes to the root cgroup (`/sys/fs/cgroup/cgroup.procs`), locks memory (`mlockall`), pins to the last CPU core, schedules with `SCHED_FIFO` priority `20` at `125 Hz`, compensates IRQ edge overshoot, and applies a perceptual gamma 2.0 dimmer.
- **Deterministic Asset Sync (`1-<fnv1a64>` Fingerprints)**:
  - Embedded Kodi skin (`skin.linuxbox`), account router (`service.linuxbox.accounts`), and YouTube Livre (`plugin.video.linuxbox.ytfree`) assets keep clean baseline revision `"1"` paired with deterministic FNV-1a content fingerprints (`1-<hex>`), ensuring `linuxtv-init` syncs edits immediately on OTA without manual version bumps or wiping streaming credentials (`slyguy`, `netflix`, `youtube`).
- **Clockless RK322x OpenRC Resilience**:
  - OpenRC dependency caches (`/var/cache/rc/deptree`) preserve deterministic monotonic mtime ordering for RTC-less boards, while `simple_ondemand` GPU governor polling (`50 ms` up to `500 MHz`) and zRAM balance UI responsiveness on `1 GiB` RAM.

---

## Security & Operations Model

- **Key-Based Administration**: Remote operations rely on Ed25519 SSH keys rather than hardcoded runtime passwords.
- **Least-Privilege Sudoers (`LINUXBOX_APPLIANCE`)**: Non-root session user `box` holds a restricted sudoers allowlist covering only approved appliance subcommands (`hw-probe`, `ir-daemon`, `perf-hud`, `display-ctl`, etc.) without `NOPASSWD: ALL`.
- **Opt-In ADB TCP (`:5555`)**: Disabled by default and strictly gated on `/etc/linuxbox/dev-mode.json` (`enabled && adb_enabled`), toggleable via `linuxbox dev enable --host <IP> --adb`, Kodi Quick Menu (`Developer Mode`), native GTK3 `linuxbox-control --tab dev`, or headless API (`POST /api/dev`).
- **More Details**: See [`docs/ABOUT.md`](docs/ABOUT.md) for deep technical internals, [`RELEASE.md`](RELEASE.md) for build/flash/OTA/CI procedures, and [`WHATSNEXT.md`](WHATSNEXT.md) for the post-release roadmap.
