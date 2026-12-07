# About LinuxBox — Architectural Blueprint, Hardware Communication & Memory Design

> Language: **English** · [README](../../README.md) · [LED Architecture & Camera Capture](LEDS.md) · [Português (Brasil)](i18n/pt-BR/README.md) · [Español](i18n/es/README.md)

---

## 1. Why a Hybrid Architecture? (Armbian BSP + 3-Layer Alpine Rootfs + Kodi VPU + Rust SSOT)

Low-cost ARMv7 TV Boxes (such as **RK3229 / BTV E9 `XT-MX5_V01`** with `1024 MiB` DDR3 and `8 GiB` internal eMMC) lack standard ACPI/UEFI tables and ship locked-down Android blobs. No single upstream distribution solves bootloader bring-up, ultra-low RAM consumption, mainline hardware video decode, and declarative multi-board maintenance together cleanly:

```text
┌────────────────────────────────────────────────────────────────────────────┐
│ 1. BOOTLOADER & KERNEL BSP (Armbian rk322x-box + U-Boot 2026.04 + 6.18.x)  │
│    • Raw eMMC sectors (idbloader @ 64, u-boot FIT @ 16384, trust @ 24576)  │
│    • Mainline DRM/KMS, Lima Mali-400, rkvdec/hantro/rga, ALSA I2S, NEC IR  │
├────────────────────────────────────────────────────────────────────────────┤
│ 2. INIT & 3-LAYER ALPINE USERLAND (BusyBox + musl + OpenRC, clockless)     │
│    • Layer 1 `minirootfs` -> Layer 2 `core-rootfs` (~75 MB RAM)             │
│    • Layer 3 `tv-rootfs` (LinuxTV ~285 MB) / `pc-rootfs` (PCBox ~210 MB)   │
├────────────────────────────────────────────────────────────────────────────┤
│ 3. MEDIA & API STACK (LibreELEC V4L2-Request + Kodi 21 GBM + JSON API :8080) │
│    • Isolated FFmpeg 6.0.1 V4L2-Request + liblinuxbox-wvcompat.so shim     │
│    • `skin.linuxbox` + `service.linuxbox.accounts` + `ytfree` (NotifyAll)  │
├────────────────────────────────────────────────────────────────────────────┤
│ 4. NATIVE RUST + C11 + SSOT CONTROL PLANE (`linuxbox-daemon` + Host CLI)   │
│    • Static musl `linuxbox-daemon` (web/led/ir/adb/linuxtv/hw-probe/test)  │
│    • Boards + Editions + Remotes + Profiles + Defaults + i18n -> 8 Schemas │
│    • Transactional SSH OTA (`deploy`), `screen` (OBS WS), `ir`, `leds`     │
└────────────────────────────────────────────────────────────────────────────┘
```

1. **Why Armbian for Bootloader & Kernel**: `armbian` maintains active `rk322x-box` U-Boot FIT and mainline `current-rockchip` (`6.18.x`) kernels with Lima (Mali-400), stateless V4L2-Request drivers (`rkvdec`, `hantro`), `rockchip-rga`, eMMC overlays, and DTBs. Trying to build a custom U-Boot + kernel tree per fork would stall contributors.
2. **Why Alpine Linux `armv7` (`minirootfs`) + BusyBox + OpenRC**: Debian/Ubuntu userlands spin up heavier `systemd` dependency trees and glibc baselines. Alpine's `musl` libc, BusyBox utilities, and dependency-driven **OpenRC** boot cleanly in ~75 MiB RAM (`core` edition), leaving precious RAM for `cma=128M` VPU buffers and streaming add-ons.
   - **Clockless RK322x OpenRC rule**: because low-cost TV boxes lack battery-backed RTC hardware until `swclock` and NTP (`chronyd`) sync, `apply_ota.sh` and `build-image.sh` normalize OpenRC input files (`/etc/rc.conf`, `/etc/init.d`, `/etc/conf.d`, `/etc/runlevels`, `/etc/fstab`, and `depconfig` entries) to `1970-01-01 00:00:01 UTC` below `/var/cache/rc/{deptree,depconfig}` (`1970-01-01 00:00:02 UTC`) after `rc-update -u` so OpenRC never emits cold-boot `clock skew detected` warnings or drops dependency caches.
