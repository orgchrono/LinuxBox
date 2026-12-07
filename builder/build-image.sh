#!/bin/bash
set -euo pipefail

PLAN_FILE=""
STAGE_DIR=""
TARGET="linuxbox"
BASE_IMG=""
OUT_IMG=".linuxbox/out/linuxbox-linuxbox-rk322x.img"
ROOTFS_DIR="${HOME:-/root}/pmb_work/chroot_rootfs_rockchip-rk322x"
PMOS_IMG="${HOME:-/root}/pmb_export/rockchip-rk322x.img"
MINIROOTFS_URL="https://dl-cdn.alpinelinux.org/alpine/v3.24/releases/armv7/alpine-minirootfs-3.24.4-armv7.tar.gz"
MINIROOTFS_SHA256="2054061dafea7fe4cd38015701ee77119e780dd0382d0c32fad56986fe31b699"
ROOTFS_MIRROR="https://dl-cdn.alpinelinux.org/alpine"
ROOTFS_BRANCH="edge"
ROOTFS_CACHE_DIR=".linuxbox/cache/rootfs"
PATCH_UBOOT_FDT=0
COMPRESS_IMG=0

while [ "$#" -gt 0 ]; do
    case "$1" in
        --plan) PLAN_FILE="$2"; shift 2 ;;
        --stage) STAGE_DIR="$2"; shift 2 ;;
        --target) TARGET="$2"; shift 2 ;;
        --base-image) BASE_IMG="$2"; shift 2 ;;
        --out) OUT_IMG="$2"; shift 2 ;;
        --rootfs) ROOTFS_DIR="$2"; shift 2 ;;
        --rootfs-cache) ROOTFS_CACHE_DIR="$2"; shift 2 ;;
        --minirootfs-url) MINIROOTFS_URL="$2"; shift 2 ;;
        --minirootfs-sha256) MINIROOTFS_SHA256="$2"; shift 2 ;;
        --rootfs-mirror|--alpine-mirror) ROOTFS_MIRROR="$2"; shift 2 ;;
        --rootfs-branch|--alpine-branch) ROOTFS_BRANCH="$2"; shift 2 ;;
        --uboot-fdt) PATCH_UBOOT_FDT=1; shift 1 ;;
        --compress) COMPRESS_IMG=1; shift 1 ;;
        *) echo "Argumento desconhecido: $1" >&2; exit 1 ;;
    esac
done

case "$TARGET" in
    linuxbox|core|libreelec|armbian) ;;
    *)
        echo "[build] ERRO: target desconhecido '$TARGET' (use linuxbox|core|libreelec|armbian)." >&2
        exit 1
        ;;
esac

if [ -z "$PLAN_FILE" ] || [ ! -f "$PLAN_FILE" ]; then
    echo "[build] ERRO: --plan build-plan.json obrigatorio." >&2
    exit 1
fi
if [ -z "$STAGE_DIR" ] || [ ! -d "$STAGE_DIR/rootfs" ]; then
    echo "[build] ERRO: --stage com rootfs/ obrigatorio." >&2
    exit 1
fi

for bin in jq losetup parted resize2fs dtc mkimage; do
    if ! command -v "$bin" >/dev/null 2>&1; then
        echo "[build] ERRO: ferramenta Linux ausente: $bin" >&2
        exit 1
    fi
done

mkdir -p "$(dirname "$OUT_IMG")" "$ROOTFS_CACHE_DIR"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
MNT_WORK="/mnt/linuxbox_build_work"
MNT_PMOS="/mnt/linuxbox_pmos_ro"
CORE_STAGE_TMP=""
LOOP_DEV=""
LOOP_PMOS=""

cleanup() {
    set +e
    if [ -n "$CORE_STAGE_TMP" ] && [ -d "$CORE_STAGE_TMP" ]; then
        umount -l "$CORE_STAGE_TMP/dev" 2>/dev/null || true
        umount -l "$CORE_STAGE_TMP/proc" 2>/dev/null || true
        umount -l "$CORE_STAGE_TMP/sys" 2>/dev/null || true
        rm -rf "$CORE_STAGE_TMP"
    fi
    umount -l "$MNT_WORK/dev" 2>/dev/null || true
    umount -l "$MNT_WORK/proc" 2>/dev/null || true
    umount -l "$MNT_WORK/sys" 2>/dev/null || true
    umount -l "$MNT_WORK" 2>/dev/null || true
    umount -l "$MNT_PMOS" 2>/dev/null || true
    [ -n "$LOOP_DEV" ] && losetup -d "$LOOP_DEV" 2>/dev/null || true
    [ -n "$LOOP_PMOS" ] && losetup -d "$LOOP_PMOS" 2>/dev/null || true
}
trap cleanup EXIT

BOARD_ID=$(jq -r '.board.id' "$PLAN_FILE")
BOARD_SOC=$(jq -r '.board.soc // "unknown"' "$PLAN_FILE")
BOARD_ARCH=$(jq -r '.board.arch // "armv7"' "$PLAN_FILE")
BOARD_DTB=$(jq -r '.board.boot.dtb' "$PLAN_FILE")
FALLBACK_DTB=$(jq -r '.board.boot.fallback_dtb' "$PLAN_FILE")
HDMI_MODE=$(jq -r '.board.boot.hdmi_mode' "$PLAN_FILE")
CMA_MB=$(jq -r '.board.boot.cma_mb // 128' "$PLAN_FILE")
UART_EARLYCON=$(jq -r '.board.boot.uart_earlycon' "$PLAN_FILE")
UART_CONSOLE=$(jq -r '.board.boot.uart_console' "$PLAN_FILE")
LED_PROF=$(jq -r '.board.led_profile_name // "led-conf7"' "$PLAN_FILE")
LINUXBOX_USER=$(jq -r '.config.device.user' "$PLAN_FILE")
SVC_SYSINIT=$(jq -r '.openrc.sysinit | join(" ")' "$PLAN_FILE")
SVC_BOOT=$(jq -r '.openrc.boot | join(" ")' "$PLAN_FILE")
SVC_DEFAULT=$(jq -r '.openrc.default | join(" ")' "$PLAN_FILE")

echo "[build] Target=$TARGET | Board=$BOARD_ID ($BOARD_SOC/$BOARD_ARCH) | DTB=$BOARD_DTB | User=$LINUXBOX_USER"

LED_DTS="$STAGE_DIR/rootfs/etc/linuxbox/linuxbox-leds-overlay.dts"
LED_DTBO="$STAGE_DIR/linuxbox-leds-overlay.dtbo"
if [ -f "$LED_DTS" ]; then
    dtc -@ -I dts -O dtb -o "$LED_DTBO" "$LED_DTS" 2>/dev/null || true
fi

unpack_base_image() {
    local SRC="$1"
    local DST="$2"
    if [ -z "$SRC" ] || [ ! -f "$SRC" ]; then
        echo "[build] ERRO: imagem base nao encontrada: '${SRC:-vazio}'" >&2
        exit 1
    fi
    case "$SRC" in
        *.xz) xz -dc "$SRC" > "$DST" ;;
        *.gz) gzip -dc "$SRC" > "$DST" ;;
        *) cp -f "$SRC" "$DST" ;;
    esac
}

