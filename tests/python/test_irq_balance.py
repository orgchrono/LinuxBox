from __future__ import annotations

import os
import shutil
import subprocess
import tempfile
import tomllib
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
SCRIPT_PATH = REPO_ROOT / "assets" / "usr-local-bin" / "irq-balance"
DEFAULTS_TOML = REPO_ROOT / "catalog" / "defaults.toml"


def _find_posix_sh() -> str | None:
    if os.name == "nt":
        for cand in (
            r"C:\Program Files\Git\bin\sh.exe",
            r"C:\Program Files (x86)\Git\bin\sh.exe",
        ):
            if os.path.isfile(cand):
                return cand
        return None
    return shutil.which("sh")


def _write_policy(
    path: Path,
    mode: str = "auto",
    extra_rules: list[tuple[str, str]] | None = None,
) -> None:
    hw = tomllib.loads(DEFAULTS_TOML.read_text(encoding="utf-8"))["hardware"]
    lines = [
        f"MODE={mode}",
        f"NET={hw['irq_pattern_net']}",
        f"STORAGE={hw['irq_pattern_storage']}",
        f"DISPLAY={hw['irq_pattern_display']}",
        f"GPU_VPU={hw['irq_pattern_gpu_vpu']}",
        f"USB_DMA={hw['irq_pattern_usb_dma']}",
        f"SKIP={hw['irq_pattern_skip']}",
    ]
    for tgt, pat in extra_rules or []:
        lines.append(f"RULE\t{tgt}\t{pat}")
    path.write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")


def _build_cpu_sys(
    root: Path,
    online: str,
    capacities: dict[int, int] | None = None,
) -> Path:
    cpu_root = root / "cpu"
    cpu_root.mkdir(parents=True, exist_ok=True)
    (cpu_root / "online").write_text(online + "\n", encoding="utf-8", newline="\n")
    for cid, cap in (capacities or {}).items():
        cdir = cpu_root / f"cpu{cid}"
        cdir.mkdir(parents=True, exist_ok=True)
        (cdir / "cpu_capacity").write_text(f"{cap}\n", encoding="utf-8", newline="\n")
    return cpu_root


