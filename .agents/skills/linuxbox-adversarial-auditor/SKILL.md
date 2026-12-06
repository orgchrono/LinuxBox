---
name: linuxbox-adversarial-auditor
description: >-
  Guides read-only adversarial (red-team) and structural architecture audits of LinuxBox with
  literal-proof requirements, epistemic honesty (NOT VERIFIED), anti-test-theater checks, and a
  quantitative 0-100 score across domains D01-D10. Use when asked to audit, score, or review the
  whole repository.
---

# LinuxBox Adversarial Auditor

Start from the null hypothesis that hidden violations and structural defects exist.

## Rules
1. **Read-only**: do not edit, format, or create files in the repo; `git status --porcelain` must match at start and end; leave no `__pycache__`/`.pyc`.
2. **No live hardware mutation**: no flashing, GPIO pokes, or destructive SSH/ADB commands. Read-only OBS/SSH/ADB diagnostics only if explicitly authorized.
3. **Literal proof**: every finding cites `path:line` or exact command output; a bare search never proves behavior without reading the code.
4. **Epistemic honesty**: anything not executed goes under `NOT VERIFIED`.
5. **Token economy**: at most 2-3 read-only subagents with compact tables (`ID | severity | file:line | proof | impact`); use one scratch script (outside the repo) for LOC, Python inventory, crate DAG, `unsafe`/`unwrap`/`sleep` counts, non-English markers, and CRLF.
6. **Dual host**: run gates sequentially in `pwsh` or `bash` with an isolated `CARGO_TARGET_DIR`; never require WSL.

## Procedure
1. Read `AGENTS.md`, then only the skills needed per domain.
2. Run the unified gate from `linuxbox-ssot-deploy` (`scripts/lint.ps1 -UxLint` / `sh scripts/lint.sh --uxlint`) plus `cargo check/clippy --target armv7-unknown-linux-musleabihf` (and `aarch64`/`x86_64` musl when installed).
3. Explicitly inspect for `/dev/uinput` feedback loops in `ir_hw.rs`, X11 flicker/multi-instance races in `assets/c/`, Windows UTF-8 console mojibake in CLI output, delta OTA bottlenecks in `apply_ota.sh`, and hardcoded IPs/ports/emulator serials outside SSOT.
4. Score each domain with the rubric in [references/audit-rubric-d01-d10.md](./references/audit-rubric-d01-d10.md).
5. Save the report as an artifact: scorecard, architecture map, findings catalog, literal gate output, `NOT VERIFIED`, prioritized remediation plan. Wait for approval before fixing anything (unless already explicitly tasked to fix and re-audit).