enable_hdmi_in_dtb() {
    local DTB_PATH="$1"
    [ ! -f "$DTB_PATH" ] && return 0
    local TMP_DTS="/tmp/linuxbox_in_$$.dts"
    local TMP_OUT="/tmp/linuxbox_out_$$.dts"
    dtc -I dtb -O dts -o "$TMP_DTS" "$DTB_PATH" 2>/dev/null || return 0
    awk '
        /dwmmc@30020000|mmc@30020000|hdmi@200a0000|hdmi-phy@12030000|phy@12030000|vop@20050000|gpu@20000000|ir@110b0000|ir-receiver|saradc@11060000|adc@11060000|display-subsystem/ {
            in_crit=1
        }
        in_crit && /status = "disabled";/ { sub(/disabled/, "okay"); in_crit=0 }
        in_crit && /^\t};/ { in_crit=0 }
        /compatible = "gpio-leds";/ { in_leds=1 }
        in_leds && /status = "disabled";/ { sub(/disabled/, "okay"); in_leds=0 }
        in_leds && /^\t};/ { in_leds=0 }
        { print }
    ' "$TMP_DTS" > "$TMP_OUT"
    if ! cmp -s "$TMP_DTS" "$TMP_OUT"; then
        dtc -I dts -O dtb -o "$DTB_PATH" "$TMP_OUT" 2>/dev/null || true
    fi
    rm -f "$TMP_DTS" "$TMP_OUT"
}

resolve_linuxbox_bin() {
    local REPO_DIR
    REPO_DIR="$(dirname "$SCRIPT_DIR")"
    if command -v linuxbox >/dev/null 2>&1; then
        command -v linuxbox
    elif [ -x "$REPO_DIR/target/release/linuxbox" ]; then
        printf '%s\n' "$REPO_DIR/target/release/linuxbox"
    elif [ -x "$REPO_DIR/target/debug/linuxbox" ]; then
        printf '%s\n' "$REPO_DIR/target/debug/linuxbox"
    fi
}

patch_dtb_with_ssot() {
    local DTB_PATH="$1"
    [ ! -f "$DTB_PATH" ] && return 0
    local LINUXBOX_BIN
    LINUXBOX_BIN=$(resolve_linuxbox_bin)
    if [ -n "$LINUXBOX_BIN" ]; then
        echo "[build] Aplicando patch DTB SSOT (HDMI/GPU/IR/WiFi + LEDs off): $(basename "$DTB_PATH")"
        "$LINUXBOX_BIN" patch-dtb --dtb-in "$DTB_PATH" --dtb-out "$DTB_PATH" --plan "$PLAN_FILE"
    else
        enable_hdmi_in_dtb "$DTB_PATH"
    fi
}

compress_output_image() {
    if [ "$COMPRESS_IMG" -eq 1 ] && [ -f "$OUT_IMG" ]; then
        echo "[build] Comprimindo imagem em ${OUT_IMG}.xz..."
        xz -T0 -6 -k -f "$OUT_IMG"
        (cd "$(dirname "$OUT_IMG")" && sha256sum "$(basename "${OUT_IMG}.xz")") > "${OUT_IMG}.xz.sha256"
        echo "[build] Imagem comprimida pronta em: ${OUT_IMG}.xz"
    fi
}

qemu_binary_for_arch() {
    case "${1:-armv7}" in
        armv7*|armhf|arm) echo "qemu-arm" ;;
        aarch64|arm64) echo "qemu-aarch64" ;;
        x86_64|amd64) echo "qemu-x86_64" ;;
        riscv64) echo "qemu-riscv64" ;;
        *) echo "qemu-arm" ;;
    esac
}

arch_matches_host() {
    local HOST="${1:-}"
    local TARGET_A="${2:-armv7}"
    case "$TARGET_A:$HOST" in
        armv7*:armv7*|armhf:armv7*|arm:armv7*) return 0 ;;
        aarch64:aarch64|aarch64:arm64|arm64:aarch64|arm64:arm64) return 0 ;;
        x86_64:x86_64|x86_64:amd64|amd64:x86_64|amd64:amd64) return 0 ;;
        riscv64:riscv64) return 0 ;;
        *) return 1 ;;
    esac
}

setup_chroot_qemu() {
    local ROOT="$1"
    local HOST_ARCH QEMU_NAME
    HOST_ARCH=$(uname -m)
    QEMU_NAME=$(qemu_binary_for_arch "$BOARD_ARCH")
    if arch_matches_host "$HOST_ARCH" "$BOARD_ARCH"; then
        echo 0
        return 0
    fi
    if command -v "${QEMU_NAME}-static" >/dev/null 2>&1; then
        cp -f "$(command -v "${QEMU_NAME}-static")" "$ROOT/usr/bin/${QEMU_NAME}-static"
        echo 1
    elif [ -x "/usr/bin/${QEMU_NAME}-static" ]; then
        cp -f "/usr/bin/${QEMU_NAME}-static" "$ROOT/usr/bin/${QEMU_NAME}-static"
        echo 1
    elif [ -r "/proc/sys/fs/binfmt_misc/${QEMU_NAME}" ] && grep -qE '^flags:.*F' "/proc/sys/fs/binfmt_misc/${QEMU_NAME}"; then
        echo 0
    elif command -v "$QEMU_NAME" >/dev/null 2>&1; then
        local QEMU_BIN
        QEMU_BIN="$(command -v "$QEMU_NAME")"
        if ! ldd "$QEMU_BIN" >/dev/null 2>&1; then
            cp -f "$QEMU_BIN" "$ROOT/usr/bin/${QEMU_NAME}"
            echo 2
        else
            echo "[build] ERRO: '$QEMU_BIN' e dinamico e binfmt_misc ${QEMU_NAME} sem flag F; instale 'qemu-user-static' ou execute 'linuxbox build --runner docker'." >&2
            exit 1
        fi
    else
        echo "[build] ERRO: para cross-build $BOARD_ARCH em '$HOST_ARCH', instale 'qemu-user-static' ou 'qemu-user-binfmt', ou execute 'linuxbox build --runner docker'." >&2
        exit 1
    fi
}

cleanup_chroot_qemu() {
    local ROOT="$1"
    local CLEAN_MODE="$2"
    local QEMU_NAME
    QEMU_NAME=$(qemu_binary_for_arch "$BOARD_ARCH")
    if [ "$CLEAN_MODE" -eq 1 ]; then
        rm -f "$ROOT/usr/bin/${QEMU_NAME}-static"
    elif [ "$CLEAN_MODE" -eq 2 ]; then
        rm -f "$ROOT/usr/bin/${QEMU_NAME}"
    fi
}

