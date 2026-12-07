# Compatible Devices & Supported Hardware Matrix

> Language: **English** · [README](../README.md) · [Português (Brasil)](i18n/pt-BR/README.md) · [Español](i18n/es/README.md) · [SSOT Architecture](architecture-ssot.md)

**LinuxBox** targets ARMv7 TV Boxes built around **Rockchip RK3228A / RK3228B / RK3229** SoCs (quad-core Cortex-A7, Mali-400 MP2 GPU with Lima, stateless `rkvdec`/`hantro` VPU, internal eMMC or microSD boot), using declarative board profiles under [`boards/`](../boards/).

---

## Tier 1 — Hardware-Verified Reference Boards

| Model / Variant | SSOT Profile | SoC | RAM / Flash | Wi-Fi / BT | Hardware Verification Status |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **BTV E9 / BTV E9+ / R29 (`XT-MX5_V01`)** | [`boards/btv-e9-xt-mx5.toml`](../boards/btv-e9-xt-mx5.toml) | RK3229 | 1024 MB DDR3 / 8 GB eMMC | `ssv6051p` (SDIO `25 MHz`, no-HS + `200 ms` `sdio-pwrseq` delay; scans & connects on `wlan0`) | **Fully verified on live hardware:** Mali-400 GBM, V4L2-Request, CMA `128M`, 48 kHz ALSA HDMI (`1080p60` TV & `720p60` Blackmagic OBS), Tri-State 200 Hz RT PWM LEDs (`3:21`+`0:1` & `2:8`+`2:14`), `ssv6051p` Wi-Fi (`wlan0`), NEC IR (`btv-e9-nec`), U-Boot FIT silent-NET patch, opt-in ADB `:5555`. |

---

## Tier 2 — SSOT Board Profiles Shipped in Repository

Ready-to-deploy SSOT templates modeled from upstream DTS overlays (`rk322x-led-conf*`); validate GPIO/LED mapping on your unit via `linuxbox leds inspect` / `linuxbox leds calibrate` and `linuxbox ir capture`:

| Model / Variant | SSOT Profile | SoC | Target DTBs / Notes |
| :--- | :--- | :--- | :--- |
| **A95X R1 / Nexbox** | [`boards/a95x-r1.toml`](../boards/a95x-r1.toml) | RK3229 (`armv7`) | `led-conf4`, eMMC overlay |
| **MXQ 4K / MXQ Pro / V88 Mars (`R329Q`)** | [`boards/mxq-4k.toml`](../boards/mxq-4k.toml) | RK3229 (`armv7`) | `led-conf2`, classic `R329Q` RK3229 family |
| **XMS6 / H96 Mini / Generic RK3229** | [`boards/rk3229-xms6.toml`](../boards/rk3229-xms6.toml) | RK3229 (`armv7`) | `led-conf1`, fallback DTB donor |
| **H96 Max / A95X R3 (RK3318 / RK3328)** | [`boards/rk3318-box.toml`](../boards/rk3318-box.toml) | RK3318 (`aarch64`) | ARM64 Rockchip (`modesetting`, `256M` CMA, `generic-android-tvbox`) |
| **T95 / X96Q / Tanix TX6s (Allwinner H616/H618/H313)** | [`boards/h616-tvbox.toml`](../boards/h616-tvbox.toml) | H616 (`aarch64`) | ARM64 Allwinner Panfrost/Cedrus (`ttyS0`, `LBA 16`) |
| **X96 Air / TX3 (Amlogic S905X3/S905X/S905W)** | [`boards/amlogic-s905x3.toml`](../boards/amlogic-s905x3.toml) | S905X3 (`aarch64`) | ARM64 Amlogic Meson (`ttyAML0`, `LBA 1`) |
| **Generic x86_64 PC / HTPC** | [`boards/generic-x86-64.toml`](../boards/generic-x86-64.toml) | x86_64 (`x86_64`) | NVMe/GPT `modesetting` profile (`generic-android-tvbox`, `512 MB` zram) |

---

## Tier 3 — Compatible RK3228A / RK3228B / RK3229 Family (Community Bring-Up)

Because LinuxBox boots on Armbian `rk322x-box` U-Boot + Linux `6.18.x` kernel/overlays, any RK3228A, RK3228B, or RK3229 TV Box supported by Armbian `rk322x-box` can be onboarded without touching core OS scripts:

