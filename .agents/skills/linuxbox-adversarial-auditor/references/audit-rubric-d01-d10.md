# Audit Rubric (D01-D10)

## Formula
Per domain: `Violations (60%)` + `Architecture (40%)`.
- Violations start at 100: `CRITICAL -35` (cap `<= 59`), `HIGH -15` (cap `<= 84`), `MEDIUM -6`, `LOW -2`, floor 0.
- Architecture is 0-100 from measured metrics (LOC, DAG, duplication, boundaries).
- `Final = min(cap, round(0.60 * Violations + 0.40 * Architecture))`.
- Grades: `S` 95-100 (0C/0H), `A` 88-94 (0C/0H), `B` 75-87, `C` 60-74, `D` 40-59, `F` 0-39.
- Verdicts required: Public Release, Live Hardware Bench, CI/Development.

## Domains and weights
| ID | Domain | Weight |
| :-- | :-- | :-- |
| D01 | Hardware safety, multi-SoC GPIO/LEDs, U-Boot/eMMC integrity | 14% |
| D02 | C11 hygiene (`flock`, dirty-flag X11 redraws, zero flicker), Linux/musl ABI, static targets, Python-to-Rust progress | 12% |
| D03 | IR pipeline (`BTN_MOUSE` leak, `/dev/uinput` exclusion, click debounce), dual-mode switching, LinuxTV/Kodi, audio, token preservation | 12% |
| D04 | Web Hub AppSec, zero stray `adb` spawn, IPC, credentials, network surface | 11% |
| D05 | FCIS/MVVM boundaries, crate DAG, SRP, LOC hotspots, duplication (`jscpd --threshold 0`) | 12% |
| D06 | Rust health: `unsafe`, `unwrap`, checked math, NaN guards, concurrency, Windows UTF-8 console | 9% |
| D07 | SSOT (zero hardcoded LAN IPs/ports/emulator aliases), schemas, 3-locale i18n parity, English-only standardization | 8% |
| D08 | Delta OTA engine (missing-pkg filtering, parallel C/Python compile), GitHub Releases, signatures, CI/CD and supply chain | 8% |
| D09 | Debug tooling: OBS, SSH, ADB, optical LED discovery (IP Webcam / iVCam) | 6% |
| D10 | Test quality (anti-theater, anti-flaky), linters, docs and skills accuracy | 8% |

## Evidence checklist per domain
Cite file:line for each violation; list verified-clean invariants; list `NOT VERIFIED` items explicitly.
