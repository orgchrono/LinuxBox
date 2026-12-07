# LinuxBox LED Hardware, Mixing, Runtime Interactivity & Live Optical Calibration

> Language: **English** · [README](../README.md) · [BTV E9 Hardware](hardware-btv-e9.md) · [Bench Debugging](HARDWARE-DEBUG.md)

This document details the complete **LinuxBox** front-panel LED engineering stack: physical PCB topologies, GPIO constraints across TV box constructions, secondary color mixing physics, native `125 Hz` real-time PWM control, the runtime interactive state machine (`mali_flag`, `semaphore`, `candle`, `xmas`, LinuxTV playback spectrum, IR feedback pulse, network TX/RX, thermal protection), and the live camera capture & optical calibration pipeline using **Android IP Webcam** or **e2eSoft iVCam**.

---

## 1. Physical LED Topologies & TV Box Constructions

Low-cost ARM TV boxes wire front-panel LEDs using four main electrical topologies behind frosted or translucent acrylic diffuser windows (`POWER`, `NET`, and occasionally an unpopulated/bleed `IR` window):

| Construction Topology | Physical Wiring | Linux/GPIO Behavior | Example Boards |
| :--- | :--- | :--- | :--- |
| **Dual Independent Anode (Common Cathode)** | Two separate LED dies (typically Red + Green, or Blue + Red) sharing ground with individual series resistors (`150 Ω–1 kΩ`) | Each GPIO switches HIGH (`3.3 V`) independently; setting both HIGH blends Green + Red inside one package | **BTV E9 / R29 (`XT-MX5_V01`)** (`POWER` and `NET` dual-color LEDs) |
| **Dual Common-Anode (Active-Low)** | LED anodes tied to `3.3 V`, cathodes pulled down by SoC open-drain/push-pull GPIOs | `active_low = true`: `low` turns LED ON, `high` or `hiz` turns LED OFF | **MXQ Pro / R329Q / Amlogic S905X3** variants |
| **Anti-Parallel 2-Pin Bi-Color** | Two LEDs wired in reverse polarity (`Pin A -> Pin B` for Green, `Pin B -> Pin A` for Red) | True tri-state drive: `(A=high, B=low)` = Green, `(A=low, B=high)` = Red, `(A=low, B=low)` or `(hiz, hiz)` = Off; fast alternating drive creates mixed Amber/Lime | Some single-pair SBCs and compact Dongle TV boxes |
| **GMAC/EPHY Hardware-Coupled `NET` LED** | EPHY `LINK/ACT` pins (`LED0/LED1`) driven directly by Ethernet PHY silicon (`ethernet@30200000`) or muxed over SoC pins | Stays lit or flashes solid Green/Amber on cold boot in U-Boot even before Linux `gpio-leds` or `led-daemon` starts | **RK322x / RK3229** U-Boot `rk322x-box` |

### Acrylic Diffuser & Light-Pipe Cross-Bleed

On **BTV E9 (`XT-MX5_V01`)**, two physical optical artifacts were measured by camera sweep:
1. **`POWER` Green -> `NET` & `IR` Bleed**: Running `power_ok` (`gpiochip3:21`) at 100% DC floods the shared translucent acrylic bezel, making `NET` appear faintly green even when `NET` GPIOs are `low`. Capping `power_ok` at `default_duty = 35%` (`high@35`) matches the luminous intensity of the `8 mA` `NET` window (`default_duty = 25%`) and preserves pure dark-red states in `NET`.
2. **`GPIO0_A1` Pull-Up Residual Leak**: Putting `power_standby` (`gpiochip0:1`) in `hiz` leaves an internal ~`50 kΩ` pull-up connected (~`2%` current), producing a near-invisible glow in bright rooms. Setting `off_state = "low"` zeroes standby red during green online mode, while `red_weak` explicitly drives `high@18` PWM for clear nighttime standby visibility.
3. **Cold-Boot U-Boot `NET` LED Suppression (`linuxbox patch-dtb --uboot-fdt`)**: Armbian's `u-boot` FIT `fdt-1` initializes `ethernet@30200000` before kernel handoff, lighting the hardware `NET` LED during cold boot. Setting `status = "disabled"` **strictly inside U-Boot FIT `fdt-1`** (never inside Linux's `/boot/rk322x-box.dtb`) keeps `NET` dark until OpenRC `networkmanager` brings up a real Ethernet/Wi-Fi link.