3. **Why LibreELEC V4L2-Request Patches Isolated in Kodi**: Kodi 21 Omega running directly on DRM/GBM skips X11 composition entirely and passes decoded `DRMPRIME` frames directly to the display plane. LinuxBox applies `LibreELEC-12.2` stateless VPU patches into `/usr/local/lib/linuxbox-ffmpeg-v4l2request` loaded strictly by [`start-linuxtv`](../assets/usr-local-bin/start-linuxtv), while desktop apps run unaffected.
4. **Why Static-Musl Rust (`linuxbox-daemon` + `linuxbox-schema` + `linuxbox-cli`) + C11 Shims**: all target daemons (`web-hub`, `led-daemon`, `ir-daemon`, `adb-daemon`, `hw-probe`, `linuxtv-init`/`sync`/`setup`, `account-hub`, `display-ctl`, `perf-hud`, `self-test`) run natively inside one multi-arch static-musl binary (`linuxbox-daemon`) paired with focused C11 helpers (`linuxbox-kodi-db`, `linuxbox-led-pwm`, `linuxbox-splash`), keeping background overhead negligible while the host CLI compiles without external OpenSSL/system dependencies.

---

## 2. Unified Dual-Mode Rootfs vs. Dual-Boot OS Partitions

Splitting an 8 GiB eMMC into two separate root partitions (one Linux TV OS + one Desktop OS) wastes ~2.5–3.5 GiB duplicating `/lib/modules`, `/lib/firmware`, Python, BusyBox, Wi-Fi config, SSH keys, LED rules, and fonts.

Instead, **LinuxBox** keeps a **single ext4 root filesystem** built from additive layers (`minirootfs` -> `core-rootfs` -> `tv-rootfs` + `pc-rootfs`) with one shared `/etc/linuxbox/` SSOT directory:
- **Boot menu (`/extlinux/extlinux.conf`)**: defaults to **`LABEL LinuxTV_Kodi` (`DEFAULT LinuxTV_Kodi`, `linuxbox.mode=linuxtv`)**, with **`LABEL PCBox_Desktop` (`linuxbox.mode=pcbox`)** selectable at boot if desired.
- **Hot session switching (~3 seconds)**: [`mode-switch`](../assets/usr-local-bin/mode-switch) updates `/etc/linuxbox/default-mode` (`linuxtv` <-> `pcbox`) and restarts only the foreground VT1 session via `autologin` + `kill -HUP 1` + Kodi/X11 handoff. **All user streaming logins, Wi-Fi profiles, native control state, and hardware LEDs stay unified.**
- **Headless / LibreELEC targets**: pick `--target core` (`~75 MB` RAM headless OpenRC) or `--target libreelec` when a headless server or standalone LibreELEC build is needed.

---

## 3. How LinuxBox Communicates with ARM Hardware

