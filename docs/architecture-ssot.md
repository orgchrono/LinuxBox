# LinuxBox SSOT Architecture & Multi-Board Ecosystem

> Language: **English** · [Português (Brasil)](i18n/pt-BR/README.md) · [Español](i18n/es/README.md) · [Blueprint](ABOUT.md)

**LinuxBox** eliminates scattered magic values, environment assumptions, and distro hardcoding by compiling **every hardware, edition, remote, display, audio, performance, LED, IR, constant, localization, and package setting from typed Rust TOML definitions** (`crates/linuxbox-schema` + `crates/linuxbox-i18n`) into **8 exported JSON Schemas** (`schemas/*.schema.json`) and rendered target artifacts (`/etc/linuxbox/constants.json`, `/etc/linuxbox/i18n.json`, `/etc/linuxbox/runtime.env`, `/etc/linuxbox/leds.conf`, `/etc/linuxbox/ir-actions.json`, `edition.json`, `remote.json`, `sources.json`, `profiles.json`, `build-plan.json`, overlays, and `extlinux.conf`).

---

## 1. The Eight SSOT Layers

| Source File(s) | Rust Struct (`linuxbox-schema` / `i18n`) | Exported JSON Schema | Purpose |
| :--- | :--- | :--- | :--- |
| `boards/<board>.toml` | `BoardSpec` | `schemas/board.schema.json` | Hardware truth: SoC, arch, RAM, eMMC LBAs, `[boot]`, `[audio]`, `[display]`, `[performance]`, `[wifi]`, `[memory]`, `[buttons]`, `[ir]`, `[[protected_gpios]]`, `[[leds]]`, `[led_semantics]`, `[[led_states]]` |
| `editions/<edition>.toml` | `EditionSpec` | `schemas/edition.schema.json` | OS edition definitions (`linuxbox`, `core`, `libreelec`), default mode, 3-layer `rootfs_layers`, base profiles, builder target, RAM estimate |
| `remotes/<remote>.toml` | `RemoteSpec` | `schemas/remote.schema.json` | IR protocol (`nec`), keymap reference, raw scancodes, and dual-mode semantic `[actions.linuxtv]` vs `[actions.pcbox]` |
| `profiles/<profile>.toml` | `ProfileSpec` | `schemas/profile.schema.json` | Role bundles: `packages.{alpine,debian}_{required,optional}`, `[openrc]` runlevels (`sysinit`, `boot`, `default`), `[[hub_links]]` |
| `catalog/defaults.toml` | `DefaultsSpec` | `schemas/defaults.schema.json` | Canonical defaults, ports, `/etc/linuxbox/` & `/run/` paths, IR/LED timings, hardware bounds, `[[streaming_platforms]]`, `[[soc_profiles]]`, `[[themes]]` -> `/etc/linuxbox/constants.json` |
| `i18n/{en-US,pt-BR,es-ES}.toml` | `I18nCatalog` | `schemas/i18n.schema.json` | Compile-time verified translations + Kodi `#32001..#32098` strings -> `crates/linuxbox-i18n` & `/etc/linuxbox/i18n.json` |
| `sources.toml` | `SourcesManifest` | `schemas/sources.schema.json` | Pinned upstream URLs, `[armbian]`, `[rootfs]` (`minirootfs` + SHA-256), `[images.*]`, `[rkbin]` loader, and `[kodi]` repos |
| `linuxbox.toml` (from `linuxbox.example.toml`) | `UserConfig` | `schemas/config.schema.json` | Local machine choices: selected `edition`, `board`, `remote`, `profiles`, `[device]` SSH/hostname, `[desktop]`, `[leds]`, `[power]` |

---

## 2. Board & Remote Schema Highlights (`boards/*.toml`, `remotes/*.toml`)

Every board file under `boards/` supports uniform defaults (`#[serde(default)]`) and strict validation in `crates/linuxbox-schema/src/validate.rs`:

### `[storage]` & `[boot]`
- Defines storage type (`emmc` / `nand` / `sd`), overlay (`emmc`), raw eMMC bootloader LBAs (`lba_idbloader = 64`, `lba_uboot_fit = 16384`, `lba_trust = 24576`, `lba_boot_part = 32768`), DTB filenames (`dtb`, `fallback_dtb`), initial kernel HDMI cmdline (`hdmi_mode = "video=HDMI-A-1:1280x720@60e"`), CMA reservation (`cma_mb = 128`), and Xorg driver (`fbdev` / `modesetting`).