fetch_minirootfs_tarball() {
    local CACHE_DIR=".linuxbox/cache"
    mkdir -p "$CACHE_DIR"
    local FNAME
    FNAME="$(basename "$MINIROOTFS_URL")"
    local CACHE_TAR="$CACHE_DIR/$FNAME"

    if [ -f "$CACHE_TAR" ] && [ -n "$MINIROOTFS_SHA256" ]; then
        local GOT
        GOT=$(sha256sum "$CACHE_TAR" | awk '{print $1}')
        if [ "$GOT" != "$MINIROOTFS_SHA256" ]; then
            echo "[build] Cache minirootfs SHA-256 divergente; baixando novamente..." >&2
            rm -f "$CACHE_TAR"
        fi
    fi

    if [ ! -f "$CACHE_TAR" ]; then
        local TMP_TAR="${CACHE_TAR}.part"
        rm -f "$TMP_TAR"
        echo "[build] Baixando Layer 0 minirootfs ($FNAME): $MINIROOTFS_URL" >&2
        if command -v curl >/dev/null 2>&1; then
            curl -fsSL --no-progress-meter --retry 2 -o "$TMP_TAR" "$MINIROOTFS_URL"
        elif command -v wget >/dev/null 2>&1; then
            wget -q -O "$TMP_TAR" "$MINIROOTFS_URL"
        else
            echo "[build] ERRO: curl ou wget necessario para baixar '$MINIROOTFS_URL'." >&2
            exit 1
        fi
        if [ -n "$MINIROOTFS_SHA256" ]; then
            local GOT
            GOT=$(sha256sum "$TMP_TAR" | awk '{print $1}')
            if [ "$GOT" != "$MINIROOTFS_SHA256" ]; then
                rm -f "$TMP_TAR"
                echo "[build] ERRO: SHA-256 invalido para minirootfs (esperado $MINIROOTFS_SHA256, obtido $GOT)." >&2
                exit 1
            fi
        fi
        mv -f "$TMP_TAR" "$CACHE_TAR"
    fi
    printf '%s\n' "$CACHE_TAR"
}

apk_install_list() {
    local ROOT="$1"
    local LIST_STR="$2"
    local STRICT="$3"
    [ -z "$LIST_STR" ] && return 0
    if [ "$STRICT" = "1" ]; then
        chroot "$ROOT" /sbin/apk add --no-cache $LIST_STR
    else
        if ! chroot "$ROOT" /sbin/apk add --no-cache $LIST_STR >/dev/null 2>&1; then
            for opt in $LIST_STR; do
                chroot "$ROOT" /sbin/apk add --no-cache "$opt" >/dev/null 2>&1 || echo "[build] aviso opcional indisponivel em $BOARD_ARCH: $opt"
            done
        fi
    fi
}

is_bloat_daemon_pkg() {
    case "$1" in
        mpd|mpc|shairport-sync|mosquitto*|haveged|sleep-inhibitor) return 0 ;;
        *) return 1 ;;
    esac
}

is_tv_pkg() {
    case "$1" in
        kodi*|*linuxtv*|libcec|alsa-lib|gcompat|libgcc) return 0 ;;
        *) return 1 ;;
    esac
}

is_pc_pkg() {
    case "$1" in
        xorg*|xf86-*|e16|tint2|pcmanfm|feh|firefox*|gtk+*|mousepad|galculator|arandr|lxappearance|blueman|networkmanager-applet|nm-connection-editor|xterm|lxterminal|gvfs*|adwaita*|volumeicon|pavucontrol|pulseaudio*|conky|rofi) return 0 ;;
        *) return 1 ;;
    esac
}

ensure_core_rootfs_cache() {
    local CORE_TAR="$ROOTFS_CACHE_DIR/core-rootfs-${ROOTFS_BRANCH}.tar.gz"
    if [ -s "$CORE_TAR" ]; then
        echo "[build] Reutilizando Layer 1 cached core-rootfs: $CORE_TAR" >&2
        printf '%s\n' "$CORE_TAR"
        return 0
    fi

    local MINI_TAR
    MINI_TAR=$(fetch_minirootfs_tarball)
    CORE_STAGE_TMP=$(mktemp -d /tmp/linuxbox_core_layer.XXXXXX)
    echo "[build] Construindo Layer 1 core-rootfs a partir de $(basename "$MINI_TAR")..." >&2
    tar -xzf "$MINI_TAR" -C "$CORE_STAGE_TMP"

    mkdir -p "$CORE_STAGE_TMP/etc/apk"
    cat << EOF_REPOS > "$CORE_STAGE_TMP/etc/apk/repositories"
${ROOTFS_MIRROR}/${ROOTFS_BRANCH}/main
${ROOTFS_MIRROR}/${ROOTFS_BRANCH}/community
${ROOTFS_MIRROR}/${ROOTFS_BRANCH}/testing
EOF_REPOS
    printf 'nameserver 1.1.1.1\nnameserver 8.8.8.8\n' > "$CORE_STAGE_TMP/etc/resolv.conf"

    local CLEAN_QEMU
    CLEAN_QEMU=$(setup_chroot_qemu "$CORE_STAGE_TMP")
    mkdir -p "$CORE_STAGE_TMP/proc" "$CORE_STAGE_TMP/sys" "$CORE_STAGE_TMP/dev"
    mount --bind /proc "$CORE_STAGE_TMP/proc" 2>/dev/null || true
    mount --bind /sys "$CORE_STAGE_TMP/sys" 2>/dev/null || true
    mount --bind /dev "$CORE_STAGE_TMP/dev" 2>/dev/null || true

    local ALP_REQ CORE_PKGS=""
    ALP_REQ=$(jq -r '.packages.alpine_required | join(" ")' "$PLAN_FILE")
    for pkg in $ALP_REQ; do
        if ! is_tv_pkg "$pkg" && ! is_pc_pkg "$pkg" && ! is_bloat_daemon_pkg "$pkg"; then
            CORE_PKGS="$CORE_PKGS $pkg"
        fi
    done

    chroot "$CORE_STAGE_TMP" /sbin/apk update >&2
    chroot "$CORE_STAGE_TMP" /sbin/apk add --no-cache alpine-base openrc sudo python3 openssh bash eudev util-linux iproute2 iw networkmanager wpa_supplicant chrony nftables kmod >&2
    apk_install_list "$CORE_STAGE_TMP" "$CORE_PKGS" 0 >&2

    umount -l "$CORE_STAGE_TMP/dev" 2>/dev/null || true
    umount -l "$CORE_STAGE_TMP/proc" 2>/dev/null || true
    umount -l "$CORE_STAGE_TMP/sys" 2>/dev/null || true
    cleanup_chroot_qemu "$CORE_STAGE_TMP" "$CLEAN_QEMU"
    rm -rf "$CORE_STAGE_TMP/var/cache/apk/"* 2>/dev/null || true

    local TMP_CORE="${CORE_TAR}.part"
    rm -f "$TMP_CORE"
    tar -czf "$TMP_CORE" -C "$CORE_STAGE_TMP" .
    mv -f "$TMP_CORE" "$CORE_TAR"
    rm -rf "$CORE_STAGE_TMP"
    CORE_STAGE_TMP=""
    echo "[build] Layer 1 core-rootfs salva em cache: $CORE_TAR" >&2
    printf '%s\n' "$CORE_TAR"
}

