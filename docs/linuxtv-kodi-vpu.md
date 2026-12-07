# LinuxTV (Kodi 21 Omega GBM), Hardware VPU & EDID Display Guide

> Language: **English** · [Português (Brasil)](i18n/pt-BR/README.md) · [Español](i18n/es/README.md) · [Blueprint](ABOUT.md)

**LinuxTV** is LinuxBox's primary 10-foot full-screen media center mode powered by **Kodi 21 Omega (DRM/GBM)** running natively on mainline Rockchip RK322x drivers. In **`LinuxBox`**, **LinuxTV** is the default boot session (`DEFAULT LinuxTV_Kodi`) sharing the same single-rootfs eMMC install with **PCBox (`Nura OS E16 + Native Control + C11 HUD`)**, switching on demand in ~3 seconds (`mode-switch pcbox` / `linuxtv`, Kodi Home/Power menu, or IR `KEY_F6` / `KEY_TV`).
Also includes the unified graphical **SSOT Performance HUD** (`/run/linuxbox-perf-hud-{0,1}.png`, `540x448` 4-bit indexed PNG sharing the same SSOT telemetry and `/etc/linuxbox/theme.json` dark-mode palette — `cyberdark`, `oled-obsidian`, `midnight-amber`, `nord-slate` — as PCBox `linuxbox-perf-hud`, auto-anchored bottom-right on Home/menus and top-right during fullscreen playback), `Shorts`/`Ao vivo`/section-icon card layouts without nested frames, repetitive `DefaultFolder.png`/`Go back...`/empty placeholder card suppression across all streaming providers (`filelists.showparentdiritems = false`), and a bounded `24 MiB` `/tmp/linuxbox-kodi-ramcache` (`archive_cache` + allowlisted ephemeral cache DBs in `zram0`-backed tmpfs, never touching user logins/tokens/history DBs) for sub-second Back navigation.

---

## 1. Extracting Maximum VPU + GPU + CPU Performance (Zero-Freeze Fallback)

The RK3229 SoC (quad-core Cortex-A7 up to `1.2 GHz`, `1024 MB` DDR3, Mali-400 MP2 GPU) exposes four V4L2 media nodes alongside DRM/KMS:

| Kernel Device / Path | Hardware Engine | Role in LinuxTV |
| :--- | :--- | :--- |
| `/dev/video0` | `rockchip-rga` | 2D scaling, rotation & pixel format conversion |
| `/dev/video1` | `rkvdec` | Hardware stateless V4L2-Request decoder (H.264 / HEVC / VP9 1080p) |
| `/dev/video2` | `rk3399-vpu-enc` | VPU hardware encoder node |
| `/dev/video3` | `rk3399-vpu-dec` | VPU stateless decoder (H.264 / MPEG-2 / VP8) |
| `/sys/class/devfreq/20000000.gpu` | ARM Mali-400 MP2 (Lima) | `200 / 300 / 400 / 500 MHz` UI & video composition (`simple_ondemand`, `50 ms` polling) |
| `/sys/devices/system/cpu/cpufreq/policy0` | Cortex-A7 MP4 | `600 / 816 / 1008 / 1200 MHz` (`schedutil` with automatic `ondemand` fallback + multi-threaded CPU decode fallback) |

All tuning parameters live in `[performance]` inside `boards/<board>.toml` and flow through `/etc/linuxbox/runtime.env`:

1. **Isolated FFmpeg V4L2-Request (`rkvdec` + `hantro`)**:
   - [`builder/build-ffmpeg-v4l2request.sh`](../builder/build-ffmpeg-v4l2request.sh) builds `FFmpeg 6.0.1` with LibreELEC 12.2 `v4l2-request` and `v4l2-drmprime` patches into `/usr/local/lib/linuxbox-ffmpeg-v4l2request`.
   - [`start-linuxtv`](../assets/usr-local-bin/start-linuxtv) injects `LD_LIBRARY_PATH` and `LD_PRELOAD` (`/usr/local/lib/liblinuxbox-wvcompat.so` `fcntl64` shim) **strictly for the Kodi GBM process**, leaving PCBox desktop apps clean.
   - Kodi enables `videoplayer.useprimedecoder = true`, `videoplayer.useprimedecoderforhw = true`, and `videoplayer.useprimerenderer = 0` (Direct-to-Plane DRMPRIME). Unsupported codec profiles or Widevine L3 encrypted tracks fall back seamlessly to Cortex-A7 multi-threaded software decoding without stalling playback.
