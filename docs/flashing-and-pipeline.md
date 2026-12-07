# Direct eMMC Flashing, 3-Layer Build & OTA Pipeline

> Language: **English** · [Português (Brasil)](i18n/pt-BR/README.md) · [Español](i18n/es/README.md) · [Blueprint](ABOUT.md)

**LinuxBox** targets **direct eMMC installation** (zero external microSD required after initial Maskrom flash), paired with cached 3-layer image assembly and fast transactional **OTA SSH deployments**.

---

## 1. Building Images With the 3-Layer Rootfs Pipeline (`linuxbox build`)

The image builder ([`builder/build-image.sh`](../builder/build-image.sh)) runs natively on Linux, inside **WSL2**, or via **Docker**:

```sh
cargo run --release -p linuxbox-cli -- sources check
cargo run --release -p linuxbox-cli -- build --target linuxbox --compress
```

### 3-Layer Rootfs Assembly & Targets (`editions/*.toml`)
[`builder/build-image.sh`](../builder/build-image.sh) constructs composable Alpine `armv7` (`[rootfs]` in `sources.toml`) layers inside `--rootfs-cache` (`core-rootfs-<branch>.tar.gz`), stripping bloat daemons (`modemmanager`, `gpsd`, `geoclue`, `upowerd`, `colord`, `cupsd`, `haveged`):

1. **Layer 1 (`minirootfs`)**: verified upstream `alpine-minirootfs` tarball (`edge` `main`/`community`/`testing`).
2. **Layer 2 (`core-rootfs`)**: OpenRC (`box-performance`, `ir-remote`, `boot-ready`), SSH, `networkmanager`, `chronyd`, `/usr/local/bin/led-ctl`, `zram`, `autologin`, and hardware rules (`target = core`, ~75 MB est. RAM).
3. **Layer 3 (`tv-rootfs` + `pc-rootfs` in `linuxbox`)**:
   - `--target linuxbox` *(default)*: installs both **`tv-rootfs`** (`kodi-gbm`, V4L2-Request FFmpeg, `linuxtv-setup`/`linuxtv-init`) and **`pc-rootfs`** (`xorg-server`, `e16`, `tint2`, browser, `web-hub`), defaulting boot (`/extlinux/extlinux.conf`: `DEFAULT LinuxTV_Kodi`) and runtime (`/etc/linuxbox/default-mode = linuxtv`) to **LinuxTV**, with `LABEL PCBox_Desktop` (`linuxbox.mode=pcbox`) and ~3s runtime switching via `mode-switch`.
   - `--target core`: minimal headless core (~75 MB est. RAM).
   - `--target libreelec` / `--target armbian`: upstream base images patched with LinuxBox DTB, IR keymap, and `led-ctl`.

Pass `--uboot-fdt` to patch U-Boot FIT `fdt-1` directly in the built `.img` so the cold-boot `NET` LED stays silent from second 0. [`builder/check-image.sh`](../builder/check-image.sh) verifies `default-mode`, `ir-actions.json`, `autologin`, `box-performance`, `/extlinux/extlinux.conf`, and zero legacy `btv-*` files before emitting `linuxbox-<target>-<board>.img` (`.xz` + `.sha256`) into `.linuxbox/out/`.

---

## 2. First-Install & Recovery Levels (`Loader` vs `Maskrom`, `linuxbox flash`)

To overwrite stale Android on eMMC cleanly without depending on a working OS, Rockchip boards provide two independent low-level USB recovery levels (`VID 2207 / PID 320b`), declared per board under `[flash]` in `boards/<board>.toml`:

1. **Level 0 (Normal OS)**: Stock Android (with USB Debugging) or running LinuxBox OS. Transition to Level 1 via `linuxbox flash --enter-loader` (`adb reboot bootloader`) or `sudo /usr/local/bin/enter-loader` over SSH.
2. **Level 1 (`Loader` / Rockusb bootloader)**: eMMC bootloader gadget active; host writes `.img` directly at `write_lba` (`0x0`) without needing `rkdeveloptool db`.
3. **Level 2 (`Maskrom` / BootROM)**: triggered when eMMC boot sectors are blank/wiped (`enter-loader --maskrom-wipe` after capturing a 4 MiB backup) or via hardware Maskrom pad short while **unplugging both DC power and HDMI** (HDMI backpower keeps SoC rails alive and blocks BootROM entry). Host runs `rkdeveloptool db <miniloader>` before backing up (`rl 0x0`) and flashing (`wl 0x0`).

Check host detection and board `[flash]` hints at any time with:
```sh
cargo run --release -p linuxbox-cli -- flash --probe
cargo run --release -p linuxbox-cli -- flash --enter-loader
```

### Linux Host
1. Connect a USB-A to USB-A cable to the TV Box OTG port in Level 1 (`Loader`) or Level 2 (`Maskrom`) mode.
2. Flash straight to eMMC (auto-detects Loader vs Maskrom and saves a pre-flash 4 MiB backup under `.linuxbox/backups/` unless `--no-backup` is passed):
   ```sh
   cargo run --release -p linuxbox-cli -- flash --mode auto
   # Level 2 Maskrom sequence:
   # sudo rkdeveloptool db .linuxbox/cache/rk322x_miniloader_at_v2.56.bin
   # sudo rkdeveloptool rl 0x0 8192 .linuxbox/backups/<board>-emmc-pre-flash.img
   # sudo rkdeveloptool wl 0x0 .linuxbox/out/linuxbox-linuxbox-<board>.img
   # sudo rkdeveloptool rd
   ```
