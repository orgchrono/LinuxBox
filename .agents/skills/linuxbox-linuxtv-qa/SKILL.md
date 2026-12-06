---
name: linuxbox-linuxtv-qa
description: >-
  Runs end-to-end QA against a live LinuxBox device: verifies LinuxTV Kodi GBM, hardware GPU
  rendering, CMA, Widevine L3, 48 kHz OBS ALSA audio, dual-mode IR actions, native Rust daemons, and
  captures live screenshots (`linuxbox screen`) for visual verification over OBS, SSH, and ADB.
---

# LinuxTV / OBS Live QA

Use after an OTA deploy or changes to Kodi, skin, IR, audio, EDID, VPU, or the native daemons. Clear `*_ASKPASS_*` variables first in PowerShell.

## Step 1 - End-to-end suites
```sh
cargo run -p linuxbox-cli -- --config linuxbox.toml test --suite linuxtv  --host <BOX_IP>
cargo run -p linuxbox-cli -- --config linuxbox.toml test --suite services --host <BOX_IP>
cargo run -p linuxbox-cli -- --config linuxbox.toml ir test --host <BOX_IP>
cargo run -p linuxbox-cli -- --config linuxbox.toml dev status --host <BOX_IP>
cargo run -p linuxbox-cli -- --config linuxbox.toml board match --host <BOX_IP>
```
Expect PASS for:
- `session_mode_linuxtv` (`kodi-gbm` running, no `Xorg` underneath)
- `cma_reserved` (`cma=128M`, `>= 131072 kB`)
- `gpu_hw_gbm` (hardware `GL_RENDERER`, no `llvmpipe`/`softpipe`/`swrast`)
- `kodi_jsonrpc_alive` (`pong` on the SSOT JSON-RPC port)
- `widevine_cdm_valid` and `streaming_addons_ready`
- `ir_daemon_running` / `led_daemon_running` with `engine=rust`; `ir_actions_loaded` with `linuxtv` and `pcbox` modes
- `extlinux_boot_menu` (`DEFAULT LinuxTV_Kodi`, `LABEL PCBox_Desktop`)

## Step 2 - Native daemon budget & PCBox checks (SSH + OBS)
```sh
ps -eo pid,rss,args | grep -E 'linuxbox-daemon|linuxbox-perf-hud|linuxbox-cursor|python3'
free -m
```
Expect 100% native Rust daemons (`linuxbox-daemon web-hub|ir-daemon|led-daemon`) at ~1–3 MiB RSS and no `python3 web-hub` process. Native endpoints: `GET /api/telemetry`, `GET /api/perf-hud`, `GET /api/cast`, `GET /clock`, `GET /cast`; unauthenticated state-changing POST routes must return `403`. In `PCBox`: verify single-instance `linuxbox-cursor` + `linuxbox-perf-hud` (`dock` & `window` modes without redraw flicker), `ir-daemon` does not hold `/dev/uinput` event FDs, no `clipit` first-run popup, `adw-gtk3-dark` active, and UDP `:8086` + `/usr/local/bin/input` deliver events cleanly.

## Step 3 - Visual capture (OBS, SSH, ADB)
```sh
cargo run -p linuxbox-cli -- --config linuxbox.toml screen --mode kodi --host <BOX_IP> --out .linuxbox/qa-kodi.png
# modes: auto | kodi | drm | x11 | obs (--obs-url http://127.0.0.1:4455/snapshot.png)
```
Check that `skin.linuxbox` shows the configured language, cards are not clipped in Wall `500`, PCBox is reachable from the power menu, and no error dialogs (`key.requirement`, HDMI warning) appear. Delete temporary PNGs afterwards. For a phone camera aimed at the box use the ADB tunnel in `linuxbox-led-optical-calibration`.

## Step 4 - Audio, EDID, sessions
- With old capture cards such as Blackmagic `BMD HDMI` (`pclk <= 75000 kHz`) `linuxtv-init` selects `720p60`; TVs (`pclk > 75000 kHz`) get `1080p60`.
- HDMI ALSA stays at `48000 Hz`, `channels=1` (2.0), `config=1` (Fixed), `passthrough=false`, `streamsilence=1`, with `pulseaudio` stopped.
- No bloat processes (`modemmanager`, `gpsd`, `geoclue`, `upowerd`, `colord`, `cupsd`, `haveged`); Disney+, Netflix, and YouTube tokens intact.
- Remote check: the mode-switch button must open PCBox and the pointer must move (see `AGENTS.md` IR keymap safety).