---

## 2. BTV E9 (`XT-MX5_V01`) Pinout & Critical Hardware Guardrails

### Verified Active LED Pins (`boards/btv-e9-xt-mx5.toml`)

Confirmed across a full optical sweep of all 71 safe unclaimed GPIOs:

| Semantic Role | Kernel Label (`gpio-leds`) | Linux GPIO Line | SoC Pad | Pad Strength / Notes |
| :--- | :--- | :--- | :--- | :--- |
| `power_ok` | `btv:green:power` | `gpiochip3:21` | `GPIO3_C5` | `4 mA`; Green channel of `POWER` (capped `35%` PWM) |
| `power_standby` | `btv:red:standby` | `gpiochip0:1` | `GPIO0_A1` | Internal pull-up; Red channel of `POWER` (`18%` standby / `100%` strong) |
| `net_link` | `btv:green:net` | `gpiochip2:8` | `GPIO2_B0` | `8 mA`; Green channel of `NET` (capped `25%` PWM to balance `POWER`) |
| `net_err` | `btv:red:net` | `gpiochip2:14` | `GPIO2_B6` | `8 mA`; Red channel of `NET` (Link Down Red / mixes Lime & Orange) |

Other DT/stock Android pins (`gpiochip0:0`, `gpiochip0:17`, `gpiochip0:25`, `gpiochip1:7`, `gpiochip2:9`) produced **zero optical change** on `XT-MX5_V01` PCBs (`IR` window has no dedicated LED; it only catches diffuse acrylic scatter).

### Forbidden Pins & SoC Guardrails

Before `GpioClient` opens or probes any pin (`crates/linuxbox-daemon/src/led_gpio.rs`), four independent safety filters run automatically (`RK3229` / `RK322X` rules apply whenever `detect_board_soc()` reports RK322x; non-RK322x boards enforce their board TOML `[[protected_gpios]]` plus live `/sys/kernel/debug/pinctrl/*/pinmux-pins` checks):

1. **`[[protected_gpios]]` (SSOT board contract)**:
   - `gpiochip1:3` (`spk-en-gpio` audio amplifier enable)
   - `gpiochip1:11` (`rockchip-ir-receiver`)
   - `gpiochip1:17` (`mmc cd-gpios` SD card detect)
   - `gpiochip2:11` (`vdd-hdmi-phy-regulator` HDMI PHY power, active-low — toggling blackscreens HDMI)
   - `gpiochip2:26` (`sdio-pwrseq reset-gpios` Wi-Fi SSV6051P reset)
   - `gpiochip3:20` & `gpiochip3:22` (`vcc-host-regulator` / `vcc-otg-regulator` USB 5 V switches)
   - `gpiochip3:25` (`reset-key` physical Maskrom/Recovery button)
2. **`RK322X_CRITICAL_BUS_PINS`**:
   - SDMMC `gpiochip1:16..21`
   - eMMC `gpiochip1:22..31` and `gpiochip2:7` (toggling crashes rootfs I/O)
   - UART2 debug console `gpiochip1:10..11`
3. **`gpiochip2:0..6`**: Input-only `8 mA` pads physically adjacent to eMMC/NAND tracks — **never** pulsed in `--all-free` electrical sweeps.
4. **Live Pinmux Unclaimed Gate**: Any pin whose `mux_owner != (MUX UNCLAIMED)` in `/sys/kernel/debug/pinctrl/pinctrl-rockchip-pinctrl/pinmux-pins` (I2S audio, HDMI I2C/CEC/HPD, hardware PWM1/PWM2, SPDIF) is pruned before sweeps.

### RK3229 `SWPORTA_DDR` Hi-Z Latch Rule

