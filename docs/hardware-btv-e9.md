# Hardware Reference: BTV E9 / R29 (`XT-MX5_V01` — Rockchip RK3229)

> Language: **English** · [Português (Brasil)](i18n/pt-BR/README.md) · [Español](i18n/es/README.md) · [Blueprint](ABOUT.md)

Hardware reference derived from live inspection of the `XT-MX5_V01` mainboard (`Linux current-rockchip armv7l`), `/boot/dtb/overlay/rk322x-led-conf7.dtbo`, Armbian U-Boot `2026.04` FIT `fdt-1`, and optical camera calibration across all safe GPIOs.

---

## 1. Protected GPIOs (`[[protected_gpios]]`)

These pins **must never** be driven by LED probing or calibration:

| Chip / Line | RK Pin | Kernel Consumer / Function | Reason |
| :--- | :--- | :--- | :--- |
| `gpiochip1:3` | `GPIO1_A3` | `spk-en` | Audio amplifier enable |
| `gpiochip1:11` | `GPIO1_B3` | `110b0030.rockchip-ir-receiver` | NEC Infrared receiver |
| `gpiochip1:17` | `GPIO1_C1` | `cd` (`30000000.mmc`) | microSD card-detect |
| `gpiochip2:11` | `GPIO2_B3` | `vdd-hdmi-phy-regulator` (`led-conf7`) | HDMI PHY power rail (`active_low`) |
| `gpiochip2:26` | `GPIO2_D2` | `reset` (SDIO / Wi-Fi) | Wi-Fi controller (`ssv6051p`) reset |
| `gpiochip3:20` | `GPIO3_C4` | `vcc-host-regulator` | 5V USB Host rail |
| `gpiochip3:22` | `GPIO3_C6` | `vcc-otg-regulator` | 5V USB OTG rail |
| `gpiochip3:25` | `GPIO3_D1` | `reset-key` | Physical Reset / Maskrom button |

Additionally, `/usr/local/bin/led-ctl` blocks all `RK322X_CRITICAL_BUS_PINS` (`gpiochip1:16..31` SDMMC/eMMC, `gpiochip2:7` eMMC, `gpiochip1:10..11` UART2, `gpiochip2:0..6` input-only 8 mA pads adjacent to eMMC/NAND) and automatically prunes any pin with `mux_owner != (MUX UNCLAIMED)` in `/sys/kernel/debug/pinctrl/pinctrl-rockchip-pinctrl/pinmux-pins`.

> [!NOTE]
> Live hardware bring-up on `6.18.55-current-rockchip` confirmed why stock RK322x DTBs failed `SSV6051P` init (`-110`/`-84` `-EILSEQ` at `50 MHz`): `mmc@30010000` advertised `150 MHz` + `cap-sd-highspeed` with no `sdio-pwrseq` settle delay. Setting `sdio_max_freq_hz = 25000000`, `sdio_disable_highspeed = true`, and `sdio_pwrseq_delay_ms = 200` in [`boards/btv-e9-xt-mx5.toml`](../boards/btv-e9-xt-mx5.toml) (applied automatically by `patch-dtb`) lets `ssv6051.ko` load `ssv6051-sw.bin` (80/80 blocks verified, firmware `16380`), pass RF calibration, and bring up `wlan0` cleanly alongside `eth0`.

---

## 2. Tri-State + 200 Hz Real-Time PWM LED Architecture (`power` / `net` / `all`)

On the **XT-MX5_V01** PCB, exactly **4 GPIO lines** control the dual front acrylic windows:
- **`gpiochip3:21`** (`GPIO3_C5`): `POWER` green channel (`35%` PWM cap prevents green acrylic bleed into `NET`/`IR`).
- **`gpiochip0:1`** (`GPIO0_A1`, internal pull-up): `POWER` red channel (`low` = off, `hiz` = ~2% leakage, `high@18` = readable standby `red_weak`, `high` = full red).
- **`gpiochip2:8`** (`GPIO2_B0`, 8 mA drive): `NET` green channel (`25%` PWM matches `POWER` 35% perceptual brightness).
- **`gpiochip2:14`** (`GPIO2_B6`, 8 mA drive): `NET` red channel (`high` on link down; mixes with `gpiochip2:8` for lime/orange).

Full SSOT truth table ([`boards/btv-e9-xt-mx5.toml`](../boards/btv-e9-xt-mx5.toml)):

| Window (`group`) | State (`name`) | Visual Color | `3:21` | `0:1` | `2:8` | `2:14` |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| `power` | `green` | Pure green | `high@35` | `low` | - | - |
| `power` | `lime` | Vivid lime (Idle LinuxTV / Busy) | `high@35` | `high@45` | - | - |
| `power` | `yellow` | Warm yellow (Paused / Loading) | `high@25` | `high` | - | - |
| `power` | `orange` | Orange (Thermal / Error warning) | `high@12` | `high` | - | - |
| `power` | `red_weak` | Dim readable red (Standby) | `low` | `high@18` | - | - |
| `power` | `red_strong` | Strong red (Shutdown) | `low` | `high` | - | - |
| `power` | `power_off` | Power off | `low` | `low` | - | - |
| `net` | `net_green` | Net pure green (Ethernet up) | - | - | `high@25` | `low` |
| `net` | `net_lime` | Net lime (Wi-Fi up) | - | - | `high@18` | `high@55` |
| `net` | `net_orange` | Net orange (Degraded / no IPv4) | - | - | `high@4` | `high@60` |
| `net` | `net_red_weak` | Net dim red | - | - | `low` | `high@14` |
| `net` | `net_red_strong` | Net strong red (No carrier) | - | - | `low` | `high` |
| `net` | `net_off` | Net off | - | - | `low` | `low` |
| `all` | `off` | **All off** | `low` | `low` | `low` | `low` |

