use super::BoardProbeReport;

pub(crate) struct PlatformProfile {
    pub(crate) soc_family: &'static str,
    pub(crate) soc: &'static str,
    pub(crate) arch: &'static str,
    pub(crate) xorg_driver: &'static str,
    pub(crate) uart_console: &'static str,
    pub(crate) uart_earlycon: &'static str,
    pub(crate) dtb: &'static str,
    pub(crate) fallback_dtb: &'static str,
    pub(crate) lba_idbloader: u64,
    pub(crate) lba_uboot_fit: u64,
    pub(crate) lba_trust: u64,
    pub(crate) lba_boot_part: u64,
}

type ProfileTuple = (
    &'static [&'static str],
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    [u64; 4],
);

const RK_A64_LBAS: [u64; 4] = [64, 16384, 24576, 32768];
const AW_LBAS: [u64; 4] = [16, 80, 24576, 32768];
const AML_LBAS: [u64; 4] = [1, 1024, 8192, 32768];
const BCM_LBAS: [u64; 4] = [2048, 4096, 8192, 32768];

const SOC_PLATFORM_TABLE: &[ProfileTuple] = &[
    (&["rk3588"], "rockchip-arm64", "RK3588", "aarch64", "modesetting", "ttyS2,1500000n8", "uart8250,mmio32,0xfeb50000", "rk3588-box.dtb", "rk3328-box.dtb", RK_A64_LBAS),
    (&["rk3568"], "rockchip-arm64", "RK3568", "aarch64", "modesetting", "ttyS2,1500000n8", "uart8250,mmio32,0xfe660000", "rk3568-box.dtb", "rk3328-box.dtb", RK_A64_LBAS),
    (&["rk3566"], "rockchip-arm64", "RK3566", "aarch64", "modesetting", "ttyS2,1500000n8", "uart8250,mmio32,0xfe660000", "rk3566-box.dtb", "rk3328-box.dtb", RK_A64_LBAS),
    (&["rk3399"], "rockchip-arm64", "RK3399", "aarch64", "modesetting", "ttyS2,1500000n8", "uart8250,mmio32,0xff1a0000", "rk3399-box.dtb", "rk3328-box.dtb", RK_A64_LBAS),
    (&["rk3328"], "rockchip-arm64", "RK3328", "aarch64", "modesetting", "ttyS2,1500000n8", "uart8250,mmio32,0xff130000", "rk3328-box.dtb", "rk3328-box.dtb", RK_A64_LBAS),
    (&["rk3318"], "rockchip-arm64", "RK3318", "aarch64", "modesetting", "ttyS2,1500000n8", "uart8250,mmio32,0xff130000", "rk3318-box.dtb", "rk3328-box.dtb", RK_A64_LBAS),
    (&["rk3229", "rk322x"], "rk322x", "RK3229", "armv7", "fbdev", "ttyS2,115200n8", "uart8250,mmio32,0x11030000", "rk322x-box.dtb", "rk3229-xms6.dtb", RK_A64_LBAS),
    (&["rk3228"], "rk322x", "RK3228", "armv7", "fbdev", "ttyS2,115200n8", "uart8250,mmio32,0x11030000", "rk322x-box.dtb", "rk3229-xms6.dtb", RK_A64_LBAS),
    (&["h618"], "allwinner", "H618", "aarch64", "modesetting", "ttyS0,115200n8", "uart8250,mmio32,0x05000000", "sun50i-h618-tvbox.dtb", "sun50i-h6-tvbox.dtb", AW_LBAS),
    (&["h616"], "allwinner", "H616", "aarch64", "modesetting", "ttyS0,115200n8", "uart8250,mmio32,0x05000000", "sun50i-h616-tvbox.dtb", "sun50i-h6-tvbox.dtb", AW_LBAS),
    (&["h313"], "allwinner", "H313", "aarch64", "modesetting", "ttyS0,115200n8", "uart8250,mmio32,0x05000000", "sun50i-h313-tvbox.dtb", "sun50i-h6-tvbox.dtb", AW_LBAS),
    (&["sun50i-h6"], "allwinner", "H6", "aarch64", "modesetting", "ttyS0,115200n8", "uart8250,mmio32,0x05000000", "sun50i-h6-tvbox.dtb", "sun50i-h6-tvbox.dtb", AW_LBAS),
    (&["sun50i-h5"], "allwinner", "H5", "aarch64", "modesetting", "ttyS0,115200n8", "uart8250,mmio32,0x01c28000", "sun50i-h5-tvbox.dtb", "sun50i-h6-tvbox.dtb", AW_LBAS),
    (&["sun8i-h3"], "allwinner", "H3", "armv7", "fbdev", "ttyS0,115200n8", "uart8250,mmio32,0x01c28000", "sun8i-h3-tvbox.dtb", "sun8i-h3-tvbox.dtb", AW_LBAS),
    (&["s905x3", "meson-sm1"], "amlogic", "S905X3", "aarch64", "modesetting", "ttyAML0,115200n8", "meson,0xff803000", "meson-sm1-x96-air.dtb", "meson-gxl-s905w-tx3-mini.dtb", AML_LBAS),
    (&["s905x2", "meson-g12a"], "amlogic", "S905X2", "aarch64", "modesetting", "ttyAML0,115200n8", "meson,0xff803000", "meson-g12a-x96-max.dtb", "meson-gxl-s905w-tx3-mini.dtb", AML_LBAS),
    (&["s922x", "meson-g12b"], "amlogic", "S922X", "aarch64", "modesetting", "ttyAML0,115200n8", "meson,0xff803000", "meson-g12b-gtking.dtb", "meson-gxl-s905w-tx3-mini.dtb", AML_LBAS),
    (&["s905w"], "amlogic", "S905W", "aarch64", "modesetting", "ttyAML0,115200n8", "meson,0xff803000", "meson-gxl-s905w-tx3-mini.dtb", "meson-gxl-s905w-tx3-mini.dtb", AML_LBAS),
    (&["s905x", "meson-gxl"], "amlogic", "S905X", "aarch64", "modesetting", "ttyAML0,115200n8", "meson,0xff803000", "meson-gxl-s905x-p212.dtb", "meson-gxl-s905w-tx3-mini.dtb", AML_LBAS),
    (&["s912", "meson-gxm"], "amlogic", "S912", "aarch64", "modesetting", "ttyAML0,115200n8", "meson,0xff803000", "meson-gxm-q200.dtb", "meson-gxl-s905w-tx3-mini.dtb", AML_LBAS),
    (&["s905", "meson-gxbb"], "amlogic", "S905", "aarch64", "modesetting", "ttyAML0,115200n8", "meson,0xff803000", "meson-gxbb-p200.dtb", "meson-gxl-s905w-tx3-mini.dtb", AML_LBAS),
    (&["bcm2712"], "broadcom", "BCM2712", "aarch64", "modesetting", "ttyAMA0,115200n8", "pl011,0xfe201000", "bcm2712-rpi-5-b.dtb", "bcm2712-rpi-5-b.dtb", BCM_LBAS),
    (&["bcm2711"], "broadcom", "BCM2711", "aarch64", "modesetting", "ttyAMA0,115200n8", "pl011,0xfe201000", "bcm2711-rpi-4-b.dtb", "bcm2711-rpi-4-b.dtb", BCM_LBAS),
    (&["bcm2837"], "broadcom", "BCM2837", "aarch64", "modesetting", "ttyAMA0,115200n8", "pl011,0xfe201000", "bcm2837-rpi-3-b.dtb", "bcm2837-rpi-3-b.dtb", BCM_LBAS),
];

