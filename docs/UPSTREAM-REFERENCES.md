# LinuxBox — Upstream References Matrix & Fork Reproducibility Guide

> Language: **English** · [Português (Brasil)](i18n/pt-BR/README.md) · [Español](i18n/es/README.md) · [Blueprint](ABOUT.md)

This document centralizes every external upstream source used by **LinuxBox** (evolved from the *AlpineBox / BTV E9* prototype), declared as a **Single Source of Truth (SSOT)** in [`sources.toml`](../sources.toml) and rendered to target boards at `/etc/linuxbox/sources.json`.

Contributors forking this repository never have to hunt scattered URLs across shell scripts: inspect [`sources.toml`](../sources.toml) and run `linuxbox sources list`, `linuxbox sources check`, and `linuxbox sources fetch`.

---

## Overview of the Upstream Pillars

**LinuxBox** fuses curated upstream components onto Rockchip RK322x / ARM TV Boxes:

| Pillar / Upstream | Role in LinuxBox | Repo / Runtime Integration | Canonical URL | Integrity Check |
| :--- | :--- | :--- | :--- | :--- |
| **1. Armbian (`rk322x-box`)** | Bootloader (`idbloader`/`u-boot FIT`/`trust`), `current-rockchip` Linux kernel (`6.18.x`), `/lib/modules`, `/lib/firmware`, `rk322x-box.dtb`, overlays (`.dtbo`) | [`builder/build-image.sh`](../builder/build-image.sh) (`linuxbox`/`core`/`armbian`) + `linuxbox patch-dtb` | <https://armbian.com/boards/rk322x-box> · <https://github.com/armbian/community/releases> | Pinned in `[armbian]` / `[images.armbian]` + GitHub Releases API fallback (`sha256:` digest) |
| **2. Alpine Linux (`armv7` `minirootfs`) & Nura lineage** | Clean 3-layer modular userland (`minirootfs` -> `core-rootfs` -> `tv-rootfs`/`pc-rootfs`), musl, BusyBox, clockless OpenRC | [`builder/build-image.sh`](../builder/build-image.sh) + [`editions/`](../editions/) + [`profiles/`](../profiles/) + self-contained themes in [`assets/desktop/`](../assets/desktop/) | <https://dl-cdn.alpinelinux.org/alpine> · <https://nura.eco/> | `[rootfs].minirootfs_sha256` pinned in [`sources.toml`](../sources.toml) |
| **3. Kodi (LinuxTV) & LibreELEC RK322x (`ilmich`)** | Dedicated `libreelec` target image, VPU/RGA/DRM/DMA-Heap/CEC udev rules, **Kodi 21 Omega (GBM)** + streaming add-ons + runtime Widevine CDM | [`profiles/linuxtv.toml`](../profiles/linuxtv.toml), [`linuxtv-setup`](../assets/usr-local-bin/linuxtv-setup), [`linuxtv-init`](../assets/usr-local-bin/linuxtv-init), [`99-rk322x-vpu.rules`](../assets/etc/udev/99-rk322x-vpu.rules) | <https://ilmich.libreelec.tv/> · <https://mirrors.kodi.tv/addons/omega/addons.xml.gz> · <https://slyguy.uk/> | `[images.libreelec].sha256` pinned in [`sources.toml`](../sources.toml); Widevine verified via MD5 manifest + `dlopen` |
| **4. Rockchip (`rkbin` / `rkdeveloptool`)** | USB Maskrom miniloader (`rk322x_miniloader_at_v2.56.bin`, VID `2207` / PID `320b`) and eMMC flashing tool | `linuxbox flash` ([`builder_cmd.rs`](../crates/linuxbox-cli/src/builder_cmd.rs)) | <https://github.com/rockchip-linux/rkbin> · <https://github.com/rockchip-linux/rkdeveloptool> | `[rkbin].loader_sha256` pinned in [`sources.toml`](../sources.toml) |

*(Historical note: early prototypes built atop downstream `postmarketOS` / `Nura` `rockchip-rk322x` roots; **LinuxBox** now bootstraps directly from verified upstream **Alpine `armv7` `minirootfs`** layered cleanly in [`builder/build-image.sh`](../builder/build-image.sh).)*

---

## 1. Armbian (`rk322x-box` / CSC `jock` / Paolo Sabatino)

- **Role in image builds:** unpacks `/boot`, `/lib/modules`, `/lib/firmware`, raw eMMC bootloader sectors, applies `rk322x-emmc.dtbo` + board LED overlay, and invokes `linuxbox patch-dtb` to enable Mali-400 GPU, HDMI, IR, MMC, SARADC, SDIO Wi-Fi tuning, `cma=128M`, and off-state boot LEDs (plus optional `--uboot-fdt` cold-boot EPHY silence).
- **Rolling `trunk.*` tags & automatic resolution:** pinned release in [`sources.toml`](../sources.toml) is **`Armbian_community_26.11.0-trunk.137_Rk322x-box_trixie_current_6.18.64_minimal.img.xz`**, with automatic GitHub Releases API fallback (`resolve_image_source()` in [`builder_cmd.rs`](../crates/linuxbox-cli/src/builder_cmd.rs)) matching `asset_contains` (`["Rk322x-box", "trixie_current", "_minimal.img.xz"]`) and `sha256:` verification.
- **Multitool (`images.multitool`)**: optional SD recovery helper linked in [`sources.toml`](../sources.toml).

---

## 2. 3-Layer Alpine Linux Rootfs (`[rootfs]`)