class TestIrqBalance(unittest.TestCase):
    def _run_dry_run(
        self,
        online: str,
        interrupts_text: str,
        mode: str = "auto",
        capacities: dict[int, int] | None = None,
        extra_rules: list[tuple[str, str]] | None = None,
    ) -> dict[str, tuple[str, str, str]]:
        sh_bin = _find_posix_sh()
        if not sh_bin:
            self.skipTest("POSIX sh unavailable")
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            pol = root / "irq-policy.conf"
            intr = root / "interrupts"
            _write_policy(pol, mode=mode, extra_rules=extra_rules)
            intr.write_text(interrupts_text, encoding="utf-8", newline="\n")
            cpu_root = _build_cpu_sys(root, online, capacities=capacities)
            res = subprocess.run(
                [
                    sh_bin,
                    SCRIPT_PATH.as_posix(),
                    "--policy",
                    pol.as_posix(),
                    "--interrupts",
                    intr.as_posix(),
                    "--cpu-root",
                    cpu_root.as_posix(),
                    "--dry-run",
                ],
                capture_output=True,
                text=True,
                timeout=10,
                check=True,
            )
        out: dict[str, tuple[str, str, str]] = {}
        for ln in res.stdout.splitlines():
            parts = ln.strip().split(None, 3)
            if len(parts) == 4:
                out[parts[0]] = (parts[1], parts[2], parts[3])
        return out

    def test_lf_and_shebang(self) -> None:
        raw = SCRIPT_PATH.read_bytes()
        self.assertNotIn(b"\r\n", raw, "CRLF forbidden in irq-balance")
        self.assertTrue(raw.startswith(b"#!/bin/sh\n"))

    def test_rk3229_quad_core_and_skip_protection(self) -> None:
        intr = (
            "           CPU0       CPU1       CPU2       CPU3\n"
            " 16:      10000          0          0          0 GIC-0  30 Edge      arch_timer\n"
            " 41:    2864397          0          0          0 GIC-0  64 Level     20053f00.iommu, 20050000.vop\n"
            " 43:     249691          0          0          0 GIC-0  56 Level     eth0\n"
            " 53:     139592          0          0          0 GIC-0  46 Level     dw-mci\n"
            " 59:     926493          0          0          0 GIC-0  67 Level     200a0000.hdmi, dw-hdmi-cec\n"
            " 62:      33693          0          0          0 rockchip_gpio_irq  11 Edge      gpio-ir-recv-irq\n"
            " 67:    2075831          0          0          0 GIC-0  38 Level     gp\n"
            " 68:    1143258          0          0          0 GIC-0  36 Level     pp0, pp1\n"
            " 69:      29944          0          0          0 GIC-0  39 Level     20030000.video-codec\n"
        )
        got = self._run_dry_run("0-3", intr)
        self.assertEqual(got["43"][0], "1")  # eth0 -> net -> CPU1
        self.assertEqual(got["53"][0], "2")  # dw-mci -> storage -> CPU2
        self.assertEqual(got["59"][0], "2")  # hdmi -> display -> CPU2
        self.assertEqual(got["41"][0], "2")  # vop -> display -> CPU2
        self.assertEqual(got["67"][0], "3")  # gp (Mali-400) -> gpu_vpu -> CPU3
        self.assertEqual(got["68"][0], "3")  # pp0, pp1 -> gpu_vpu -> CPU3
        self.assertEqual(got["69"][0], "3")  # video-codec -> gpu_vpu -> CPU3
        self.assertNotIn("16", got)  # arch_timer skipped
        self.assertNotIn("62", got)  # gpio-ir-recv-irq skipped

    def test_amlogic_s905x3_and_allwinner_h616_quad_core(self) -> None:
        intr_amlogic = (
            "           CPU0       CPU1       CPU2       CPU3\n"
            " 25:        100          0          0          0 GICv2  58 Level     ff3f0000.ethernet, eth0\n"
            " 34:       4200          0          0          0 GICv2 122 Level     ffe07000.mmc\n"
            " 48:       1200          0          0          0 GICv2 192 Level     panfrost-gpu\n"
            " 52:        900          0          0          0 GICv2  35 Level     meson-vdec\n"
        )
        got_am = self._run_dry_run("0-3", intr_amlogic)
        self.assertEqual(got_am["25"][0], "1")
        self.assertEqual(got_am["34"][0], "2")
        self.assertEqual(got_am["48"][0], "3")
        self.assertEqual(got_am["52"][0], "3")

        intr_h616 = (
            " 31:       2200          0          0          0 GICv2  46 Level     sunxi-mmc\n"
            " 38:       8800          0          0          0 GICv2  96 Level     de3-display\n"
            " 42:       1500          0          0          0 GICv2 103 Level     cedrus\n"
            " 45:        300          0          0          0 GICv2  61 Level     xhci-hcd:usb1\n"
        )
        got_h6 = self._run_dry_run("0-3", intr_h616)
        self.assertEqual(got_h6["31"][0], "2")
        self.assertEqual(got_h6["38"][0], "2")
        self.assertEqual(got_h6["42"][0], "3")
        self.assertEqual(got_h6["45"][0], "1")

    def test_big_little_8_core_and_x86_64_nvme_and_dual_single_core(self) -> None:
        intr_rk3588 = (
            " 18: 500 0 0 0 0 0 0 0 GICv3 25 Edge arch_timer\n"
            " 40: 9000 0 0 0 0 0 0 0 GICv3 220 Level stmmac-eth\n"
            " 44: 4500 0 0 0 0 0 0 0 GICv3 203 Level dw-mci\n"
            " 50: 1200 0 0 0 0 0 0 0 GICv3 115 Level rkvdec2\n"
            " 55: 800 0 0 0 0 0 0 0 GICv3 145 Level hdmi-drm\n"
        )
        caps = {0: 512, 1: 512, 2: 512, 3: 512, 4: 1024, 5: 1024, 6: 1024, 7: 1024}
        got_bl = self._run_dry_run("0-7", intr_rk3588, capacities=caps)
        self.assertEqual(got_bl["40"][0], "1")  # little0
        self.assertEqual(got_bl["44"][0], "2")  # little1
        self.assertEqual(got_bl["55"][0], "4")  # big0
        self.assertEqual(got_bl["50"][0], "7")  # big_last

        intr_x86 = (
            " 27: 1200 0 0 0 0 0 0 0 PCI-MSI nvme0q1\n"
            " 28: 2200 0 0 0 0 0 0 0 PCI-MSI enp2s0\n"
            " 29: 3300 0 0 0 0 0 0 0 PCI-MSI i915\n"
            " 30: 400 0 0 0 0 0 0 0 PCI-MSI xhci_hcd\n"
        )
        got_x86 = self._run_dry_run("0-7", intr_x86)
        self.assertEqual(got_x86["28"][0], "1")  # net
        self.assertEqual(got_x86["27"][0], "2")  # storage
        self.assertEqual(got_x86["30"][0], "4")  # usb_dma (idx 3)
        self.assertEqual(got_x86["29"][0], "7")  # gpu_vpu (last)

        got_dual = self._run_dry_run("0-1", intr_x86)
        for irq in ("27", "28", "29", "30"):
            self.assertEqual(got_dual[irq][0], "1")

        self.assertEqual(self._run_dry_run("0", intr_x86), {})
        self.assertEqual(self._run_dry_run("0-3", intr_x86, mode="off"), {})

        got_custom = self._run_dry_run(
            "0-3",
            intr_x86,
            mode="custom",
            extra_rules=[("skip", "enp2s0"), ("2-3", "nvme0q1")],
        )
        self.assertEqual(got_custom, {"27": ("2-3", "rule", "nvme0q1")})


if __name__ == "__main__":
    unittest.main()
