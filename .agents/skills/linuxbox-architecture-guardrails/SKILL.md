---
name: linuxbox-architecture-guardrails
description: >-
  Enforces FCIS (Functional Core, Imperative Shell), MVVM/MVU UI boundaries, SRP/SoC/DRY, a small
  acyclic crate DAG, LOC hotspot caps, Rust/C-over-Python choices, English-only code, and
  anti-flaky test rules in LinuxBox. Use when splitting modules, adding code, reviewing structure,
  or deciding between Rust, C, and scripts.
---

# LinuxBox Architecture Guardrails

## Layering (keep the DAG acyclic, avoid crate explosion)
`linuxbox-i18n` -> `linuxbox-schema` -> core logic (pure) -> `linuxbox-daemon` (target runtime) and `linuxbox-cli` (host orchestration).
Add modules before adding crates; add a crate only for a distinct build target or dependency boundary.

## Rules
1. **FCIS**: the functional core is pure (`#![forbid(unsafe_code)]`, no `std::fs`/`std::net`/`std::process`/`libc`). Shells wrap I/O (ioctl, sockets, SSH, spawn) and call core functions. Parse -> decide (pure) -> act (shell).
2. **MVVM/MVU** only for UI (Web Hub, Ratatui `tui.rs`): View renders state, ViewModel/reducer mutates state, Service performs I/O. Headless daemons use FCIS + explicit state machines.
3. **SRP / no god-modules**: new files `<= 350` LOC, hard cap `400`; existing hotspots only shrink. Split by responsibility (parser, state machine, hardware adapter, HTTP routing), not by line count.
4. **DRY / SSOT**: constants, paths, ports, timings, key maps, and strings come from `catalog/defaults.toml`, `boards/`, `remotes/`, `i18n/`. Never duplicate them across Rust, C, shell, or Python.
5. **Rust vs C vs Python**: see [references/c11-vs-rust-matrix.md](./references/c11-vs-rust-matrix.md). No new Python outside Kodi's embedded add-on bridge.
6. **English only** in code, comments, logs, tests, skills, and root docs; localized text only in `i18n/*.toml` and `docs/i18n/`.
7. **Anti-flaky tests**: no wall-clock sleeps, real network, or live hardware in unit tests; inject clocks and file paths; assert behavior through real entrypoints and negative paths; never write tautological assertions.
8. **Never run `cargo build` inside `stage::render_to_dir()` or tests** (Cargo lock deadlock); build daemons only via `linuxbox build-daemon` / OTA / pipeline.
9. **Input isolation & zero hardcodes**: `ir-daemon` must never reopen `/dev/uinput` or `/sys/devices/virtual/` devices (exclude virtual/LinuxBox nodes and avoid bare `"ir"` substring matches); never hardcode LAN IPs, ports, URLs, or ADB emulator serials outside SSOT (`catalog/defaults.toml`, `constants.json`) and dynamic `discover_box()`; single-instance X11 C11 daemons must use `flock()` and dirty-flag redraws; read-only status routes (`/api/cast`) must never spawn external resident daemons (`adb` server).

## Verification
```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo run -p linuxbox-cli -- build-daemon --arch armv7
```
Report LOC hotspots (`>= 320` warn, `> 400` fail) and any new `unsafe` with a `// SAFETY:` comment. Details: [references/fcis-mvvm-boundaries.md](./references/fcis-mvvm-boundaries.md).
