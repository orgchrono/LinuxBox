# LinuxBox Release, Build, Deploy & Flashing Guide

This document defines the standardized local and CI/CD pipelines for building, flashing, updating via OTA, and publishing **LinuxBox** releases.

---

## 1. Clean Release Baseline (`rev "1"` + Deterministic Content Fingerprints)

Before cutting any release tag (`v*`), embedded Kodi skin and add-on asset revisions are reset cleanly back to baseline **`"1"`** while keeping zero-miss OTA synchronization:

- `LINUXBOX_SKIN_REV = "1"`
- `LINUXBOX_ACCOUNTS_ADDON_REV = "1"`
- `LINUXBOX_YTFREE_ADDON_REV = "1"`

Instead of bumping manual integer counters on every commit, [`linuxtv_assets.rs`](crates/linuxbox-daemon/src/linuxtv_assets.rs) computes deterministic `1-<fnv1a64>` fingerprints across all embedded skin XML/i18n/PO files and Python bridge modules (`service.linuxbox.accounts`, `plugin.video.linuxbox.ytfree`). Any file modification changes the fingerprint automatically and triggers clean asset extraction in `linuxtv-init` without wiping streaming credentials.

---

## 2. Local Build & Cross-Compilation (Windows, Linux & macOS)

End users can install the prebuilt host `linuxbox` binary with SHA-256 verification via [`scripts/install.sh`](scripts/install.sh) (Linux `x86_64` / macOS `aarch64`) or [`scripts/install.ps1`](scripts/install.ps1) (Windows `x86_64`), or compile from source identically under Windows PowerShell and Linux Bash without WSL or Docker for Rust targets:

```sh
# 1. Initialize local git-ignored linuxbox.toml from template (once)
cargo run -p linuxbox-cli -- init --ssh-pubkey ~/.ssh/id_ed25519.pub

# 2. Cross-compile static musl target binary (armv7, aarch64, or x86_64)
cargo run -p linuxbox-cli -- build-daemon --arch armv7

# 3. Validate SSOT manifests across all 3 locales and export schemas
cargo run -p linuxbox-cli -- --lang en-US --config linuxbox.example.toml validate
cargo run -p linuxbox-cli -- --lang pt-BR --config linuxbox.example.toml validate
cargo run -p linuxbox-cli -- --lang es-ES --config linuxbox.example.toml validate
cargo run -p linuxbox-cli -- --config linuxbox.example.toml schema export --out schemas

# 4. Build bootable compressed firmware image (Linux native, WSL2, or Docker runner)
cargo run -p linuxbox-cli -- --config linuxbox.example.toml build --target linuxbox --runner auto --compress
```

C11 micro-helpers (`assets/c/*.c`) compile cleanly under `-std=c11 -O2 -Wall -Wextra -Werror -fstack-protector-strong -D_FORTIFY_SOURCE=2`.

---

## 3. Initial eMMC Flashing (Level 1 Loader vs. Level 2 Maskrom)

When bringing up a fresh box running stock/stale Android firmware, `linuxbox flash` drives `rkdeveloptool` across Rockchip's two hardware boot levels:

1. **Level 1 (`--mode loader`)**: Reboots an existing Android system via `adb reboot bootloader` (`--enter-loader`) or factory button hold into Rockchip USB Loader mode.
2. **Level 2 (`--mode maskrom`)**: Hardware eMMC clock/pin short or Reset/Maskrom button hold (`3:25`), loading `rkbin` DDR/miniloader (`rkdeveloptool db`) before raw sector writes (`wl 0x0`).

Pre-flash safety guardrails:
- Always keep the default 4 MiB eMMC sector backup (`--backup-emmc` -> `.linuxbox/backups/`) before overwriting sector `0x0`.
- Never skip `backup` (`--no-backup`) on unverified boards.

```sh
linuxbox flash --probe
linuxbox flash --enter-loader
linuxbox flash --image .linuxbox/out/linuxbox-linuxbox-btv-e9-xt-mx5.img --mode auto
```

---

## 4. Transactional SSH OTA & Live Verification

Once on the LAN, deploy static binaries, C11 tools, OpenRC scripts, SSOT configs, skin assets, and add-ons directly over Ed25519 SSH (`--skip-packages` for fast incremental updates):