Closing `/dev/gpiochip*` in Linux `gpiolib` **does not** automatically restore `SWPORTA_DDR` to input mode on Rockchip RK322x controllers; leaving an output latch HIGH can bias adjacent multi-LED rails during optical sweeps. Therefore every probe or sweep transitions **`low -> high -> hiz`** (requesting `GPIOHANDLE_REQUEST_INPUT` briefly before closing the handle) or sets `"hiz_others": true` in `--gpio-rpc`.

---

## 3. Secondary Color Mixing Physics, 125 Hz PWM & Gamma 2.0 Dimmer

### Native Real-Time Software PWM (`PwmEngine`)

LinuxBox consolidates LED control inside the static-musl `linuxbox-daemon led-daemon`:
- **Kernel Driver Unbind**: On startup (`release_kernel_gpio_leds()`), unbinds `leds-gpio` / `gpio-leds` from sysfs so userspace owns `/dev/gpiochip*` cleanly without pin contention (verified live by `self-test` check `leds::led_daemon_running`).
- **Pre-Opened Line FDs**: `GpioClient` opens persistent `GPIOHANDLE_REQUEST_OUTPUT` FDs once per pin transition — zero heap allocation or `open()`/`close()` syscalls inside the PWM loop.
- **Zero-CPU Static Resting State**: When no pin has `duty: Some(1..=99)` (`active_pwm.is_empty()`), `PwmEngine` sleeps on a `Condvar` consuming **0.0% CPU**.
- **125 Hz `SCHED_FIFO` Carrier**: When one or more pins require PWM (`high@duty`), the worker elevates to `SCHED_FIFO` priority `20` (`8.0 ms` period, `8 ms / 100 = 80 us` resolution per step) using pure `clock_nanosleep` (`TIMER_ABSTIME`), eliminating camera banding and visible flicker.

### Secondary Color Mixing (`led_targets_core.rs` + `led_effects_core.rs`)

Because `POWER` and `NET` each combine Green + Red LED dies in a single diffuser cavity, intermediate colors emerge via additive PWM ratio mixing:

| Visual Color | Window | Green Pin Duty | Red Pin Duty | Semantic Meaning (`standard` / Default) |
| :--- | :--- | :--- | :--- | :--- |
| **Pure Emerald Green** | `POWER` (`green`) | `35%` | `0%` (`low`) | Booting / Playing in LinuxTV / Online |
| **Crisp Lime** | `POWER` (`lime`) | `35%` | `45%` | Active Kodi Menu / PCBox Desktop Busy |
| **Mali Gold / Yellow** | `POWER` (`yellow`) | `25%` | `100%` (`high`) | LinuxTV Paused or Buffering / Mali Flag Mid-Stop |
| **Amber Orange** | `POWER` (`orange`) | `12%` | `100%` (`high`) | Idle ScreenSaver / High-Temp Warning / Degraded Net |
| **Soft Standby Red** | `POWER` (`red_weak`) | `0%` | `18%` | Low-glare Standby (`< 5 mW` acrylic glow) |
| **Strong Crimson Red** | `POWER` (`red_strong`) | `0%` | `100%` (`high`) | Shutdown / Over-temp Alert (`>= 92°C`) |
| **Net Emerald / Wi-Fi Lime** | `NET` | `25%` (`eth`) / `18%` (`wifi`) | `0%` (`eth`) / `55%` (`wifi`) | Ethernet Link OK vs Wi-Fi Connected (`blink:` on TX/RX > 1 KB) |
| **Net Degraded / Down** | `NET` | `4%` / `0%` | `60%` / `100%` | Carrier w/o IP or Route (Orange) vs No Carrier (Red) |

### Perceptual Gamma 2.0 Global Dimmer (`intensity_pct` / `standby_intensity_pct`)

Human luminance perception follows roughly a square-root curve, so linear duty reduction keeps LEDs nearly as bright at 40% as at 100%. Both active dimming (`intensity_pct`, `5..=100%`) and dedicated standby dimming (`standby_intensity_pct`, `5..=100%`) apply quadratic Gamma 2.0 scaling (`round(base_duty * (pct / 100)^2)`):

