# Contributing to LinuxBox

Thank you for helping grow **LinuxBox** across more ARM TV Boxes, remotes, and workflows. Because every hardware knob in this repository is governed by **Single Source of Truth (SSOT)** schemas, onboarding new hardware takes declarative TOML + automated verification instead of patching scattered shell scripts.

---

## 1. Quick Fork & Local Environment Setup

1. Install **Rust** (`stable` toolchain + `clippy`), **Python 3**, and standard `bash` (WSL2 / Git Bash / Linux).
2. On Windows PowerShell, keep Cargo on `PATH`, avoid `.pyc` bytecode cache files, and export your local config:
   ```powershell
   $env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
   $env:PYTHONDONTWRITEBYTECODE = "1"
   cargo run -p linuxbox-cli -- init
   cargo run -p linuxbox-cli -- validate
   ```
   Never commit your personal `linuxbox.toml`, `.linuxbox/`, `target/`, or `__pycache__/` directories.

---

## 2. Adding Support for a New TV Box (`boards/<board>.toml`)

1. Boot a base Linux/Armbian/LinuxBox system on the target board over Ethernet (`<BOX_IP>`).
2. Match against existing profiles or capture a clean, non-destructive Multi-ARM hardware scaffold directly via SSH (`hw-probe`):
   ```sh
   cargo run -p linuxbox-cli -- --config linuxbox.toml board match --host <BOX_IP>
   cargo run -p linuxbox-cli -- --config linuxbox.toml board probe --host <BOX_IP> --out boards/<new-board>.toml
   ```
3. Review the generated TOML against `schemas/board.schema.json`:
   - Fill accurate `[storage]` LBAs (`idbloader`, `u-boot FIT`, `trust`, `boot`) and `[boot]` `dtb` / `fallback_dtb`.
   - **Keep every `[[protected_gpios]]` intact** (audio amp, IR, SD card-detect, HDMI PHY regulator, Wi-Fi reset, USB 5V rails, Maskrom key). Never add `gpiochip2:0..6` or active eMMC/SD/UART lines as LED candidates.
4. Calibrate front-panel LEDs safely using the optical/electrical pipeline:
   ```sh
   cargo run -p linuxbox-cli -- --config linuxbox.toml leds inspect --host <BOX_IP>
   cargo run -p linuxbox-cli -- --config linuxbox.toml leds electrical-probe --host <BOX_IP>
   cargo run -p linuxbox-cli -- --config linuxbox.toml leds calibrate --host <BOX_IP> --camera http://<CAM_HOST>/shot.jpg --apply-board
   ```
5. Validate:
   ```sh
   cargo run -p linuxbox-cli -- --config linuxbox.example.toml validate
   cargo test -p linuxbox-schema
   ```

---

## 3. Mapping a New IR Remote (`remotes/<remote>.toml`)

1. Point your remote at the running Box and capture raw NEC scancodes over SSH, or use the interactive **Kodi Dynamic 1-to-1 IR Mapper** (**Quick Menu -> IR Remote Mapping** / native `linuxbox-control --tab dev` / `POST /api/dev/ir-map`) and export the merged result:
   ```sh
   cargo run -p linuxbox-cli -- --config linuxbox.toml ir capture --host <BOX_IP> --duration 30 --remote-id <remote-id> --out remotes/<remote-id>.toml
   cargo run -p linuxbox-cli -- --config linuxbox.toml dev enable --host <BOX_IP> --kodi-osd
   cargo run -p linuxbox-cli -- --config linuxbox.toml dev export-remote --host <BOX_IP> --remote-id <remote-id> --out remotes/<remote-id>.toml
   ```
2. Populate semantic `[actions.linuxtv]` and `[actions.pcbox]` bindings (using [`remotes/btv-e9-nec.toml`](remotes/btv-e9-nec.toml) as reference so keys like **Mouse**, **TV**, **Video/Clapperboard**, **Home**, **Gear/Config**, and **Menu** work naturally in both modes).
3. Link `remote = "<remote-id>"` and `keymap = "<remote-id>.toml"` in `boards/<board>.toml`, then verify:
   ```sh
   cargo run -p linuxbox-cli -- --config linuxbox.toml ir map --remote <remote-id>
   cargo run -p linuxbox-cli -- --config linuxbox.toml ir test --host <BOX_IP>
   ```