3. Unplug the USB-A OTG cable before connecting to your TV or HDMI capture card.

### Windows Host (via WSL2 + `usbipd-win`)
1. Attach Rockchip USB (`2207:320b`) from an elevated PowerShell prompt:
   ```powershell
   usbipd list
   usbipd bind --busid <BUSID>
   usbipd attach --wsl --busid <BUSID>
   ```
2. Run `linuxbox flash` (`flash.rs` filters Docker distros out of `wsl -l -q`, queries `rkdeveloptool ld`, selects Loader vs Maskrom plan from SSOT `[flash]`, and executes inside WSL2):
   ```powershell
   cargo run --release -p linuxbox-cli -- flash --probe
   cargo run --release -p linuxbox-cli -- flash
   ```
   *(Alternatively, use Windows `RKDevTool` / `upgrade_tool` pointing at `.linuxbox\out\linuxbox-linuxbox-<board>.img`.)*

---

## 3. Bootloader eMMC Layout & Cold-Boot Backup (`btv-e9-xt-mx5`)

From [`boards/btv-e9-xt-mx5.toml`](../boards/btv-e9-xt-mx5.toml) (`[storage]`):
- `sector_bytes = 512`
- `idbloader`: LBA `64`
- `u-boot FIT`: LBA `16384` (byte offset `0x40000` FIT header; `fdt-1` at `0x184200` on Armbian `2026.04`)
- `trust`: LBA `24576`
- `boot / root partition`: LBA `32768` (`mmcblk2p1` starts `>= 8192` / `4 MiB`)

Always capture a verified 4 MiB backup before patching eMMC U-Boot FIT:
```sh
sudo mkdir -p /var/backups/linuxbox
sudo dd if=/dev/mmcblk2 of=/var/backups/linuxbox/emmc_bootloader_4mb_orig.img bs=1M count=4 status=none
sha256sum /var/backups/linuxbox/emmc_bootloader_4mb_orig.img
```

---

## 4. Transactional 7-Phase OTA Pipeline (`linuxbox deploy`)

Once reachable on Ethernet/Wi-Fi, configuration, skin, daemon, and package updates ship cleanly over SSH via `linuxbox deploy` directly inside **LinuxTV** (without tearing down Kodi to switch to PCBox, except when `--suite desktop` or `--force-x-restart` is requested; both SSH `:22` and opt-in ADB `:5555` remain available in LinuxTV):

```text
1. Preflight SSOT & SSH  ─► Validates linuxbox.toml + board + edition + remote + profiles + sources
2. Stage & Manifest      ─► Renders /etc/linuxbox/*, overlay DTS, build-plan.json + SHA-256 manifest
3. Plan & Diff vs Box    ─► Compares staged SHA-256 map against remote manifest (--plan stops here)
4. Lock & Snapshot       ─► Saves rollback archive + preserves 4 MiB bootloader backup on box
5. Apply OTA Bundle      ─► Uploads changed assets, cleans bloat/legacy units, updates clockless OpenRC deptree
6. Verify Gate           ─► Runs `linuxbox test --suite linuxtv`; triggers automatic rollback on failure
7. Commit State          ─► Records final manifest SHA-256 and restores LinuxTV (`Pong` JSON-RPC check)
```

Useful variants:
- `linuxbox deploy --plan --host <BOX_IP>`: dry-run diff showing exact changed files.
- `linuxbox deploy --host <BOX_IP> --skip-packages --suite all`: fast incremental delta OTA update (fast gzip, cached target C toolchain, skipped redundant reloads, parallelized `self-test` verification) preserving all streaming logins (`Disney+`, `Netflix`, `YouTube`).
- `linuxbox build-daemon --arch <armv7|aarch64|x86_64>`: cross-compile the unified static-musl `linuxbox-daemon` locally via `rustup` + `rust-lld` (zero WSL or Docker).
- `linuxbox test --host <BOX_IP> --suite all`: parallel mode-aware E2E gate verifying LEDs, OpenRC services, `512 MiB` `lz4` zRAM, and active session runtime (`CMA 128M`, Mali-400 GBM, JSON-RPC `:8085`, Widevine, IR, `/extlinux/extlinux.conf`, or PCBox Xorg/C11 Perf HUD/GTK3 `linuxbox-control`).

---

## 5. CI/CD & Release Automation

- [`.github/workflows/ci.yml`](../.github/workflows/ci.yml): parallel jobs on Node-24 GitHub Actions (`@v7`) running `linuxbox validate`, `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -W clippy::pedantic -D warnings` (host + `armv7`), multi-arch static daemon cross-builds, 8 `schemas/*.schema.json` freshness checks, Python (`unittest`, `ruff`, `mypy`, `ty`), `bash -n`, `shellcheck -S warning`, C11 `-Werror` compilation, `jscpd --threshold 0`, and pure LF enforcement.
- [`.github/workflows/build-image.yml`](../.github/workflows/build-image.yml): builds and checks images across `linuxbox`, `core`, `libreelec`, and `armbian` with parallel `xz -T0`.
- [`.github/workflows/release.yml`](../.github/workflows/release.yml): cross-compiles multi-OS `linuxbox` binaries, multi-arch static `linuxbox-daemon`, and RK322x `.img.xz` images, emitting `releases-manifest.json` on `v*` tags.