2. **Mali-400 GPU `500 MHz` Burst (`simple_ondemand` + `50 ms` polling)**:
   - Setting `LINUXBOX_GPU_POLLING_MS=50` lets `simple_ondemand` scale rapidly during skin animations and video OSD overlays without locking 500 MHz needlessly at idle.
3. **CPU Governor & Real-Time I/O Scheduling**:
   - `start-linuxtv` boosts CPU briefly during Kodi cold boot before restoring `LINUXBOX_CPU_GOVERNOR` (`schedutil`, falling back cleanly to `ondemand` with `up_threshold=55`, `sampling_down_factor=2`), launching Kodi wrapped in `ionice -c 2 -n 0 nice -n -5`.
4. **24 MiB Streaming Read-Ahead Cache (`advancedsettings.xml`)**:
   - `build_advanced_settings_xml()` in [`linuxtv_xml_core.rs`](../crates/linuxbox-daemon/src/linuxtv_xml_core.rs) reads `LINUXBOX_KODI_CACHE_MB` (default `24` MiB = `25165824` bytes, `readfactor=4.0`, `chunksize=131072`, `imageres=360`, `fanartres=540`) while `/extlinux/extlinux.conf` enforces `cma=128M` contiguous DMA memory.

---

## 2. Smart EDID Display Pipeline (`1080p60` TV vs. `720p60` OBS / Blackmagic)

Legacy HDMI capture cards such as older **Blackmagic `BMD HDMI`** (`PNP ID = HXA`) advertise `1920x1080` EDID entries capped at `74250 kHz` DTD pixel clock (only `1080i` / `1080p30`, **no `1080p60` DTD**), yielding a black signal in OBS if driven at `1080p60`, whereas modern TVs (`148500 kHz+`) support native `1080p60`.

[`linuxtv-init`](../assets/usr-local-bin/linuxtv-init) selects the safe mode automatically at every launch via `_select_kodi_screenmode()`:

| Connected Sink / Override (`LINUXBOX_HDMI_MODE`) | Selected Kodi `videoscreen.screenmode` | Result |
| :--- | :--- | :--- |
| `auto` + TV EDID (`max_dtd_pclk_khz > LINUXBOX_LEGACY_CAPTURE_MAX_PCLK_KHZ` and `1920x1080` in DRM modes) | `0192001080060.00000pstd` (`1920x1080 @ 60 Hz`) | Full native `1080p60` output on Smart TVs |
| `auto` + Legacy capture card (`mfg == HXA`, `"BMD"`/`"BLACKMAGIC"` monitor name, or `0 < pclk <= 75000 kHz`) | `0128000720060.00000pstd` (`1280x720 @ 60 Hz`) | Crystal-clear `720p60` capture in OBS |
| `LINUXBOX_HDMI_MODE="1080p30"` | `0192001080030.00000pstd` (`1920x1080 @ 30 Hz`) | Full HD 30 fps on BMD HDMI capture |
| `LINUXBOX_HDMI_MODE="1080p60"` / `"720p60"` | Forced `1080p60` / `720p60` | Manual pin via `/etc/linuxbox/runtime.env` |

`/extlinux/extlinux.conf` also sets early-boot kernel HDMI to `video=HDMI-A-1:1280x720@60e` so OBS captures early boot cleanly before Kodi promotes to `1080p60` on TVs.

---

## 3. 48 kHz ALSA HDMI Audio Invariant (OBS + TVs)

In LinuxTV mode, `pulseaudio` interferes with direct IEC958/I2S HDMI PCM capture. [`start-linuxtv`](../assets/usr-local-bin/start-linuxtv) and [`linuxtv-init`](../assets/usr-local-bin/linuxtv-init) stop `pulseaudio` (`pulseaudio --kill` + `pkill -x pulseaudio`), launch `kodi-gbm --audio-backend=alsa`, and lock SSOT `[audio]` settings:
- `audiooutput.audiodevice` = `LINUXBOX_ALSA_HDMI_DEVICE` (`ALSA:default|Default (HDMI 100c0000.i2s0-i2s-hifi i2s-hifi-0)`)
- `audiooutput.samplerate` = `LINUXBOX_AUDIO_SAMPLE_RATE` (`48000`)
- `audiooutput.channels = 1` (2.0), `audiooutput.config = 1` (Fixed), `audiooutput.passthrough = false`, `audiooutput.streamsilence = 1`, `audiooutput.guisoundmode = 1`

