---
name: linuxbox-firmware-flash
description: >-
  Builds reproducible LinuxBox OS images across editions (`linuxbox`, `core`,
  `libreelec`, `armbian`) with 3-layer rootfs caching, cross-builds the native multi-arch daemon,
  flashes straight to internal eMMC via Rockchip USB Maskrom (`rkdeveloptool`), and describes the
  GitHub Releases publishing flow.
---

# Firmware Build, eMMC Flash and Release Publishing

## Step 1 - Check sources and pick an edition
```sh
cargo run -p linuxbox-cli -- --config linuxbox.toml sources check
```
Editions (`linuxbox build --target`):
- `linuxbox` *(default)*: flagship dual-mode OS (`minirootfs` -> `core-rootfs` -> `tv-rootfs` + `pc-rootfs`), boots into **LinuxTV** and switches to **PCBox** desktop on demand.
- `core`: headless base (`< 80 MiB` RAM) with OpenRC, SSH, network, and LEDs.
- `libreelec` / `armbian`: upstream images adapted with the board DTB, IR, and LED controller.

## Step 2 - Build the native daemon and the image
```sh
cargo run -p linuxbox-cli -- --config linuxbox.toml build-daemon --arch <armv7|aarch64|x86_64|riscv64>
cargo run --release -p linuxbox-cli -- --config linuxbox.toml build --target linuxbox --compress --uboot-fdt
```
`build-daemon` uses `rustup` + `rust-lld` and works identically in `pwsh` and `bash` (no WSL, Docker, or C cross-compiler). The image and its `.sha256` land in `.linuxbox/out/` after `builder/check-image.sh` validation. `--rootfs-cache` reuses the `core-rootfs` layer. The image build itself runs on Linux, WSL2, or Docker.

## Step 3 - Mandatory 4 MiB backup before U-Boot FIT or flash
Before applying `--uboot-fdt` to an eMMC that already boots:
```sh
sudo mkdir -p /var/backups/linuxbox
sudo dd if=/dev/mmcblk2 of=/var/backups/linuxbox/emmc_bootloader_4mb_orig.img bs=1M count=4 status=none
sha256sum /var/backups/linuxbox/emmc_bootloader_4mb_orig.img
```
Confirm the modified FIT header is exactly `1536` bytes and the `dtc`-compiled `fdt-1` is `<= 65536` bytes before writing sectors `0x40000` / `0x184200`.

## Step 4 - USB Maskrom flash (`linuxbox flash`)
1. Connect a USB-A male-to-male cable to the OTG port while holding Reset/Maskrom (`gpiochip3:25` on RK3229).
2. On Windows attach the Rockchip device (`2207:320b`) to WSL2 (Admin PowerShell): `usbipd list`, `usbipd bind --busid <BUSID>`, `usbipd attach --wsl --busid <BUSID>`.
3. Flash LBA `0x0`: `cargo run --release -p linuxbox-cli -- --config linuxbox.toml flash` (runs `rkdeveloptool db <miniloader>` -> `wl 0x0 <image>` -> `rd`). Unplug OTG before connecting HDMI.

## Step 5 - Publish a release (GitHub Releases)
`.github/workflows/release.yml` builds CLI binaries (Linux, Windows, macOS), edition images, SHA-256 files, and `releases-manifest.json` on tags `v*`. Users on the internet should download release assets and apply OTA bundles instead of rebuilding. Planned hardening: per-arch OTA bundles with a signature verified before extraction, a box-side `update {check|apply|rollback}` command, and SHA-pinned actions with least-privilege `permissions`.