### `[audio]` & `[display]`
- Rendered into `/etc/linuxbox/runtime.env`:
  - `LINUXBOX_ALSA_HDMI_DEVICE`: ALSA output sink for Kodi (`ALSA:default|Default (HDMI 100c0000.i2s0-i2s-hifi i2s-hifi-0)`).
  - `LINUXBOX_AUDIO_SAMPLE_RATE`: locked PCM rate (`48000` Hz for capture cards and TVs).
  - `LINUXBOX_HDMI_MODE` / `LINUXBOX_LEGACY_CAPTURE_MAX_PCLK_KHZ`: EDID auto-probing (`1080p60` on TVs when DTD `pclk > 75000 kHz`, `720p60` safe ceiling on legacy Blackmagic `BMD HDMI` capture cards).
  - `LINUXBOX_BOOT_TIMEOUT_DS`: Extlinux menu timeout (`10` = 1.0 s).

### `[performance]` & `[memory]`
- Rendered into `/etc/linuxbox/runtime.env` (`LINUXBOX_CPU_GOVERNOR`, `LINUXBOX_GPU_GOVERNOR`, `LINUXBOX_GPU_POLLING_MS`, `LINUXBOX_THERMAL_WARN_HIGH_C`, `LINUXBOX_THERMAL_WARN_CLEAR_C`, `LINUXBOX_KODI_CACHE_MB`, `LINUXBOX_ZRAM_SIZE_MB`, `LINUXBOX_ZRAM_ALGO`, `LINUXBOX_SWAPPINESS`):
  - `cpu_governor`: `"schedutil"` with safe `"ondemand"` kernel fallback.
  - `gpu_governor` / `gpu_polling_ms`: Mali-400 `"simple_ondemand"` with fast `50 ms` polling ramping smoothly to `500 MHz` without locking idle thermal rails.
  - `kodi_cache_mb`: `24` MiB streaming read-ahead (`25165824` bytes, `readfactor=4.0`, `chunksize=131072`).
  - `zram`: `512 MiB` `lz4` compressed RAM swap (`swappiness=100`, kernel `zswap` disabled via `/sys/module/zswap/parameters/enabled`, `vfs_cache_pressure=65`, `page-cluster=0`, MGLRU `lru_gen=7`) with `disable_emmc_swap = true` (thermal warning `>= 92°C`, clear `<= 85°C`).

### `[ir]`, `remotes/*.toml` & `[[protected_gpios]]` / `[[leds]]`
- `remotes/*.toml` decouples physical scancodes from foreground mode behavior via `[actions.linuxtv]` and `[actions.pcbox]` (compiled to `/etc/linuxbox/ir-actions.json` + `/etc/rc_keymaps/*.toml`). Inspect with `linuxbox ir map`.
- `[[protected_gpios]]`, `[[leds]]`, `[led_semantics]`, `[[led_states]]`, and `[leds]` render `/etc/linuxbox/leds.conf` and DTS overlays (`linuxbox leds gen-dts`), enforced identically by `/usr/local/bin/led-ctl` and `linuxbox patch-dtb`.

---

## 3. Existing Board Catalog

| Board ID | Target Hardware | SoC | RAM | Special Notes |
| :--- | :--- | :--- | :--- | :--- |
| `btv-e9-xt-mx5` | **BTV E9 / R29 (`XT-MX5_V01`)** | RK3229 (`armv7`) | 1024 MB | Verified dual bi-color Power (`3:21`+`0:1`) & Net (`2:8`+`2:14`) PWM truth table, `ssv6051p` Wi-Fi, NEC remote (`btv-e9-nec`), U-Boot FIT silent-NET patch |
| `a95x-r1` | **A95X R1 (RK322x variant)** | RK3229 (`armv7`) | 1024 MB | Template RK322x eMMC TV box layout |
| `mxq-4k` | **MXQ 4K RK3229 (`R329Q`)** | RK3229 (`armv7`) | 1024 MB | Classic R329Q reference template (`rk322x-led-conf1`) |
| `rk3229-xms6` | **RK3229 XMS6 (`S6/XMS6`)** | RK3229 (`armv7`) | 1024 MB | Fallback DTB donor and XMS6 board template |
| `rk3318-box` | **H96 Max / A95X R3 (RK3318)** | RK3318 (`aarch64`) | 2048 MB | ARM64 Rockchip starter profile (`modesetting`, `256M` CMA, `generic-android-tvbox`) |
| `h616-tvbox` | **T95 / X96Q / TX6s (H616/H313)** | H616 (`aarch64`) | 2048 MB | ARM64 Allwinner Panfrost/Cedrus starter (`ttyS0`, `LBA 16`) |
| `amlogic-s905x3` | **X96 Air / TX3 (S905X3)** | S905X3 (`aarch64`) | 2048 MB | ARM64 Amlogic Meson starter (`ttyAML0`, `LBA 1`) |
| `generic-x86-64` | **Generic x86_64 PC / HTPC** | x86_64 (`x86_64`) | 4096 MB | NVMe/GPT `modesetting` profile (`generic-android-tvbox`, `512 MB` zram, `64 MB` Kodi cache) |