```sh
# Ensure LINUXBOX_ASKPASS_* / BTV_ASKPASS_* are unset before SSH ops
linuxbox deploy --host <BOX_IP> --skip-packages --suite all
```

OTA guarantees:
- **Fast apply path**: skips unneeded `chown -R` recursion and restricts full `compileall` to package installs, compiling only LinuxBox add-on directories after `linuxtv-init`.
- **Single-session mode transitions**: `session-ctl prepare-session` + `mode-switch` coordinate LinuxTV (`kodi-gbm`) and PCBox (`E16`) without breaking OBS 48 kHz ALSA HDMI audio.
- **Credential safety**: never resets Disney+ (`script.module.slyguy/settings.db`), Netflix (`nf_*.sqlite3`), or YouTube (`access_manager.json` / `api_keys.json`) data.
- **Developer Mode & ADB TCP check**:
  ```sh
  linuxbox dev enable --host <BOX_IP> --kodi-osd --adb
  adb connect <BOX_IP>:5555
  linuxbox dev status --host <BOX_IP>
  linuxbox dev disable --host <BOX_IP>
  ```

---

## 5. GitHub Actions Workflows & Artifacts

Three coordinated GitHub Actions workflows enforce CI/CD rigor:

1. **[`.github/workflows/ci.yml`](.github/workflows/ci.yml)** (`push`/`pull_request` on `main`, with `concurrency` cancellation & `Swatinem/rust-cache@v2`):
   - Validates SSOT (`en-US`, `pt-BR`, `es-ES`) and schema drift (`git diff --exit-code schemas/`).
   - Runs `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -W clippy::pedantic -D warnings`, and static `armv7` daemon cross-build.
   - Runs Python unit tests, `py_compile`, `bash -n`, `shellcheck -S warning`, pure-LF (`\n`) enforcement across all tracked directories, and `-Werror` C11 compilation of `assets/c/*.c`.
2. **[`.github/workflows/build-image.yml`](.github/workflows/build-image.yml)** (`workflow_dispatch`):
   - Caches `.linuxbox/cache` rootfs layers keyed on `sources.toml`, `profiles/*.toml`, and `editions/*.toml` and outputs `.img.xz` + `.sha256`.
3. **[`.github/workflows/release.yml`](.github/workflows/release.yml)** (tag push `v*` or `workflow_dispatch`):
   - Runs `verify-gate` first before parallelizing `build-cli` (`linux-x86_64`, `windows-x86_64.exe`, `macos-aarch64`), `build-daemon` (`armv7`, `aarch64`, `x86_64`), and `build-image` (`linuxbox`, `core`, `libreelec`).
   - Publishes all binaries, compressed images, individual `.sha256` files, consolidated `SHA256SUMS`, and `releases-manifest.json` on GitHub Releases.

---

## 6. Pre-Release Checklist & Known Hardware Notes

- [ ] `git diff --exit-code schemas/` clean after `schema export --out schemas`
- [ ] Pure LF (`\n`) across all tracked files; zero `__pycache__/` or `.pyc` artifacts
- [ ] `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -W clippy::pedantic -D warnings`, `python -B -m unittest discover -s tests/python -v`, `armv7`/`aarch64`/`x86_64` cross-builds, `gcc -std=c11 -O2 -Wall -Wextra -Werror` on `assets/c/*.c`, `shellcheck`, and `jscpd` clone check (`--threshold 0`) all pass
- [ ] Live E2E SSH suite passes (`linuxbox test --host <BOX_IP> --suite all`: `100% PASS`) with live OBS confirmation (unified `linuxbox-perf-hud` C11 TV-scaled overlay + Kodi top/bottom HUD + native PCBox desktop/GTK3 QR suite), `/dev/uinput` (`linuxbox remote` UDP + localhost ADB) verification, and `UxPlay` / `x11vnc` / `/cast` checks

> [!TIP]
> **`SSV6051P` Onboard SDIO Wi-Fi (`BTV E9`, kernel `6.18.55`)**: Fixed declaratively via `sdio_max_freq_hz = 25000000`, `sdio_disable_highspeed = true`, and `sdio_pwrseq_delay_ms = 200` in [`boards/btv-e9-xt-mx5.toml`](boards/btv-e9-xt-mx5.toml) (applied by `linuxbox patch-dtb`). Both `eth0` and `wlan0` operate concurrently.