| Dimmer Setting (`pct`) | Multiplier `(pct/100)^2` | `power_ok` (`base = 35%`) | `net_link` (`base = 25%`) | `red_weak` (`base = 18%`) |
| :---: | :---: | :---: | :---: | :---: |
| **`100%`** | `1.000` | `35%` | `25%` | `18%` |
| **`70%`** | `0.490` | `17%` | `12%` | `9%` |
| **`40%`** | `0.160` | `6%` | `4%` | `3%` |
| **`20%`** | `0.040` | `1%` | `1%` | `1%` |

### Visual Effects (`mali_flag`, `semaphore`, `candle`, `xmas`)

Configured declaratively in `catalog/defaults.toml` (`[leds.effects.*]`) -> `/etc/linuxbox/leds.conf` (`effect`, `effect_speed = slow | normal | fast`, and `[effect.<name>]`), controlled natively via `linuxbox-control --tab leds` (zero browser overhead), E16 menu, or Web Hub `/leds`:
- `solid`: Calibrated static state with 0% PWM overhead when no duty scaling applies.
- `breathe`: Smooth quadratic-contrast raised-cosine pulse (`12%..100%` amplitude, ~`3.5 s` normal cycle) applied symmetrically across `POWER`, `NET`, and optional `IR`.
- `heartbeat`: Bi-phasic Gaussian double pulse (`exp` twin peaks) applied symmetrically across `POWER`, `NET`, and `IR`.
- `dual_wave`: Out-of-phase crossfade between `POWER`, `NET`, and `IR` windows (floored at `30%` duty so no window goes dark; also drives boot/OTA transitions).
- `warm_shift`: Smooth 4-anchor RG cycle (`green -> lime -> orange -> red_strong`) mirrored with phase offset across `POWER` and `NET` (and variable intensity on single-channel `IR`).
- `candle` *(Candle Light)*: Counter-phased multi-harmonic flame moving **strictly between Golden Yellow (`25%/11%` Green + `100%/90%` Red) and Intense Crimson Red (`0%` Green + `100%` Red)** across both `POWER` and `NET`, plus variable intensity on `IR` — never exposing pure green or lime.
- **`mali_flag` *(Static Mali Flag)***: Holds **`POWER` = Emerald Green**, **`NET` = Golden Amber-Yellow (`net_yellow`: `11%` Green + `90%` Red)**, and optional 3rd **`ir_led` = Red (`100%`)** on 3-LED boards (note: BTV E9 physically has 2 optical LED windows — `POWER` and `NET` — while its IR window houses an unlit TSOP receiver).
- **`semaphore` *(Tricolor Wave, legacy aliases `mali` / `tricolor_wave` / `semaphor`)***: Glides **both `POWER` and `NET` windows** through **Emerald Green (`max_g, 0`) -> Golden Yellow -> Ruby Red (`0, 100`) -> Golden Yellow -> Emerald Green** with a `120°` phase offset between windows (~`5.2 s` period at `normal` speed), scaled cleanly by Gamma 2.0 `intensity_pct` while honoring thermal warnings, standby, night mode, and protected GPIOs.
- **`xmas` *(Xmas / Natal Alternation, legacy aliases `natal` / `christmas`)***: Crisp `step_cycle` (no breathe fade, no blackout) snapping cleanly through vibrant `green`, `red_strong`, `yellow`, `orange`, and `lime` in opposite phase across `POWER` and `NET` (and alternating `red_strong` / `red_weak` on single-channel `IR`).

---

## 4. Runtime Lifecycle & Interactivity Pipeline

### Boot-to-Shutdown Lifecycle