| Subsystem | Kernel / Bus Interface | User-Space Controller & Safety Rules |
| :--- | :--- | :--- |
| **Front-Panel LEDs** | `/dev/gpiochip0..3` character ioctls + `/sys/kernel/debug/pinctrl/.../pinmux-pins` + `/sys/class/leds/working` | [`led-ctl`](../assets/usr-local-bin/led-ctl) -> `linuxbox-daemon led-daemon` unbinds kernel `gpio-leds`, enforces `protected_gpios` + `RK322X_CRITICAL_BUS_PINS` + `gpiochip2:0..6` ban, drives strict `high \| low \| hiz` (with `low -> high -> hiz` release rule against RK3229 DDR latches), and runs `125 Hz` RT Rust PWM (`SCHED_FIFO` priority `20` after escaping `/sys/fs/cgroup/cgroup.procs`, `mlockall`, last-core affinity, overshoot compensation) + perceptual gamma 2.0 dimmer. |
| **Opt-In ADB TCP (`:5555`)** | `/etc/linuxbox/dev-mode.json` (`enabled && adb_enabled`) | `linuxbox-daemon adb-daemon` exposes ADB over TCP (`:5555`) strictly when Developer Mode + ADB are enabled via `linuxbox dev enable --host <IP> --adb`, Kodi Quick Menu, `linuxbox-control --tab dev`, or `POST /api/dev`. |
| **Least-Privilege Sudoers** | `/etc/sudoers.d/linuxbox-appliance` | `Cmnd_Alias LINUXBOX_APPLIANCE` permits `box` to invoke only approved hardware/display/IR/probe `linuxbox-daemon` subcommands (`hw-probe *`, `ir-daemon *`, `perf-hud *`, `display-ctl *`) without `NOPASSWD: ALL`. |
| **IR Remote** | `/dev/lirc*` (`LIRC_MODE_SCANCODE`) + `/dev/input/event*` + `elogind` `HandlePowerKey=ignore` | [`ir-mouse-daemon`](../assets/usr-local-bin/ir-mouse-daemon) -> `linuxbox-daemon ir-daemon` reads raw LIRC scancodes & keymaps, hot-reloads `/etc/linuxbox/ir-overrides.json` (1-to-1 dynamic Kodi/native mapper protecting nav keys), dispatches via `NotifyAll` (keeping video invokers warm), and guards soft-standby vs 3-tap shutdown (`3000 ms`). |
| **Display & GPU** | `/dev/dri/card0` (DRM/KMS + EDID parser) + `/sys/class/devfreq/20000000.gpu` (Lima) | [`linuxtv-init`](../assets/usr-local-bin/linuxtv-init) inspects connected monitor DTD pixel clocks (`pclk <= 75000 kHz` forces `720p60` for legacy capture cards; `> 75000 kHz` chooses `1080p60`), while `start-linuxtv` configures Mali-400 `simple_ondemand` with `50 ms` polling. |
| **Hardware VPU** | `/dev/video0` (`rga`), `/dev/video1` (`rkvdec`), `/dev/video2` (enc), `/dev/video3` (`hantro`), `/dev/dma_heap/*` | [`assets/etc/udev/99-rk322x-vpu.rules`](../assets/etc/udev/99-rk322x-vpu.rules) grants `video`/`render` group permissions; Kodi 21 renders `DRMPRIME` zero-copy frames and falls back automatically to Cortex-A7 CPU decoding for unsupported streams or Widevine L3 software decrypt. |
| **Audio HDMI** | ALSA `/dev/snd/*` (`CARD=HDMI`, I2S0 `100c0000.i2s0`) | LinuxTV stops `pulseaudio` and locks `48000 Hz`, `2.0` (`channels=1`), `config=1` (Fixed), `passthrough=false`, `streamsilence=1` so TVs and OBS HDMI capture cards receive continuous clock-locked PCM. |
| **SARADC / Recovery Button** | `rockchip-saradc` / `adc-keys` / `gpiochip3:25` | Configured via `[buttons]` in `boards/<board>.toml`; guards against destructive maskrom triggers unless explicitly allowed. |
| **eMMC Flasher** | USB OTG Maskrom (`VID 2207 / PID 320b`) | [`builder_cmd.rs`](../crates/linuxbox-cli/src/builder_cmd.rs) uploads `rk322x_miniloader_at_v2.56.bin` via `rkdeveloptool db` before `wl 0x0 <img_raw>` and `rd`. |

---

## 4. RAM & Storage Optimization on 1 GiB RK3229 Boxes

- **Zero background bloat**: desktop/server metapackage noise (`modemmanager`, `gpsd`, `geoclue`, `upowerd`, `colord`, `cupsd`, `haveged`) is stripped both in [`builder/build-image.sh`](../builder/build-image.sh) and by `linuxbox deploy`, freeing resident RSS and keeping OpenRC boot fast.
- **`zram` (`lz4`, `512 MiB` on `btv-e9-xt-mx5`, `swappiness=80`, `vfs_cache_pressure=65`, `page-cluster=0`, MGLRU) without eMMC wear**: [`box-performance`](../assets/init.d/box-performance) disables disk swap (`disable_emmc_swap = true`) and keeps compressed swap exclusively in RAM (`core-rootfs` tuning via `/etc/linuxbox/runtime.env`).
- **On-demand foreground isolation**: starting in **LinuxTV** means `Xorg`, `e16`, `tint2`, and web browsers stay **0 MB** in RAM while watching TV (`207–239 MiB` used in idle LinuxTV, `kodi-gbm` `141–175 MiB` PSS, `~218 MiB` used in PCBox out of `970 MiB` Linux RAM).
- **Bounded Kodi read-ahead & contiguous CMA**: `cma=128M` kernel reservation pairs with a bounded `24 MiB` (`25165824` bytes) Kodi stream buffer (`readfactor=4.0`, `imageres=360`, `fanartres=540`) so 1080p Widevine playback never triggers OOM thrashing.
