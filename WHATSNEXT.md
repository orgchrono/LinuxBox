# What's Next for LinuxBox

Post-release priorities focused on multi-board expansion, hardware driver parity, visual regression automation, and desktop compositor modernization.

---

## 1. Hardware & Kernel Driver Parity

- **`SSV6051P` Throughput & Power-Save Tuning (`BTV E9`, kernel `6.18.55`)**: Now that `wlan0` initializes and scans cleanly via `25 MHz` non-HS SDIO + `200 ms` `sdio-pwrseq` reset delay, benchmark sustained streaming throughput and wake-on-WLAN stability across routers.
- **Kernel `pwm-gpio` DT Overlay Evaluation**: Evaluate replacing userspace RT GPIO toggling on selected indicator pins with a kernel `pwm-gpio` / hardware PWM overlay where supported by pinmux, while retaining the `125 Hz` root-cgroup `SCHED_FIFO` engine for GPIO-only pins.
- **Cold-Boot U-Boot FIT Polish across Revisions**: Validate `--uboot-fdt` sector backups and header bounds checks across additional BTV E9 PCB revisions.

---

## 2. Multi-Board & Multi-Architecture Rollout

- **Published Board Profiles**: Expand pre-tested SSOT board + IR remote manifests beyond RK3229 (`BTV E9`) to `rk3318`, `h616`, `s905x3`, and `x86_64` HTPC targets using the multi-arch `linuxbox-daemon` matrix (`armv7`, `aarch64`, `x86_64`, `riscv64`).
- **One-Command Board Bring-Up Report**: Streamline `linuxbox board probe` + `linuxbox leds calibrate --camera` + `linuxbox ir` capture flows for community hardware contributions.

---

## 3. UI/UX, Visual QA & Desktop Modernization

- **Automated OBS Golden Screenshot Regression Suite**: Integrate `linuxbox screen --mode obs` captures (`Home`, `Disney+`, `Netflix Guided QR`, `Addon Settings`, `Perf HUD`) into hardware-in-the-loop visual diff checks.
- **PCBox Wayland Compositor Evaluation**: Benchmark lightweight DRM/Wayland compositors (`cage` / `labwc`) with `wayvnc` against `E16` + `x11vnc` to unify KMS/DRM handoff with `kodi-gbm` (`LinuxTV`), cutting mode-switch latency further.
- **Standalone Mobile Companion Client (`linuxbox://pair`)**: Package a thin native Flutter/Kotlin/Swift client consuming the mDNS `_linuxbox-input._udp` / ADB `linuxbox:input` / VNC `:5900` / Kodi `:8085` endpoints already live on the box.
- **Extended Native Diagnostics**: Continue migrating remaining setup/bridge glue into [`linuxbox-daemon`](crates/linuxbox-daemon/) while keeping the Kodi Python router strictly thin.