```mermaid
flowchart LR
    UB["U-Boot FIT fdt-1<br/>EPHY muted"] --> LE["OpenRC sysinit: leds-early<br/>power=booting, net=off"]
    LE --> BP["OpenRC boot: box-performance<br/>starts led-daemon + web-hub :8080"]
    BP --> BR["OpenRC default: boot-ready<br/>power=online, live net_live"]
    BR --> RT{"Runtime State"}
    RT -- "Kodi GBM Playing / Paused / Idle" --> LT["Green / Yellow / Orange<br/>140 ms Gold IR Pulse"]
    RT -- "PCBox Eth / Wi-Fi" --> PC["Green/Lime Online + TX/RX Blink<br/>140 ms Gold IR Pulse"]
    RT -- "Animated effect (e.g. semaphore, candle, christmas)" --> FX["25 Hz Smooth Effect Loop"]
    RT -- "OTA / Mode Transition" --> OTA["Dual-Wave Loading Crossfade"]
    RT -- "SoC Temp >= 92 C" --> TH["Emergency blink:red_strong<br/>Clears <= 85 C"]
    RT -- "IR 1-tap Power" --> SB["Standby: red_weak @ standby_pct"]
    SB -- "IR Wake" --> RT
    RT -- "IR 3-tap Power / Halt" --> SD["Shutdown: red_strong -> poweroff"]
```

### Runtime Interactivity Sources

`led-daemon` evaluates `/run/linuxbox_power_state`, `/etc/linuxbox/leds.conf` (instant `SIGHUP` hot-reload), `/sys/class/net/*` + `/proc/net/route`, `/sys/class/thermal/thermal_zone0/temp`, `/tmp/linuxbox-kodi-ipc/activity`, `/run/linuxbox-loading`, `/tmp/linuxbox-splash.pid`, and `/run/linuxbox-ir-pulse`:
1. **Why Yellow/Green/Red Can Appear After OTA or Boot**: During OTA (`apply_ota.sh`) and mode switches, `/run/linuxbox-loading` triggers `activity == "boot"` (`apply_loading_dual_pulse()`). Once LinuxTV finishes loading, `service.linuxbox.accounts` updates `/tmp/linuxbox-kodi-ipc/activity` dynamically (`playing -> green`, `paused/loading -> yellow`, `idle -> orange`, default menu -> `lime`) while `NET` tracks `eth0` (`net_green`) vs `wlan0` (`net_lime`) vs `degraded` (`net_orange`) vs `down` (`net_red_strong`). Enabling **`mali_flag`** holds static Mali colors, **`semaphore`** runs the coordinated tricolor wave, **`candle`** flickers red-orange-yellow across windows, and **`xmas`** snaps contrasting green/red/yellow/orange/lime steps across `POWER` and `NET`.
2. **IR Remote Press Feedback Pulse**: Pressing any active non-standby key in `ir-daemon` (`ir_dispatch.rs`) throttles (`>= 120 ms`), writes `/run/linuxbox-ir-pulse` in tmpfs `/run`, and wakes `led-daemon` immediately via `SIGHUP`, injecting a crisp `140 ms` confirmation accent (plus `LedGroup::Ir` / `ir_led` pulse on boards with a populated IR window LED) via `apply_ir_ack_pulse()` without eMMC writes or UI distraction.
3. **Zero-Browser Native Controls + Web Hub `/leds`**: On PCBox desktop, the **`Hardware LEDs`** menu opens **`linuxbox-control --tab leds`** natively over GTK3 (zero Chromium/Firefox memory overhead), while remote mobile/PC browsers can still use Web Hub `/leds` (`assets/web/leds.html` & `leds.js`) with live front-panel spheres, SoC thermal/network telemetry, Quick Palettes (`Mali Flag`, `Semaphore`, `Christmas`, `Candle`, `Emerald`, `Neon Lime`, `Amber Nixie`, `Night Ruby`, `Soft Cinema`, `Stealth`), Gamma 2.0 sliders, and CSRF-protected `POST /api/leds`.

---

## 5. Live Camera Capture & Optical Calibration Mechanism (`IP Webcam` & `e2eSoft iVCam`)

Instead of guessing resistor polarities or inverted pins from stock Android blobs, LinuxBox automates hardware verification through **`linuxbox leds calibrate`** (`crates/linuxbox-cli/src/led_vision/`).

### End-to-End Capture & Synthesis Pipeline