---

## 4. Modifying SSOT Schemas or Assets

- If you edit any public Rust struct in `crates/linuxbox-schema/src/`, `crates/linuxbox-i18n/src/`, `catalog/defaults.toml`, or `i18n/*.toml`, re-export all 8 JSON Schemas and make sure CI detects zero drift:
  ```sh
  cargo run -p linuxbox-cli -- --config linuxbox.example.toml schema export --out schemas
  git diff --exit-code schemas/
  ```
- Keep **pure LF (`\n`)** line endings across all repository files (`assets/`, `boards/`, `catalog/`, `editions/`, `i18n/`, `remotes/`, `profiles/`, `schemas/`, `builder/`, `crates/`, `docs/`, `tests/`, `.agents/`, `.github/`, `*.md`, `*.toml`).
- Respect the **Zero Hardcode Rule** (`AGENTS.md`): never embed board IDs, ports, magic delays, `/etc/linuxbox/` paths, or raw user prose; place technical constants in [`catalog/defaults.toml`](catalog/defaults.toml) -> `/etc/linuxbox/constants.json` and localized UI/CLI/Kodi strings across all locales in [`i18n/`](i18n/) -> [`crates/linuxbox-i18n`](crates/linuxbox-i18n) -> `/etc/linuxbox/i18n.json`. Use clean unprefixed filenames (`led-ctl`, `ir-mouse-daemon`, `linuxtv-init`, `mode-switch`, etc.).

---

## 5. Working With AI Coding Agents

LinuxBox ships agent guardrails in [`AGENTS.md`](AGENTS.md) and task workflows under [`.agents/skills/`](.agents/skills/):
- `linuxbox-skill-orchestrator` — routes tasks to minimal relevant workflows
- `linuxbox-ssot-deploy` — SSOT editing, schema export, offline suite, static `build-daemon`, live OTA
- `linuxbox-board-bringup` — `board probe`, protected GPIO safety, `ir capture`, `leds calibrate`
- `linuxbox-firmware-flash` — 3-layer image builds (`linuxbox|core|libreelec`) & Maskrom flash
- `linuxbox-linuxtv-qa` — mode-aware `test --suite all`, `ir test`, `screen --mode obs`, 48 kHz ALSA audit
- `linuxbox-kodi-accounts` — 3-track Account Hub, YouTube OAuth/Libre, QR overlay, token safety
- `linuxbox-led-optical-calibration` — electrical probe, zero-latch RPC, 200 Hz PWM/gamma dimming
- `linuxbox-architecture-guardrails` & `linuxbox-security-and-hardware-guards` & `linuxbox-adversarial-auditor` — FCIS `<= 350` LOC cap, pin/eMMC safety, audit rubric

---

## 6. Mandatory Pre-PR Verification Checklist

Run every check below with zero warnings or CRLF drift before submitting a PR:

```sh
cargo run -p linuxbox-cli -- --config linuxbox.example.toml schema export --out schemas
git diff --exit-code schemas/
cargo run -p linuxbox-cli -- --lang en-US --config linuxbox.example.toml validate
cargo run -p linuxbox-cli -- --lang pt-BR --config linuxbox.example.toml validate
cargo run -p linuxbox-cli -- --lang es-ES --config linuxbox.example.toml validate
cargo test --workspace
cargo clippy --workspace --all-targets -- -W clippy::pedantic -D warnings
cargo run -p linuxbox-cli -- build-daemon --arch armv7
cargo run -p linuxbox-cli -- build-daemon --arch aarch64
python -B -m unittest discover -s tests/python -v
bash -n builder/build-image.sh builder/check-image.sh assets/init.d/*
```
Keep all non-test modules `<= 350` LOC (empty `ratchet` in `arch_guards.rs`), `0%` clone duplication (`jscpd --threshold 0`), `0` HTML/JS/CSS assets (`assets/web/`), `-Werror` clean `assets/c/*.c`, and pure LF line endings.