---

## 4. `skin.linuxbox`, NotifyAll Instant Menus, Playback Continuity & YouTube Livre

`sync_linuxbox_skin()` in `linuxbox-daemon` builds `skin.linuxbox` atop `skin.estuary` with zero hardcoded text:
- **Localized `.po` catalogs**: merges `#32001..#32104` idempotently into `language/resource.language.{en_gb,pt_br,es_es}/strings.po`, generated from `i18n/*.toml` (`crates/linuxbox-i18n`) and mapped automatically from `LINUXBOX_LOCALE` (`en_US.UTF-8`, `en_GB.UTF-8`, `pt_BR.UTF-8`, `es_ES.UTF-8`).
- **Event-driven `NotifyAll` command bus (zero invoker eviction)**: Kodi 21 retains a single global reusable Python invoker (`reuselanguageinvoker=true`). Skin `<onclick>NotifyAll(linuxbox,cmd:...)</onclick>` buttons and IR `JSONRPC.NotifyAll` events dispatch directly into the resident `service.linuxbox.accounts` worker queue, avoiding ~6.5 s script cold-starts and preventing eviction of Disney+'s warm Python invoker.
- **SlyGuy & YouTube Livre startup optimizations**: idempotent performance patches in `linuxtv-init` defer SlyGuy `pycaption` import until subtitle conversion and bound Disney+ `update_resume()` telemetry to `timeout=5, attempts=1` so slow telemetry calls never stall next-episode transitions; `ytfree_cmd.rs` parallelizes `trending` InnerTube calls and caches feeds for `180 s`.
- **Home hubs & PCBox entrypoints**: dedicated **Disney+**, **Netflix** (automatic Wall `500` viewmode + folder sandbox bypass), **YouTube** (**YouTube Livre** with crisp 256×256 icon, **YouTube Google Account**, **Setup / Connect YouTube**), **Favorites**, **Accounts**, **Files & USB**, and **PCBox (Desktop)** entries in both Home (`Open PCBox`) and Power Menu (`DialogButtonMenu.xml` — including **Accounts & QR**, `$LOCALIZE[32097]` **IR Remote Mapping**, `$LOCALIZE[32098]` **Developer Mode**, **Display Filter**, and **Performance HUD**). Wall view (`500`) renders logo-only tiles on brand hubs (`_=brands`) and clean title+artwork tiles on content collections (`_=set`).
- **Deterministic Playback Continuity (`playback_prompt.py` + `playback_tracks.py` + `playback_markers_core.rs`)**: intercepts SlyGuy `skips` and `UpNext` markers to present non-intrusive bottom-right `[OK]` pills (**Skip Intro**, **Skip Credits**, **Next Episode**), prevents DASH multi-period clock-overrun EOF freezes (`cur >= total + 3` or stall guard), and preserves the user's chosen audio language across sequential episodes while upgrading forced subtitles cleanly.
- **Dynamic Deterministic 1-to-1 IR Mapper & Developer Mode in Kodi (`service.linuxbox.accounts`)**: launch from the Power Menu (`DialogButtonMenu.xml`) to select any assignable function (`global` / `linuxtv` / `pcbox`), press **1 physical remote button** within `10s` (`LIRC_MODE_SCANCODE`), enforce strict 1-to-1 assignments while protecting D-Pad/OK/Back/Backspace navigation keys, and hot-reload `/etc/linuxbox/ir-overrides.json` without restarting Kodi (`kodi.log` & `<NumericInput>` BackSpace fixed).
- **3-track Kodi Account Router (`service.linuxbox.accounts` + Headless `/api/accounts`)**:
  - **Track 1 — Google / YouTube (`#google`)**: [`account-hub`](../assets/usr-local-bin/account-hub) exposes a 4-state diagnostic (`api_missing`, `partial`, `ready_for_oauth`, `connected`) reading `settings.xml`, `api_keys.json`, and `access_manager.json`. Intercepts `key.requirement` / `ytaddon.page.link/keys` dialogs and guides users to supply `client_secret_*.json` (`api_keys.json` / CLI / `/api/accounts`), Data API v3 validation, and OAuth `Passo 1/N`.
  - **Zero-API-key YouTube Free (`plugin.video.linuxbox.ytfree`)**: browse feeds (`Trending`, `Music`, `Gaming`, `News`, `Sports`), search via YouTube InnerTube without API keys, and save local search history/favorites.
  - **Track 2 — Streaming Subscriptions**: offline ISO/IEC 18004 QR overlays via `LinuxBoxQR.{Image,Url,Code,Heading,Hint,Kind}`, `~/.config/linuxbox/accounts.json` (`0600`), read-only email discovery (`discover_existing_emails()`), Netflix `NFAuthenticationKey.key` import (`0600`), and JSON-RPC `:8085` remote typing.
  - **Track 3 — Free Live TV**: Pluto TV, Samsung TV Plus, and Plex Live grouped cleanly alongside YouTube Livre.