- `[rootfs]` in [`sources.toml`](../sources.toml) pins **`alpine-minirootfs-3.24.4-armv7.tar.gz`** (`edge/{main,community,testing}`).
- [`builder/build-image.sh`](../builder/build-image.sh) expands `minirootfs` once (`Layer 1`), builds cached **`core-rootfs`** (`Layer 2`), and specializes into `core` or dual-mode `linuxbox` (`tv-rootfs` + `pc-rootfs`, `Layer 3`), plus optional local `pmbootstrap` chroot import if present.
- Self-contained desktop icons, launchers, Firefox policies, and themes live inside [`assets/desktop/`](../assets/desktop/).

---

## 3. Kodi (LinuxTV) & LibreELEC RK322x (`ilmich`)

- **Pinned `libreelec-12` image:** `LibreELEC-RK322X.arm-12.2-nightly-20260311-1b9970a-rk322x.img.gz` from <https://ilmich.libreelec.tv/>.
- **Isolated VPU FFmpeg (`build-ffmpeg-v4l2request.sh`):** downloads `ffmpeg-6.0.1.tar.xz` (SHA-256 `9b16b8731d78e596b4be0d720428ca42df642bb2d78342881ff7f5bc29fc9623`) + 3 pinned LibreELEC `12.2` patches, validates ABI against `/usr/bin/kodi-gbm`, and installs into `/usr/local/lib/linuxbox-ffmpeg-v4l2request`.
- **Runtime Widevine ARMv7 & repositories via SSOT:** `[kodi]` in [`sources.toml`](../sources.toml) pins `widevine_modules_url`, `widevine_base_url`, and the 4 repositories (`kodi_omega`, `slyguy`, `castagnait`, `sandmann79`), read at runtime from `/etc/linuxbox/sources.json` by `load_kodi_sources()` in [`linuxtv-setup`](../assets/usr-local-bin/linuxtv-setup).

---

## 4. Quick Fork Checklist

```sh
cargo run --release -p linuxbox-cli -- --config linuxbox.example.toml validate
cargo run --release -p linuxbox-cli -- --config linuxbox.example.toml sources list
cargo run --release -p linuxbox-cli -- --config linuxbox.example.toml sources check
cargo run --release -p linuxbox-cli -- init
cargo run --release -p linuxbox-cli -- sources fetch --target all
cargo run --release -p linuxbox-cli -- build --target linuxbox --compress
cargo run --release -p linuxbox-cli -- flash
```

**Tracked in Git vs. Local Cache:**
- **Tracked in Git:** Rust workspace (`crates/`), SSOT manifests (`boards/`, `editions/`, `remotes/`, `profiles/`, `catalog/`, `i18n/`, `linuxbox.example.toml`, `sources.toml`), all 8 exported JSON schemas (`schemas/`), target assets (`assets/`), builders (`builder/`), agent skills (`.agents/skills/`), tests (`tests/`), and documentation (`docs/`).
- **Git-ignored (`.linuxbox/`, `target/`, `linuxbox.toml`):** downloaded images/loaders (`.linuxbox/cache/`), rootfs layer cache, built `.img` files (`.linuxbox/out/`), staging trees (`.linuxbox/stage/`), eMMC backups (`.linuxbox/backups/`), and runtime CDM/add-ons (`libwidevinecdm.so` under `/home/<user>/.kodi/`).

---

## 5. Credits, Attribution & Upstream Licenses

| Component / Project | Scope | Upstream License | Link |
| :--- | :--- | :--- | :--- |
| **LinuxBox** | Rust SSOT CLI, Web Hub, IR/LED daemons, DTB/U-Boot FIT patchers, `skin.linuxbox`, 3-layer builder | MIT ([`LICENSE`](../LICENSE)) | Project Repository |
| **Armbian & `rk322x-box` (`jock`, `paolosabatino`)** | U-Boot/kernel/overlays for Rockchip RK322x and base images | GPLv2 | <https://armbian.com/boards/rk322x-box> · <https://github.com/paolosabatino/armbian-build> |
| **Alpine Linux** | Lightweight `armv7` `minirootfs`, `musl`, BusyBox, OpenRC & `apk` package base | MIT / GPL (per package) | <https://alpinelinux.org/> |
| **LibreELEC RK322x (`ilmich`)** | RK322x LibreELEC images, V4L2-Request patches, and VPU/RGA/DRM rules | GPLv2 | <https://ilmich.libreelec.tv/> · <https://github.com/ilmich/LibreELEC.tv> |
| **Kodi (`xbmc`)** | Open-source 10-foot media center (`kodi-gbm`) | GPLv2+ | <https://kodi.tv/> |
| **SlyGuy / CastagnaIT / Sandmann79** | Third-party streaming add-ons & repos (user-installed at runtime) | Various | <https://slyguy.uk/> · <https://github.com/CastagnaIT/plugin.video.netflix> · <https://github.com/Sandmann79/xbmc> |
| **Rockchip (`rkbin` / `rkdeveloptool`)** | DDR/Trust/Maskrom miniloaders & USB eMMC flashing tool | Proprietary blobs (`rkbin`) / GPLv2 (`rkdeveloptool`) | <https://github.com/rockchip-linux/rkbin> · <https://github.com/rockchip-linux/rkdeveloptool> |

> [!IMPORTANT]
> **`libwidevinecdm.so` (Google Widevine CDM):** third-party proprietary binary. This repository **never** bundles or redistributes `libwidevinecdm.so`; when enabled by the user via `linuxtv-setup`, it is fetched at runtime on the user's own device directly from upstream.