bootstrap_layered_rootfs() {
    local TARGET_ROOT="$1"
    local CORE_TAR
    CORE_TAR=$(ensure_core_rootfs_cache)
    echo "[build] Extraindo Layer 1 (core-rootfs) em $TARGET_ROOT..."
    tar -xzf "$CORE_TAR" -C "$TARGET_ROOT"

    cat << EOF_REPOS2 > "$TARGET_ROOT/etc/apk/repositories"
${ROOTFS_MIRROR}/${ROOTFS_BRANCH}/main
${ROOTFS_MIRROR}/${ROOTFS_BRANCH}/community
${ROOTFS_MIRROR}/${ROOTFS_BRANCH}/testing
EOF_REPOS2
    printf 'nameserver 1.1.1.1\nnameserver 8.8.8.8\n' > "$TARGET_ROOT/etc/resolv.conf"

    local ALP_REQ ALP_OPT TV_REQ="" TV_OPT="" PC_REQ="" PC_OPT=""
    ALP_REQ=$(jq -r '.packages.alpine_required | join(" ")' "$PLAN_FILE")
    ALP_OPT=$(jq -r '.packages.alpine_optional | join(" ")' "$PLAN_FILE")

    for pkg in $ALP_REQ; do
        is_bloat_daemon_pkg "$pkg" && continue
        if is_tv_pkg "$pkg"; then
            TV_REQ="$TV_REQ $pkg"
        elif is_pc_pkg "$pkg"; then
            PC_REQ="$PC_REQ $pkg"
        fi
    done
    for pkg in $ALP_OPT; do
        is_bloat_daemon_pkg "$pkg" && continue
        if is_tv_pkg "$pkg"; then
            TV_OPT="$TV_OPT $pkg"
        elif is_pc_pkg "$pkg"; then
            PC_OPT="$PC_OPT $pkg"
        fi
    done

    local CLEAN_QEMU
    CLEAN_QEMU=$(setup_chroot_qemu "$TARGET_ROOT")
    mkdir -p "$TARGET_ROOT/proc" "$TARGET_ROOT/sys" "$TARGET_ROOT/dev"
    mount --bind /proc "$TARGET_ROOT/proc" 2>/dev/null || true
    mount --bind /sys "$TARGET_ROOT/sys" 2>/dev/null || true
    mount --bind /dev "$TARGET_ROOT/dev" 2>/dev/null || true

    if [ "$TARGET" = "linuxbox" ]; then
        echo "[build] Aplicando Layer 2 (tv-rootfs: Kodi GBM + VPU/ALSA)..."
        apk_install_list "$TARGET_ROOT" "kodi kodi-gbm alsa-utils libcec gcompat libgcc $TV_REQ" 0
        apk_install_list "$TARGET_ROOT" "$TV_OPT" 0
        echo "[build] Aplicando Layer 3 (pc-rootfs: X11 + E16 + Firefox ESR + Web Hub)..."
        apk_install_list "$TARGET_ROOT" "$PC_REQ" 0
        apk_install_list "$TARGET_ROOT" "$PC_OPT" 0
    fi

    if ! grep -q "^${LINUXBOX_USER}:" "$TARGET_ROOT/etc/passwd" 2>/dev/null; then
        chroot "$TARGET_ROOT" /usr/sbin/adduser -D -u 10000 -s /bin/sh "$LINUXBOX_USER"
        for grp in wheel video audio input plugdev netdev; do
            chroot "$TARGET_ROOT" /usr/sbin/addgroup "$LINUXBOX_USER" "$grp" >/dev/null 2>&1 || true
        done
    fi
    local LINUXBOX_PASS
    LINUXBOX_PASS=$(jq -r '.config.device.ssh_password // ""' "$PLAN_FILE")
    if [ -n "$LINUXBOX_PASS" ] && [ "$LINUXBOX_PASS" != "null" ] && [ -x "$TARGET_ROOT/usr/sbin/chpasswd" ]; then
        printf '%s:%s\n' "$LINUXBOX_USER" "$LINUXBOX_PASS" | chroot "$TARGET_ROOT" /usr/sbin/chpasswd || true
    fi
    chroot "$TARGET_ROOT" /usr/bin/passwd -l root >/dev/null 2>&1 || chroot "$TARGET_ROOT" /usr/sbin/passwd -l root >/dev/null 2>&1 || true
    if [ -x "$TARGET_ROOT/bin/bash" ]; then
        sed -i "s|^\(${LINUXBOX_USER}:[^:]*:[^:]*:[^:]*:[^:]*:[^:]*:\).*|\1/bin/bash|" "$TARGET_ROOT/etc/passwd" 2>/dev/null || true
    fi
    if [ -d "$TARGET_ROOT/usr/lib/kodi/addons" ] && [ ! -e "$TARGET_ROOT/usr/bin/addons" ]; then
        ln -sfn /usr/lib/kodi/addons "$TARGET_ROOT/usr/bin/addons"
    fi

    umount -l "$TARGET_ROOT/dev" 2>/dev/null || true
    umount -l "$TARGET_ROOT/proc" 2>/dev/null || true
    umount -l "$TARGET_ROOT/sys" 2>/dev/null || true
    cleanup_chroot_qemu "$TARGET_ROOT" "$CLEAN_QEMU"
    rm -rf "$TARGET_ROOT/var/cache/apk/"* 2>/dev/null || true
}