---

## 4. Runtime Rendering Flow

```text
boards/<board>.toml ───┐
editions/<edition>.toml┼─► linuxbox-schema ─► .linuxbox/stage/
remotes/<remote>.toml ─┤   + linuxbox-i18n    ├── etc/linuxbox/{constants,i18n}.json
catalog/defaults.toml ─┤                      ├── etc/linuxbox/runtime.env & leds.conf
i18n/*.toml ───────────┤                      ├── etc/linuxbox/ir-actions.json
profiles/*.toml ───────┤                      ├── etc/linuxbox/{edition,remote,sources,profiles}.json
linuxbox.toml ─────────┤                      ├── etc/linuxbox/linuxbox-leds-overlay.dts
sources.toml ──────────┘                      ├── etc/elogind/logind.conf.d/10-linuxbox-power.conf
                                              ├── usr/local/bin/{hw-probe,ir-mouse-daemon,led-ctl,...}
                                              ├── etc/asound.conf & etc/sysctl.d/99-linuxbox.conf
                                              └── build-plan.json
```

All generated files use pure LF (`\n`). Runtime Kodi overrides live persistently at `/etc/linuxbox/ir-overrides.json` and `/etc/linuxbox/dev-mode.json`. Whenever any field in `crates/linuxbox-schema/src/*.rs`, `catalog/defaults.toml`, or `i18n/*.toml` changes:
```sh
cargo run -p linuxbox-cli -- --config linuxbox.example.toml schema export --out schemas
cargo run -p linuxbox-cli -- --config linuxbox.example.toml validate
cargo test --workspace
```

---

## 5. Adding a New TV Box / Board

1. Match against known profiles or probe live hardware safely over SSH into a schema-valid starter TOML:
   ```sh
   cargo run -p linuxbox-cli -- --config linuxbox.toml board match --host <BOX_IP>
   cargo run -p linuxbox-cli -- --config linuxbox.toml board probe --host <BOX_IP> --out boards/my-arm-box.toml
   ```
2. Refine `id`, `name`, `soc`, `arch`, `ram_mb`, `[storage]` LBAs, `[boot]` DTBs, `[wifi]`, and keep every pin listed in `[[protected_gpios]]` (`validate_gpio_pin` allows `gpiochip0..=7` lines `< 256` on non-RK322x ARM SoCs while keeping RK322x `gpiochip0..=3` bounds intact).
3. Enable Developer Mode (`linuxbox dev enable --host <BOX_IP>` or `linuxbox-control` / headless `:8080/api/dev`), map buttons deterministically inside Kodi or capture raw scancodes over SSH, then export & validate:
   ```sh
   cargo run -p linuxbox-cli -- --config linuxbox.toml ir capture --host <BOX_IP> --out remotes/my-remote.toml
   cargo run -p linuxbox-cli -- --config linuxbox.toml dev export-remote --host <BOX_IP> --remote-id my-remote --out remotes/my-remote.toml
   cargo run -p linuxbox-cli -- --config linuxbox.toml ir map --remote my-remote
   ```
4. Discover and optically calibrate LEDs without hardware hazards:
   ```sh
   cargo run -p linuxbox-cli -- --config linuxbox.toml leds inspect --host <BOX_IP>
   cargo run -p linuxbox-cli -- --config linuxbox.toml leds electrical-probe --host <BOX_IP>
   cargo run -p linuxbox-cli -- --config linuxbox.toml leds calibrate --host <BOX_IP> --apply-board
   ```