| Common Retail Boxes / Mainboards | SoC Family | Bring-Up Flow |
| :--- | :--- | :--- |
| **MXQ Pro 4K** (`R329Q_V2.0` / `V3.1`) · **Scishion V88 / V88 Piano / V88 Pro** | RK3229 / RK3228B | `linuxbox board probe --host <IP> --out boards/<id>.toml` |
| **H96 Mini RK3229** · **X96 Mini (RK3229 clones)** · **TX2 / TX2-R2** | RK3229 / RK3228 | `linuxbox board probe` + `linuxbox ir capture` |
| **T95D / T95Z / T95K (RK3229 variants)** · **Mini M8S (RK3229)** | RK3229 | `linuxbox board probe` + `linuxbox leds calibrate` |
| **Beelink X2** · **MK809V** · **Q+ / Q-Box (RK3229)** · **Sunvell R69** | RK3228 / RK3229 | Select matching `led_profile_name` (`led-conf1..7`) |
| **XT-MX4N / R28 / R29 PCB revisions** | RK3229 | Similar to `btv-e9-xt-mx5`; confirm protected GPIOs first |

### Minimum Hardware Requirements & Notes
- **SoC**: Rockchip RK3228A, RK3228B, or RK3229 (ARMv7 Cortex-A7 + Mali-400). Boxes sold under the same shell name (e.g., MXQ Pro 4K, X96 Mini) often ship with Amlogic `S905W`/`S905X` or Allwinner `H3`/`H6`/`H313` instead — inspect PCB markings or `/proc/device-tree/compatible` (`rockchip,rk3229` / `rockchip,rk3228`) before flashing to eMMC.
- **Memory & Storage**: `1024 MB`+ RAM (`512 MiB` `lz4` zram + `cma=128M` tuned out of the box), `4 GB`–`16 GB` internal eMMC (or microSD). Boxes using raw NAND flash without eMMC controller support require microSD boot (`[storage].kind = "sd"`).
- **USB Maskrom Flash**: OTG USB-A port + reset switch (typically inside the AV jack) exposing Rockchip VID `2207` / PID `320b` for `linuxbox flash`.

---

## Bring-Up Workflow, Intra-Box Detection & Developer Mode

LinuxBox includes an on-device **Developer Mode**, multi-ARM probe (`hw-probe`), and **Kodi Dynamic IR Mapper** (`DialogButtonMenu` / Engrenagem / `linuxbox-control --tab dev`) so new ARMv7 and ARM64 devices can be adapted without writing boilerplate by hand:

1. **Intra-box auto-detection & board matching over SSH**:
   ```sh
   cargo run -p linuxbox-cli -- --config linuxbox.toml board match --host <BOX_IP>
   cargo run -p linuxbox-cli -- --config linuxbox.toml board probe --host <BOX_IP> --out boards/<new-board>.toml
   ```
   `hw-probe` classifies Rockchip (`RK322x`, `RK3318`/`RK3328`, `RK3399`, `RK356x`, `RK3588`), Allwinner (`H3`/`H5`/`H6`/`H616`/`H618`/`H313`), Amlogic (`S905*`/`S912`/`S922X`), and Broadcom BCM platforms cleanly, detecting MAC OUIs, SDIO Wi-Fi VID:PIDs, `/dev/lirc*`, GPU/VPU nodes, and `[[protected_gpios]]`.
2. **Developer Mode (`linuxbox dev`, Kodi & `linuxbox-control --tab dev`)**:
   ```sh
   cargo run -p linuxbox-cli -- --config linuxbox.toml dev status --host <BOX_IP>
   cargo run -p linuxbox-cli -- --config linuxbox.toml dev enable --host <BOX_IP> --kodi-osd
   ```
3. **Deterministic Dynamic IR Assignment inside Kodi, GTK3, or API**:
   - Open Quick Menu (**3 Listras** / **ShutdownMenu** / **Accounts -> IR Remote Mapping**), **`linuxbox-control --tab dev`**, or `POST /api/dev/ir-map` (`:8080`).
   - Select any semantic function (Power, PCBox/LinuxTV, TV, YouTube Livre, Disney+, Netflix, Accounts, Context Menu) and press **1 button** on any physical NEC/RC5/RC6 remote — `ir-mouse-daemon` enforces strict 1-to-1 binding (blocking protected D-Pad/OK/Back/Backspace navigation keys) and hot-reloads `/etc/linuxbox/ir-overrides.json` with zero restarts.
   - Export the live merged remote definition cleanly back to SSOT:
     ```sh
     cargo run -p linuxbox-cli -- --config linuxbox.toml dev export-remote --host <BOX_IP> --remote-id <new-remote> --out remotes/<new-remote>.toml
     ```
4. Run safe electrical + camera LED discovery (`leds inspect` -> `leds electrical-probe` -> `leds calibrate --camera`).
5. Validate and contribute your TOML files ([`CONTRIBUTING.md`](../CONTRIBUTING.md)).