- **Token safety**: add-on sync and `linuxbox deploy` never erase Disney+ (`script.module.slyguy/settings.db` `userdata_*`), Netflix (`nf_*.sqlite3`), or YouTube (`access_manager.json` / `api_keys.json`) sessions.

---

## 5. Widevine L3 & Visual/Automated QA

[`linuxtv-setup`](../assets/usr-local-bin/linuxtv-setup) reads `/etc/linuxbox/sources.json`, compiles `/usr/local/lib/liblinuxbox-wvcompat.so` (`fcntl64` shim), fetches/verifies ARMv7 `libwidevinecdm.so` via `dlopen`, and ensures add-on dependencies (`pycryptodome`, `pillow`, `inputstream.adaptive` set to `1080p`).

Verify the full pipeline live over SSH at any time:
```sh
cargo run -p linuxbox-cli -- --config linuxbox.toml test --suite all --host <BOX_IP>
cargo run -p linuxbox-cli -- --config linuxbox.toml ir test --host <BOX_IP>
cargo run -p linuxbox-cli -- --config linuxbox.toml screen --mode obs --out .linuxbox/qa-obs.png
```

---

## 6. Dual-Mode IR Remote Mapping, `/dev/lirc0` & Capture (`ir-mouse-daemon`)

- Semantic actions live in `remotes/<remote>.toml` -> `/etc/linuxbox/ir-actions.json` (keymaps in `/etc/rc_keymaps/`), inspected locally via `linuxbox ir map` and captured live via `linuxbox ir capture --host <BOX_IP>`.
- **Direct `/dev/lirc0` Scancode Bypass & `elogind` Power Guard**: `ir-mouse-daemon` reads raw `LIRC_MODE_SCANCODE` packets alongside `/dev/input/event*` (falling back gracefully cleanly), while `/etc/elogind/logind.conf.d/10-linuxbox-power.conf` (`HandlePowerKey=ignore`) prevents premature suspend on hardware `KEY_POWER`.
- **Dynamic Hot-Reload Overrides (`/etc/linuxbox/ir-overrides.json`)**: buttons mapped via Kodi (`$LOCALIZE[32097]`) or `POST /api/dev` override defaults immediately with protected D-Pad/OK/Back/Backspace guards.
- **LinuxTV vs PCBox mode-aware defaults (`btv-e9-nec`)**:
  - `KEY_F6` (the remote's Mouse button, scancodes `0x404046`/`0x404047`): switches `LinuxTV -> PCBox` (`mode:pcbox`) when in Kodi, or toggles virtual mouse cursor (`pcbox:toggle_mouse`) inside PCBox.
  - `KEY_TV` / `KEY_VIDEO`: opens Live TV / YouTube Livre inside LinuxTV, or switches straight back `PCBox -> LinuxTV` (`mode:linuxtv`).
  - `KEY_HOME` / `KEY_CONFIG` / `KEY_SETUP` / `KEY_MENU`: context-appropriate actions (`kodi:home`/`kodi:accounts`/`kodi:context_menu` via JSON-RPC window awareness vs `pcbox:web_hub`/`pcbox:settings`/`pcbox:app_menu`).
  - `KEY_POWER` (`0x40404d`): `standby_3tap_poweroff` (1 press toggles Wake ↔ Standby HDMI+LED; 3 taps within `3000 ms` triggers `led-ctl --shutdown` + `/sbin/poweroff`).