All PWM timing runs at **200 Hz** inside native real-time Rust (`linuxbox-daemon led-daemon` with pre-opened `gpiochip` file descriptors + `linuxbox-led-pwm` C11 helper, `0%` CPU on static pins) plus gamma 2.0 perceptual scaling (`(pct/100)^2` for `pct < 100`) and smooth loading crossfades (`dual_wave` / `breathe` >= 3% duty floor so LEDs never black out abruptly). Because RK3229 `/dev/gpiochip*` close does not revert `SWPORTA_DDR` automatically, `led-ctl` executes `low -> high -> hiz` before `release_pin()`.

---

## 3. Solving the Bright Green `NET` LED on Cold Boot (U-Boot FIT + Kernel DTB)

### Root Cause
Even when the Linux DTB (`/boot/rk322x-box*.dtb`) and OpenRC set all LEDs off, the **bright green `NET` LED (`gpiochip2:8` + `gpiochip2:14`) turns on full strength immediately at power-on (~0–5 s)** because Armbian's U-Boot `2026.04` FIT image (`0x40000`, 1536-byte header) embeds `fdt-1` at `0x184200` where `/pinctrl/gmac/phy-pins` configures `MUX 2` (hardware EPHY LEDs) with `ethernet@30200000` active and `/leds/main` set to `default-state = "on"`.

### Safe Surgical Fix (`linuxbox patch-dtb --uboot-fdt`)
Linux loads its own `/boot/rk322x-box*.dtb` via `/extlinux/extlinux.conf`, so patching **U-Boot `fdt-1` only** silences cold-boot EPHY flicker **without affecting Linux `eth0`**:
1. Rewrites `/pinctrl/gmac/phy-pins` (`gpiochip2:14` and `gpiochip2:8`) from `0x02` (`EPHY`) to `0x00` (`GPIO`) with pull-down.
2. Sets `ethernet@30200000` `status = "disabled"` inside U-Boot `fdt-1` only.
3. Attaches `pinctrl-0 = <&phy_pins>` to `/leds`.
4. Sets `default-state = "off"` on `/leds/main` and injects `power-standby`, `net-link`, and `net-err` with `default-state = "off"`.

### Mandatory Backup & Recovery Protocol Before Writing `/dev/mmcblk2`
1. Back up the first 4 MiB of eMMC on both the box and workstation:
   ```sh
   sudo mkdir -p /var/backups/linuxbox
   sudo dd if=/dev/mmcblk2 of=/var/backups/linuxbox/emmc_bootloader_4mb_orig.img bs=1M count=4 status=none
   sha256sum /var/backups/linuxbox/emmc_bootloader_4mb_orig.img
   ```
2. Verify `fdt1_new.dtb` compiles cleanly with `dtc`, stays within `<= 65536` bytes, and the FIT header length equals `1536` bytes **before** writing `0x40000` and `0x184200` (`conv=fsync`).
3. Restore instantaneously if ever needed:
   ```sh
   sudo dd if=/var/backups/linuxbox/emmc_bootloader_4mb_orig.img of=/dev/mmcblk2 bs=1M count=4 conv=fsync
   ```

---

## 4. Semantic State Machine & Presets

| Window | Role (`[led_semantics]`) | Default State | Meaning |
| :--- | :--- | :--- | :--- |
| `power` | `booting` | `blink:green` | Booting (while `NET` stays off) |
| `power` | `online` | `green` (dynamic `green`/`yellow`/`lime` in LinuxTV) | Activity-driven (`green` playing, `yellow` paused/loading, `lime` menu, `orange` idle) |
| `power` | `busy` | `lime` | OTA update / critical task |
| `power` | `warning` | `orange` | Thermal alert (`>= 92°C`, clears `<= 85°C`) |
| `power` | `standby` | `red_weak` | Soft-standby via IR Power |
| `power` | `shutdown` | `red_strong` | Shutdown / poweroff sequence (`led-ctl --shutdown`) |
| `all` | `night` | `off` | All windows off |
| `net` | `net_eth_idle` / `net_eth_txrx` | `net_green` / `blink:net_green` | Ethernet link + IPv4 + default route |
| `net` | `net_wifi_idle` / `net_wifi_txrx` | `net_lime` / `blink:net_lime` | Wi-Fi link + IPv4 + default route |
| `net` | `net_degraded` | `net_orange` | Carrier up without IPv4 or default route |
| `net` | `net_down` | `net_red_strong` | Disconnected (no carrier) |
| `net` | `net_off` | `net_off` | Net window forced off |

Presets in [`boards/presets/led-behaviors.toml`](../boards/presets/led-behaviors.toml): `standard`, `cinema`, `stealth`, `night_dim`, `diagnostic` (`linuxbox leds preset <name>`).

---

## 5. Diagnostic & Optical Calibration Commands

```sh
linuxbox leds inspect --host <BOX_IP>          # List genuinely free GPIOs after pinmux + bus pruning
linuxbox leds electrical-probe --host <BOX_IP> # Non-destructive HIGH/LOW -> Hi-Z load scoring
linuxbox leds calibrate --host <BOX_IP> --apply-board
linuxbox leds calibrate --host <BOX_IP> --window net --camera http://<CAM_HOST>:8080/shot.jpg --apply-board
linuxbox leds test-cycle --host <BOX_IP> --delay 1.5 --group all
```