pub(crate) fn classify_arm_profile(rep: &BoardProbeReport) -> PlatformProfile {
    let joined = format!("{} {} {}", rep.compatible.join(" "), rep.model, rep.soc).to_ascii_lowercase();
    let ua = format!("{} {}", rep.uname_arch, rep.arch).to_ascii_lowercase();

    for &(needles, soc_family, soc, arch, xorg_driver, uart_console, uart_earlycon, dtb, fallback_dtb, lbas) in SOC_PLATFORM_TABLE {
        if needles.iter().any(|n| joined.contains(n)) {
            return PlatformProfile {
                soc_family,
                soc,
                arch,
                xorg_driver,
                uart_console,
                uart_earlycon,
                dtb,
                fallback_dtb,
                lba_idbloader: lbas[0],
                lba_uboot_fit: lbas[1],
                lba_trust: lbas[2],
                lba_boot_part: lbas[3],
            };
        }
    }

    if ua.contains("x86_64") || ua.contains("amd64") {
        return PlatformProfile {
            soc_family: "x86_64",
            soc: "x86_64",
            arch: "x86_64",
            xorg_driver: "modesetting",
            uart_console: "ttyS0,115200n8",
            uart_earlycon: "uart8250,io,0x3f8",
            dtb: "none",
            fallback_dtb: "none",
            lba_idbloader: 0,
            lba_uboot_fit: 0,
            lba_trust: 0,
            lba_boot_part: 2048,
        };
    }

    let is_64 = ua.contains("aarch64") || ua.contains("arm64");
    PlatformProfile {
        soc_family: "arm-generic",
        soc: if is_64 { "ARM64-TVBox" } else { "ARMv7-TVBox" },
        arch: if is_64 { "aarch64" } else { "armv7" },
        xorg_driver: if is_64 { "modesetting" } else { "fbdev" },
        uart_console: "ttyS0,115200n8",
        uart_earlycon: "uart8250,mmio32,0x11030000",
        dtb: "board.dtb",
        fallback_dtb: "board-fallback.dtb",
        lba_idbloader: 64,
        lba_uboot_fit: 16384,
        lba_trust: 24576,
        lba_boot_part: 32768,
    }
}