```text
Host CLI (led_vision)                       TV Box (led-ctl --gpio-rpc)        Phone Camera
─────────────────────                       ─────────────────────────────        ────────────
1. Pre-auth sudo (never leaks into stdin) ──► /dev/gpiochip* exclusive handles
2. Set candidates -> hiz; capture DARK ref ◄─────────────────────────────────── HTTP JPEG/PNG /shot.jpg
3. Drive each safe pin low -> high -> hiz ──► 450 ms optical settle ──────────► Capture SAMPLE frame
4. Compute Euclidean RGB delta map vs DARK -> locate hotspot ROI & crop halo
5. Measure HSV hue/sat/value (detects blown-out bright white cores via halo ring)
6. Enumerate tri-state pairs (<= 3^2) + mixed combos -> synthesize [[led_states]]
7. Export JSON -> --apply-board updates boards/<id>.toml & stages /etc/linuxbox/leds.conf
```

### Setting Up Android **IP Webcam** (Recommended Native HTTP)

1. Install **IP Webcam** on Android, position the phone rigidly in a dim room facing the box's `POWER`, `NET`, and `IR` windows (`30–50 cm`, screen off), tap **Start server** (default port `8080`).
2. **Lock manual exposure, white balance, and focus** inside IP Webcam's web UI (`Video preferences`) so bright green/red LEDs do not shift auto-exposure or tint white balance.
3. Choose transport:
   - **Wi-Fi (Quick Setup)**:
     ```sh
     linuxbox leds calibrate --config linuxbox.toml --host <BOX_IP> --window all --camera http://<PHONE_IP>:8080/shot.jpg --settle-ms 450 --out .linuxbox/calib.json
     ```
   - **USB ADB Tunnel (Zero Wi-Fi Drops, Zero Jitter)**:
     ```sh
     adb devices
     adb forward tcp:8081 tcp:8080
     linuxbox leds calibrate --config linuxbox.toml --host <BOX_IP> --window all --camera http://127.0.0.1:8081/shot.jpg --settle-ms 450 --out .linuxbox/calib.json
     adb forward --remove tcp:8081
     ```

### Setting Up **e2eSoft iVCam** (iOS or Android over USB / Wi-Fi)

1. Install **iVCam** on your phone (iOS App Store or Google Play) and **iVCam Client** on the host workstation (`Windows`), connecting via USB cable or LAN Wi-Fi; lock exposure/focus in the phone app.
2. Because iVCam exposes a UVC/DirectShow virtual webcam device rather than an HTTP server, expose a lightweight local snapshot bridge (`ffmpeg` + tiny loopback HTTP server or `ffmpeg -f dshow -i video="e2eSoft iVCam" -vframes 1` served at `http://127.0.0.1:<PORT>/shot.png` / `/video` MJPEG). `http_cam.rs` natively decodes single-shot `JPEG`/`PNG`, `Transfer-Encoding: chunked`, and `multipart/x-mixed-replace` MJPEG streams.
3. Run the same calibration workflow pointing at the local bridge and write back verified presets into `boards/<id>.toml`:
   ```sh
   linuxbox leds calibrate --config linuxbox.toml --host <BOX_IP> --window net --pins gpiochip2:8,gpiochip2:14 --camera http://127.0.0.1:8081/shot.png --settle-ms 450 --out .linuxbox/net-calib.json --apply-board
   ```

### Live Verification Gate (`linuxbox test --suite leds`)

Every deploy runs 4 non-destructive hardware assertions on the box (`crates/linuxbox-daemon/src/self_test/leds.rs`):
- `leds::led_daemon_running`: Confirms native `linuxbox-daemon led-daemon` PID active and kernel `gpio-leds` unbound.
- `leds::protected_gpios_untouched`: Confirms zero protected GPIO leaks in `/etc/linuxbox/leds.conf`.
- `leds::pinmux_pruning_available`: Audits `pinmux-pins` and confirms known candidates (`9`) + pruned mux owners (`31`) have zero leaked active pins.
- `leds::electrical_readback`: Drives all 14 board `[[led_states]]` on `gpiochip*` handles and validates real hardware pin voltage/duty state matches SSOT specifications before restoring the active state.