inject_ssot_stage() {
    local TARGET_ROOT="$1"
    cp -a "$STAGE_DIR/rootfs/." "$TARGET_ROOT/"
    chmod 755 "$TARGET_ROOT/usr/local/bin"/* 2>/dev/null || true
    chmod 755 "$TARGET_ROOT/etc/init.d"/* 2>/dev/null || true
    mkdir -p "$TARGET_ROOT/etc/sudoers.d"
    rm -f "$TARGET_ROOT/etc/sudoers.d/$LINUXBOX_USER"
    cat << EOF_BUILD_SUDO > "$TARGET_ROOT/etc/sudoers.d/linuxbox-appliance"
Cmnd_Alias LINUXBOX_APPLIANCE = /usr/local/bin/mode-switch, /usr/local/bin/mode-switch *, /usr/local/bin/hdmi-init, /usr/local/bin/led-ctl, /usr/local/bin/led-ctl *, /usr/local/bin/linuxbox-daemon led-ctl *, /usr/local/bin/linuxbox-daemon hw-probe *, /usr/local/bin/linuxbox-daemon ir-daemon *, /usr/local/bin/linuxbox-daemon perf-hud *, /usr/local/bin/linuxbox-daemon display-ctl *, /usr/local/bin/linuxbox-daemon wifi-ctl *, /usr/local/bin/linuxbox-daemon cast-ctl *, /usr/local/bin/linuxbox-daemon settings-ctl *, /usr/local/bin/linuxbox-daemon session-ctl *, /usr/local/bin/linuxbox-daemon auth-ctl --status, /usr/local/bin/appliance-ctl *, /sbin/reboot, /sbin/reboot loader, /sbin/poweroff
$LINUXBOX_USER ALL=(root) NOPASSWD: LINUXBOX_APPLIANCE
EOF_BUILD_SUDO
    printf '%%wheel ALL=(ALL:ALL) ALL\n' > "$TARGET_ROOT/etc/sudoers.d/linuxbox-admin"
    chmod 440 "$TARGET_ROOT/etc/sudoers.d/linuxbox-appliance" "$TARGET_ROOT/etc/sudoers.d/linuxbox-admin"
    if [ -d "$TARGET_ROOT/etc/ssh" ]; then
        mkdir -p "$TARGET_ROOT/etc/ssh/sshd_config.d"
        {
            echo "PermitRootLogin prohibit-password"
            echo "PubkeyAuthentication yes"
            echo "MaxAuthTries 3"
            echo "X11Forwarding no"
            if [ -s "$TARGET_ROOT/home/$LINUXBOX_USER/.ssh/authorized_keys" ] || [ -s "$TARGET_ROOT/root/.ssh/authorized_keys" ]; then
                echo "PasswordAuthentication no"
                echo "KbdInteractiveAuthentication no"
            fi
        } > "$TARGET_ROOT/etc/ssh/sshd_config.d/50-linuxbox-hardening.conf"
        chmod 600 "$TARGET_ROOT/etc/ssh/sshd_config.d/50-linuxbox-hardening.conf"
    fi

    local ARCH_HOST
    ARCH_HOST=$(uname -m)
    mkdir -p "$TARGET_ROOT/usr/share/backgrounds"
    if [ ! -s "$TARGET_ROOT/usr/share/backgrounds/linuxbox_cyber_hd.ppm" ]; then
        if [ -x "$TARGET_ROOT/usr/local/bin/linuxbox-wallpaper" ] && arch_matches_host "$ARCH_HOST" "$BOARD_ARCH"; then
            "$TARGET_ROOT/usr/local/bin/linuxbox-wallpaper" "$TARGET_ROOT/usr/share/backgrounds/linuxbox_cyber_hd.ppm" 2>/dev/null || true
        elif command -v python3 >/dev/null 2>&1; then
            python3 - "$TARGET_ROOT/usr/share/backgrounds/linuxbox_cyber_hd.ppm" << 'EOF_WALL' 2>/dev/null || true
import sys
out = sys.argv[1]
w, h = 640, 360
with open(out, "wb") as f:
    f.write(b"P6\n640 360\n255\n")
    buf = bytearray(w * h * 3)
    idx = 0
    for y in range(h):
        for x in range(w):
            r = int(10 + (y / h) * 14)
            g = int(16 + (x / w) * 28 + (y / h) * 18)
            b = int(32 + (x / w) * 55 + (y / h) * 35)
            if x % 40 == 0 or y % 40 == 0:
                r = min(255, r + 8)
                g = min(255, g + 14)
                b = min(255, b + 22)
            buf[idx] = r
            buf[idx + 1] = g
            buf[idx + 2] = b
            idx += 3
    f.write(buf)
EOF_WALL
        fi
    fi
    chmod 644 "$TARGET_ROOT/usr/share/backgrounds/linuxbox_cyber_hd.ppm" 2>/dev/null || true

    if [ -f "$TARGET_ROOT/etc/inittab" ]; then
        if grep -q '^tty1::respawn:' "$TARGET_ROOT/etc/inittab"; then
            sed -i 's|^tty1::respawn:.*|tty1::respawn:/sbin/getty -n -l /usr/local/bin/autologin 38400 tty1 linux|g' "$TARGET_ROOT/etc/inittab"
        else
            printf '\ntty1::respawn:/sbin/getty -n -l /usr/local/bin/autologin 38400 tty1 linux\n' >> "$TARGET_ROOT/etc/inittab"
        fi
    else
        printf '::sysinit:/sbin/openrc sysinit\n::sysinit:/sbin/openrc boot\n::wait:/sbin/openrc default\ntty1::respawn:/sbin/getty -n -l /usr/local/bin/autologin 38400 tty1 linux\n' > "$TARGET_ROOT/etc/inittab"
    fi

    rm -f "$TARGET_ROOT/etc/runlevels/boot/hwclock" \
          "$TARGET_ROOT/etc/runlevels/boot/zram-init" \
          "$TARGET_ROOT/etc/runlevels/default/zram-init" \
          "$TARGET_ROOT/etc/runlevels/boot/postmarketos-zram-swap" \
          "$TARGET_ROOT/etc/runlevels/default/postmarketos-zram-swap" \
          "$TARGET_ROOT/etc/runlevels/default/alsa" \
          "$TARGET_ROOT/etc/runlevels/default/box-performance" \
          "$TARGET_ROOT/etc/runlevels/default/mpd" \
          "$TARGET_ROOT/etc/runlevels/default/shairport-sync" \
          "$TARGET_ROOT/etc/runlevels/default/mosquitto" \
          "$TARGET_ROOT/etc/runlevels/default/haveged" \
          "$TARGET_ROOT/etc/runlevels/default/sleep-inhibitor" \
          "$TARGET_ROOT/etc/runlevels/default/dnsmasq" \
          "$TARGET_ROOT/etc/runlevels/boot/dnsmasq" \
          "$TARGET_ROOT/etc/runlevels/default/routewrangler" \
          "$TARGET_ROOT/etc/runlevels/boot/routewrangler" \
          "$TARGET_ROOT/etc/runlevels/default/nftables" \
          "$TARGET_ROOT/etc/runlevels/boot/nftables" \
          "$TARGET_ROOT/etc/runlevels/default/logbookd" \
          "$TARGET_ROOT/etc/runlevels/boot/logbookd" 2>/dev/null || true

    mkdir -p "$TARGET_ROOT/etc/modprobe.d"
    printf 'options zram num_devices=1\n' > "$TARGET_ROOT/etc/modprobe.d/zram.conf"
    if [ -d "$TARGET_ROOT/usr/lib/firefox-esr/distribution" ] && [ -f "$TARGET_ROOT/etc/firefox/policies/policies.json" ]; then
        ln -sf /etc/firefox/policies/policies.json "$TARGET_ROOT/usr/lib/firefox-esr/distribution/policies.json"
    fi

    mkdir -p "$TARGET_ROOT/etc/runlevels/sysinit" "$TARGET_ROOT/etc/runlevels/boot" "$TARGET_ROOT/etc/runlevels/default"
    for s in $SVC_SYSINIT; do if [ -f "$TARGET_ROOT/etc/init.d/$s" ]; then ln -sf "/etc/init.d/$s" "$TARGET_ROOT/etc/runlevels/sysinit/$s"; fi; done
    for s in $SVC_BOOT; do if [ -f "$TARGET_ROOT/etc/init.d/$s" ]; then ln -sf "/etc/init.d/$s" "$TARGET_ROOT/etc/runlevels/boot/$s"; fi; done
    for s in $SVC_DEFAULT; do if [ -f "$TARGET_ROOT/etc/init.d/$s" ]; then ln -sf "/etc/init.d/$s" "$TARGET_ROOT/etc/runlevels/default/$s"; fi; done

    mkdir -p "$TARGET_ROOT/etc/linuxbox"
    case "$TARGET" in
        linuxbox)
            printf 'linuxtv\n' > "$TARGET_ROOT/etc/linuxbox/default-mode"
            ;;
        core)
            printf 'headless\n' > "$TARGET_ROOT/etc/linuxbox/default-mode"
            rm -f "$TARGET_ROOT/usr/local/bin/start-desktop" \
                  "$TARGET_ROOT/usr/local/bin/start-linuxtv" \
                  "$TARGET_ROOT/usr/share/applications/"*-linuxbox-*.desktop \
                  "$TARGET_ROOT/home/$LINUXBOX_USER/Desktop/"*-linuxbox-*.desktop 2>/dev/null || true
            ;;
    esac

    local LINUXBOX_UID LINUXBOX_GID
    LINUXBOX_UID=$(awk -F: -v u="$LINUXBOX_USER" '$1==u {print $3; exit}' "$TARGET_ROOT/etc/passwd" 2>/dev/null || true)
    LINUXBOX_GID=$(awk -F: -v u="$LINUXBOX_USER" '$1==u {print $4; exit}' "$TARGET_ROOT/etc/passwd" 2>/dev/null || true)

    local ZIG_TARGET CROSS_GCC=""
    case "$BOARD_ARCH" in
        armv7*|armhf|arm)
            ZIG_TARGET="arm-linux-musleabihf"
            for cand in armv7-alpine-linux-musleabihf-gcc arm-linux-musleabihf-gcc arm-linux-gnueabihf-gcc; do
                command -v "$cand" >/dev/null 2>&1 && { CROSS_GCC="$cand"; break; }
            done
            ;;
        aarch64|arm64)
            ZIG_TARGET="aarch64-linux-musl"
            for cand in aarch64-alpine-linux-musl-gcc aarch64-linux-musl-gcc aarch64-linux-gnu-gcc; do
                command -v "$cand" >/dev/null 2>&1 && { CROSS_GCC="$cand"; break; }
            done
            ;;
        x86_64|amd64)
            ZIG_TARGET="x86_64-linux-musl"
            for cand in x86_64-alpine-linux-musl-gcc x86_64-linux-musl-gcc x86_64-linux-gnu-gcc; do
                command -v "$cand" >/dev/null 2>&1 && { CROSS_GCC="$cand"; break; }
            done
            ;;
        riscv64)
            ZIG_TARGET="riscv64-linux-musl"
            for cand in riscv64-alpine-linux-musl-gcc riscv64-linux-musl-gcc riscv64-linux-gnu-gcc; do
                command -v "$cand" >/dev/null 2>&1 && { CROSS_GCC="$cand"; break; }
            done
            ;;
        *) ZIG_TARGET="" ;;
    esac
    for _c_pair in \
        "$SCRIPT_DIR/../assets/c/linuxbox-led-pwm.c:/usr/local/lib/linuxbox-led-pwm" \
        "$SCRIPT_DIR/../assets/c/linuxbox-splash.c:/usr/local/bin/linuxbox-splash" \
        "$SCRIPT_DIR/../assets/c/linuxbox-fbgrab.c:/usr/local/bin/linuxbox-fbgrab" \
        "$SCRIPT_DIR/../assets/c/linuxbox-wallpaper.c:/usr/local/bin/linuxbox-wallpaper" \
        "$SCRIPT_DIR/../assets/c/linuxbox-wvcheck.c:/usr/local/bin/linuxbox-wvcheck" \
        "$SCRIPT_DIR/../assets/c/linuxbox-kodi-db.c:/usr/local/bin/linuxbox-kodi-db" \
        "$SCRIPT_DIR/../assets/c/linuxbox-cursor.c:/usr/local/bin/linuxbox-cursor" \
        "$SCRIPT_DIR/../assets/c/linuxbox-perf-hud.c:/usr/local/bin/linuxbox-perf-hud" \
        "$SCRIPT_DIR/../assets/c/linuxbox-control.c:/usr/local/bin/linuxbox-control"; do
        local C_SRC="${_c_pair%%:*}"
        local C_REL="${_c_pair#*:}"
        local C_BIN="$TARGET_ROOT$C_REL"
        local C_STATIC="-static"
        local C_LIBS=""
        [ -f "$C_SRC" ] || continue
        case "$C_SRC" in
            *linuxbox-wvcheck.c|*linuxbox-kodi-db.c|*linuxbox-cursor.c|*linuxbox-perf-hud.c|*linuxbox-control.c) C_STATIC=""; C_LIBS="-ldl" ;;
        esac
        mkdir -p "$(dirname "$C_BIN")"
        local C_FLAGS="-std=c11 -O2 -Wall -Wextra -Werror -fstack-protector-strong -D_FORTIFY_SOURCE=2 -pthread"
        if arch_matches_host "$ARCH_HOST" "$BOARD_ARCH" && command -v gcc >/dev/null 2>&1; then
            gcc $C_FLAGS "$C_SRC" $C_LIBS -o "$C_BIN" 2>/dev/null && chmod 755 "$C_BIN" || rm -f "$C_BIN"
        elif [ -n "$ZIG_TARGET" ] && command -v zig >/dev/null 2>&1; then
            zig cc -target "$ZIG_TARGET" $C_FLAGS $C_STATIC "$C_SRC" $C_LIBS -o "$C_BIN" 2>/dev/null && chmod 755 "$C_BIN" || rm -f "$C_BIN"
        elif [ -n "$CROSS_GCC" ]; then
            "$CROSS_GCC" $C_FLAGS $C_STATIC "$C_SRC" $C_LIBS -o "$C_BIN" 2>/dev/null && chmod 755 "$C_BIN" || rm -f "$C_BIN"
        elif [ -x "$TARGET_ROOT/usr/bin/gcc" ]; then
            local C_BASE
            C_BASE=$(basename "$C_SRC")
            mkdir -p "$TARGET_ROOT/tmp"
            cp -f "$C_SRC" "$SCRIPT_DIR/../assets/c/"*.h "$TARGET_ROOT/tmp/" 2>/dev/null || true
            chroot "$TARGET_ROOT" /usr/bin/gcc $C_FLAGS -I/tmp "/tmp/$C_BASE" $C_LIBS -o "$C_REL" 2>/dev/null && chmod 755 "$C_BIN" || rm -f "$C_BIN"
            rm -f "$TARGET_ROOT/tmp/$C_BASE" "$TARGET_ROOT/tmp/"*.h
        fi
    done
    if [ ! -s "$TARGET_ROOT/usr/share/backgrounds/linuxbox_cyber_hd.ppm" ] && arch_matches_host "$ARCH_HOST" "$BOARD_ARCH" && [ -x "$TARGET_ROOT/usr/local/bin/linuxbox-wallpaper" ]; then
        "$TARGET_ROOT/usr/local/bin/linuxbox-wallpaper" "$TARGET_ROOT/usr/share/backgrounds/linuxbox_cyber_hd.ppm" 2>/dev/null || true
    fi

    chown -R "${LINUXBOX_UID:-10000}:${LINUXBOX_GID:-10000}" "$TARGET_ROOT/home/$LINUXBOX_USER" 2>/dev/null || true
    for _rc_dir in "$TARGET_ROOT/etc/init.d" "$TARGET_ROOT/etc/runlevels" "$TARGET_ROOT/etc/conf.d" "$TARGET_ROOT/etc/rc.conf.d" "$TARGET_ROOT/etc/local.d"; do
        [ -d "$_rc_dir" ] || continue
        find "$_rc_dir" -exec sh -c 'TZ=UTC touch -h -t 197001010000.01 "$@" 2>/dev/null || TZ=UTC touch -t 197001010000.01 "$@" 2>/dev/null || true' _ {} +
    done
    for _rc_file in "$TARGET_ROOT/etc/rc.conf" "$TARGET_ROOT/etc/conf.d/rc" "$TARGET_ROOT/etc/fstab" "$TARGET_ROOT/etc/pulse/system.pa"; do
        if [ -e "$_rc_file" ]; then
            TZ=UTC touch -h -t 197001010000.01 "$_rc_file" 2>/dev/null || TZ=UTC touch -t 197001010000.01 "$_rc_file" 2>/dev/null || true
        fi
    done
    if [ -r "$TARGET_ROOT/var/cache/rc/depconfig" ]; then
        while IFS= read -r _dep_rel || [ -n "$_dep_rel" ]; do
            [ -n "$_dep_rel" ] || continue
            _dep_abs="$TARGET_ROOT/${_dep_rel#/}"
            if [ -e "$_dep_abs" ]; then
                TZ=UTC touch -h -t 197001010000.01 "$_dep_abs" 2>/dev/null || TZ=UTC touch -t 197001010000.01 "$_dep_abs" 2>/dev/null || true
            fi
        done < "$TARGET_ROOT/var/cache/rc/depconfig"
    fi
    for _rc_cache in "$TARGET_ROOT/var/cache/rc/deptree" "$TARGET_ROOT/var/cache/rc/depconfig"; do
        if [ -e "$_rc_cache" ]; then
            TZ=UTC touch -t 197001010000.02 "$_rc_cache" 2>/dev/null || true
        fi
    done
    return 0
}

if [ "$TARGET" = "libreelec" ]; then
    unpack_base_image "$BASE_IMG" "$OUT_IMG"
    LOOP_DEV=$(losetup -Pf --show "$OUT_IMG")
    udevadm settle 2>/dev/null || true
    mkdir -p "$MNT_WORK"
    if mount -o rw "${LOOP_DEV}p1" "$MNT_WORK"; then
        if [ -f "$MNT_WORK/$BOARD_DTB" ]; then
            patch_dtb_with_ssot "$MNT_WORK/$BOARD_DTB"
        elif [ -f "$MNT_WORK/dtb/$BOARD_DTB" ]; then
            patch_dtb_with_ssot "$MNT_WORK/dtb/$BOARD_DTB"
        fi
        if [ -f "$MNT_WORK/extlinux/extlinux.conf" ]; then
            sed -i "s|FDT /.*|FDT /$BOARD_DTB|g; s|fdt /.*|fdt /$BOARD_DTB|g" "$MNT_WORK/extlinux/extlinux.conf"
        fi
        sync
        umount "$MNT_WORK"
    fi
    if [ -b "${LOOP_DEV}p2" ] && mount -o rw "${LOOP_DEV}p2" "$MNT_WORK"; then
        mkdir -p "$MNT_WORK/.config/rc_keymaps" "$MNT_WORK/.config/bin" "$MNT_WORK/.config/linuxbox"
        FIRST_KEYMAP=""
        for km in "$STAGE_DIR/rootfs/etc/rc_keymaps/"*.toml; do
            [ -f "$km" ] || continue
            cp -f "$km" "$MNT_WORK/.config/rc_keymaps/"
            [ -z "$FIRST_KEYMAP" ] && FIRST_KEYMAP=$(basename "$km")
        done
        if [ -n "$FIRST_KEYMAP" ]; then
            echo "* * $FIRST_KEYMAP" > "$MNT_WORK/.config/rc_maps.cfg"
        fi
        cp -f "$STAGE_DIR/rootfs/usr/local/bin/led-ctl" "$MNT_WORK/.config/bin/led-ctl"
        chmod 755 "$MNT_WORK/.config/bin/led-ctl"
        if [ -x "$STAGE_DIR/rootfs/usr/local/bin/linuxbox-daemon" ]; then
            cp -f "$STAGE_DIR/rootfs/usr/local/bin/linuxbox-daemon" "$MNT_WORK/.config/bin/linuxbox-daemon"
            chmod 755 "$MNT_WORK/.config/bin/linuxbox-daemon"
        fi
        cp -f "$STAGE_DIR/rootfs/etc/linuxbox/leds.conf" "$MNT_WORK/.config/linuxbox/leds.conf"
        sync
        umount "$MNT_WORK"
    fi
    losetup -d "$LOOP_DEV"
    LOOP_DEV=""
    if [ "$PATCH_UBOOT_FDT" -eq 1 ]; then
        LINUXBOX_BIN=$(resolve_linuxbox_bin)
        if [ -n "$LINUXBOX_BIN" ]; then
            "$LINUXBOX_BIN" patch-dtb --uboot-fdt --image "$OUT_IMG" --plan "$PLAN_FILE"
        fi
    fi
    echo "[build] Imagem LibreELEC preparada em: $OUT_IMG"
    compress_output_image
    exit 0
fi

unpack_base_image "$BASE_IMG" "$OUT_IMG"
TRUNC_MB=0
case "$TARGET" in
    linuxbox) TRUNC_MB=3200 ;;
    core) TRUNC_MB=1400 ;;
    *) TRUNC_MB=0 ;;
esac
if [ "$TRUNC_MB" -gt 0 ]; then
    CUR_BYTES=$(stat -c%s "$OUT_IMG" 2>/dev/null || wc -c < "$OUT_IMG")
    REQ_BYTES=$((TRUNC_MB * 1024 * 1024))
    if [ "$CUR_BYTES" -lt "$REQ_BYTES" ]; then
        truncate -s "${TRUNC_MB}M" "$OUT_IMG"
        parted -s "$OUT_IMG" resizepart 1 100% 2>/dev/null || true
    fi
fi

LOOP_DEV=$(losetup -Pf --show "$OUT_IMG")
udevadm settle 2>/dev/null || true
e2fsck -fy "${LOOP_DEV}p1" >/dev/null 2>&1 || true
resize2fs "${LOOP_DEV}p1" >/dev/null 2>&1 || true

mkdir -p "$MNT_WORK"
mount -o rw "${LOOP_DEV}p1" "$MNT_WORK"
ROOT_UUID=$(blkid -s UUID -o value "${LOOP_DEV}p1")

if [ "$TARGET" != "armbian" ]; then
    KEEP_DIR="/tmp/linuxbox_keep_$$"
    rm -rf "$KEEP_DIR" && mkdir -p "$KEEP_DIR/boot" "$KEEP_DIR/modules" "$KEEP_DIR/firmware"
    cp -a "$MNT_WORK/boot/." "$KEEP_DIR/boot/" 2>/dev/null || true
    cp -a "$MNT_WORK/lib/modules/." "$KEEP_DIR/modules/" 2>/dev/null || cp -a "$MNT_WORK/usr/lib/modules/." "$KEEP_DIR/modules/" 2>/dev/null || true
    cp -a "$MNT_WORK/lib/firmware/." "$KEEP_DIR/firmware/" 2>/dev/null || cp -a "$MNT_WORK/usr/lib/firmware/." "$KEEP_DIR/firmware/" 2>/dev/null || true

    for item in "$MNT_WORK"/*; do
        [ "$(basename "$item")" = "lost+found" ] && continue
        rm -rf "$item"
    done

    if [ -d "$ROOTFS_DIR/sbin" ] && [ "$TARGET" = "linuxbox" ]; then
        echo "[build] Copiando rootfs local atualizado de $ROOTFS_DIR..."
        cp -a "$ROOTFS_DIR/." "$MNT_WORK/"
    elif [ -f "$PMOS_IMG" ] && [ "$TARGET" = "linuxbox" ]; then
        echo "[build] Copiando rootfs de $PMOS_IMG (p2)..."
        LOOP_PMOS=$(losetup -Pf --show -r "$PMOS_IMG")
        mkdir -p "$MNT_PMOS"
        mount -o ro "${LOOP_PMOS}p2" "$MNT_PMOS"
        cp -a "$MNT_PMOS/." "$MNT_WORK/"
        umount "$MNT_PMOS"
        losetup -d "$LOOP_PMOS"
        LOOP_PMOS=""
    else
        bootstrap_layered_rootfs "$MNT_WORK"
    fi

    mkdir -p "$MNT_WORK/boot" "$MNT_WORK/lib/modules" "$MNT_WORK/lib/firmware"
    cp -a "$KEEP_DIR/boot/." "$MNT_WORK/boot/"
    cp -a "$KEEP_DIR/modules/." "$MNT_WORK/lib/modules/"
    cp -R -n "$KEEP_DIR/firmware/." "$MNT_WORK/lib/firmware/" 2>/dev/null || true
    rm -rf "$KEEP_DIR"

    for kdir in "$MNT_WORK"/lib/modules/*; do
        [ -d "$kdir" ] && depmod -b "$MNT_WORK" "$(basename "$kdir")" 2>/dev/null || true
    done

    K_BIN=$(find "$MNT_WORK/boot" -maxdepth 1 \( -name "vmlinuz-*" -o -name "Image" \) | head -n 1 || true)
    I_BIN=$(find "$MNT_WORK/boot" -maxdepth 1 -name "initrd.img-*" | head -n 1 || true)
    if [ -n "$K_BIN" ]; then cp -L -f "$K_BIN" "$MNT_WORK/vmlinuz"; fi
    if [ -n "$I_BIN" ]; then cp -L -f "$I_BIN" "$MNT_WORK/initramfs"; fi
fi

FALLBACK_SRC=$(find "$MNT_WORK/boot" -name "$FALLBACK_DTB" | head -n 1 || true)
if [ -n "$FALLBACK_SRC" ]; then
    if [ ! -f "$MNT_WORK/$FALLBACK_DTB" ]; then cp -f "$FALLBACK_SRC" "$MNT_WORK/$FALLBACK_DTB"; fi
    if [ ! -f "$MNT_WORK/boot/$FALLBACK_DTB" ]; then cp -f "$FALLBACK_SRC" "$MNT_WORK/boot/$FALLBACK_DTB"; fi
fi
DTB_SRC=$(find "$MNT_WORK/boot" -name "$BOARD_DTB" | head -n 1 || true)
if [ -n "$DTB_SRC" ]; then
    if [ "$FALLBACK_DTB" = "$BOARD_DTB" ] && [ ! -f "$MNT_WORK/boot/${BOARD_DTB}.raw" ]; then
        cp -f "$DTB_SRC" "$MNT_WORK/boot/${BOARD_DTB}.raw"
    fi
    OV_DIR="$(dirname "$DTB_SRC")/overlays"
    OV_ARGS=()
    if [ -f "$OV_DIR/rk322x-emmc.dtbo" ]; then OV_ARGS+=("$OV_DIR/rk322x-emmc.dtbo"); fi
    if [ -f "$OV_DIR/rk322x-${LED_PROF}.dtbo" ]; then OV_ARGS+=("$OV_DIR/rk322x-${LED_PROF}.dtbo"); fi
    if [ -f "$LED_DTBO" ]; then cp -f "$LED_DTBO" "$OV_DIR/linuxbox-leds-overlay.dtbo" 2>/dev/null || true; fi
    if [ "${#OV_ARGS[@]}" -gt 0 ]; then
        fdtoverlay -i "$DTB_SRC" -o "${DTB_SRC}.merged" "${OV_ARGS[@]}" 2>/dev/null && mv -f "${DTB_SRC}.merged" "$DTB_SRC" || true
    fi
    patch_dtb_with_ssot "$DTB_SRC"
    cp -f "$DTB_SRC" "$MNT_WORK/$BOARD_DTB"
    cp -f "$DTB_SRC" "$MNT_WORK/boot/$BOARD_DTB"
fi

CMDLINE="net.ifnames=0 biosdevname=0 earlycon=$UART_EARLYCON console=$UART_CONSOLE console=tty1 root=UUID=$ROOT_UUID rootfstype=ext4 rootwait rw init=/sbin/init $HDMI_MODE cma=${CMA_MB}M fbcon=map:0 loglevel=4"
mkdir -p "$MNT_WORK/extlinux" "$MNT_WORK/boot/extlinux"
EXTLINUX_OUT="$MNT_WORK/extlinux/extlinux.conf"
write_extlinux_header() {
    printf 'MENU TITLE %s\nPROMPT 1\nTIMEOUT 10\nDEFAULT %s\n' "$1" "$2" > "$EXTLINUX_OUT"
}
write_extlinux_entry() {
    printf '\nLABEL %s\n\tMENU LABEL %s\n\tkernel /vmlinuz\n\tfdt /%s\n\tinitrd /initramfs\n\tappend %s linuxbox.mode=%s\n' \
        "$1" "$2" "$3" "$CMDLINE" "$4" >> "$EXTLINUX_OUT"
}
case "$TARGET" in
    core)
        write_extlinux_header "LinuxBox Core Boot Menu" "LinuxBox_Core"
        write_extlinux_entry "LinuxBox_Core" "LinuxBox Core (Headless OpenRC)" "$BOARD_DTB" "headless"
        write_extlinux_entry "LinuxBox_Recovery" "LinuxBox Recovery (Fallback DTB)" "$FALLBACK_DTB" "headless"
        ;;
    *)
        write_extlinux_header "LinuxBox / LinuxTV Boot Menu" "LinuxTV_Kodi"
        write_extlinux_entry "LinuxTV_Kodi" "LinuxTV (Kodi GBM + Mali-400)" "$BOARD_DTB" "linuxtv"
        write_extlinux_entry "PCBox_Desktop" "PCBox Desktop (E16 + Hub)" "$BOARD_DTB" "pcbox"
        write_extlinux_entry "LinuxBox_Recovery" "LinuxBox Recovery (Fallback DTB)" "$FALLBACK_DTB" "linuxtv"
        ;;
esac
cp -f "$EXTLINUX_OUT" "$MNT_WORK/boot/extlinux/extlinux.conf"

cat << EOF_FSTAB > "$MNT_WORK/etc/fstab"
UUID=$ROOT_UUID	/	ext4	defaults,noatime,commit=60,errors=remount-ro	0	1
tmpfs	/tmp	tmpfs	defaults,nosuid,nodev	0	0
EOF_FSTAB

inject_ssot_stage "$MNT_WORK"
if [ -d "$MNT_WORK/usr/lib/kodi/addons" ] && [ ! -e "$MNT_WORK/usr/bin/addons" ]; then
    ln -sfn /usr/lib/kodi/addons "$MNT_WORK/usr/bin/addons"
fi

# Safe ROM pruning: keep en*/pt*/es* locales and strip headers/docs/man/apk cache
if [ -d "$MNT_WORK/usr/share/locale" ]; then
    find "$MNT_WORK/usr/share/locale" -mindepth 1 -maxdepth 1 \
        ! -name 'en*' ! -name 'pt*' ! -name 'es*' ! -name 'locale.alias' \
        -exec rm -rf {} + 2>/dev/null || true
fi
rm -rf "$MNT_WORK/usr/share/doc/"* \
       "$MNT_WORK/usr/share/man/"* \
       "$MNT_WORK/usr/local/lib/linuxbox-ffmpeg-v4l2request/include" \
       "$MNT_WORK/usr/local/lib/linuxbox-ffmpeg-v4l2request/share" \
       "$MNT_WORK/var/cache/apk/"* 2>/dev/null || true

sync
umount "$MNT_WORK"
losetup -d "$LOOP_DEV"
LOOP_DEV=""

if [ "$PATCH_UBOOT_FDT" -eq 1 ]; then
    LINUXBOX_BIN=$(resolve_linuxbox_bin)
    if [ -n "$LINUXBOX_BIN" ]; then
        echo "[build] Aplicando patch U-Boot FIT fdt-1 para silenciar LED NET no boot frio..."
        "$LINUXBOX_BIN" patch-dtb --uboot-fdt --image "$OUT_IMG" --plan "$PLAN_FILE"
    fi
fi

echo "[build] Imagem '$TARGET' pronta em: $OUT_IMG"
compress_output_image
