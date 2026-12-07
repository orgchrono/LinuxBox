#!/bin/bash
set -euo pipefail

IMG_PATH="${1:-.linuxbox/out/linuxbox-linuxbox-btv-e9-xt-mx5.img}"
if [ ! -f "$IMG_PATH" ]; then
    echo "[check] ERRO: imagem nao encontrada: $IMG_PATH" >&2
    exit 1
fi

MNT_CHK="/mnt/linuxbox_check_root"
LOOP_DEV=""
TMP_DTS=""
FAILS=0

cleanup() {
    set +e
    [ -n "$TMP_DTS" ] && rm -f "$TMP_DTS"
    umount -l "$MNT_CHK" 2>/dev/null || true
    [ -n "$LOOP_DEV" ] && losetup -d "$LOOP_DEV" 2>/dev/null || true
}
trap cleanup EXIT

pass() { echo "[PASS] $1"; }
fail() { echo "[FAIL] $1"; FAILS=$((FAILS + 1)); }

verify_dtb_leds_off() {
    local DTB_FILE="$1"
    local LABEL_REL="$2"
    TMP_DTS=$(mktemp /tmp/linuxbox-check-dtb.XXXXXX.dts)
    dtc -I dtb -O dts "$DTB_FILE" > "$TMP_DTS" 2>/dev/null || true
    if awk '
        /^[[:space:]]*gpio-leds[[:space:]]*\{/ || /compatible = "gpio-leds";/ { f=1 }
        f && /default-state = "off";/ { ok=1 }
        f && /^\t\};/ { f=0 }
        END { exit (ok ? 0 : 1) }
    ' "$TMP_DTS"; then
        pass "DTB $LABEL_REL gpio-leds default-state=off"
    else
        fail "DTB $LABEL_REL sem gpio-leds default-state=off"
    fi
}

MBR_SIG=$(dd if="$IMG_PATH" bs=1 skip=510 count=2 2>/dev/null | xxd -p || true)
[ "$MBR_SIG" = "55aa" ] && pass "MBR 55aa" || fail "MBR invalido ($MBR_SIG)"

IDB_SIG=$(dd if="$IMG_PATH" bs=512 skip=64 count=1 2>/dev/null | xxd -p -l 4 || true)
if [ "$IDB_SIG" = "3b8cdcfc" ] || [ "$IDB_SIG" = "524b3332" ]; then
    pass "Setor 64 IDB ($IDB_SIG)"
else
    fail "Setor 64 IDB invalido ($IDB_SIG)"
fi

FIT_SIG=$(dd if="$IMG_PATH" bs=512 skip=16384 count=1 2>/dev/null | xxd -p -l 4 || true)
[ "$FIT_SIG" != "00000000" ] && pass "Setor 16384 U-Boot ($FIT_SIG)" || fail "Setor 16384 vazio"

LOOP_DEV=$(losetup -Pf --show -r "$IMG_PATH")
udevadm settle 2>/dev/null || true
mkdir -p "$MNT_CHK"

mount -o ro "${LOOP_DEV}p1" "$MNT_CHK"
EXT_FILE="$MNT_CHK/extlinux/extlinux.conf"

if [ -f "$MNT_CHK/SYSTEM" ] && [ -f "$MNT_CHK/KERNEL" ]; then
    pass "Particao LibreELEC SYSTEM + KERNEL presente"
    if [ -f "$EXT_FILE" ]; then
        pass "extlinux.conf LibreELEC presente"
    else
        fail "extlinux.conf ausente na imagem LibreELEC"
    fi
    DTB_REL=$(awk 'tolower($1)=="fdt" {sub(/^\//, "", $2); print $2; exit}' "$EXT_FILE" 2>/dev/null || true)
    if [ -n "$DTB_REL" ] && [ -f "$MNT_CHK/$DTB_REL" ]; then
        verify_dtb_leds_off "$MNT_CHK/$DTB_REL" "$DTB_REL"
    elif [ -n "$DTB_REL" ] && [ -f "$MNT_CHK/dtb/$DTB_REL" ]; then
        verify_dtb_leds_off "$MNT_CHK/dtb/$DTB_REL" "dtb/$DTB_REL"
    else
        fail "DTB LibreELEC '$DTB_REL' nao encontrado em p1"
    fi
    umount "$MNT_CHK"
    if [ -b "${LOOP_DEV}p2" ]; then
        mount -o ro "${LOOP_DEV}p2" "$MNT_CHK"
        if [ -f "$MNT_CHK/.config/linuxbox/leds.conf" ] && [ -f "$MNT_CHK/.config/rc_maps.cfg" ]; then
            pass "LibreELEC .config/linuxbox/leds.conf + rc_maps.cfg presentes"
        else
            fail "LibreELEC .config/linuxbox/leds.conf ou rc_maps.cfg ausente"
        fi
        if [ -x "$MNT_CHK/.config/bin/led-ctl" ]; then
            pass "LibreELEC .config/bin/led-ctl executavel"
        else
            fail "LibreELEC .config/bin/led-ctl ausente ou sem permissao de execucao"
        fi
        umount "$MNT_CHK"
    fi
    echo "=== Resumo Auditoria (LibreELEC): $FAILS falha(s) ==="
    [ "$FAILS" -eq 0 ]
    exit $?
fi

if [ -b "${LOOP_DEV}p2" ]; then
    umount "$MNT_CHK"
    mount -o ro "${LOOP_DEV}p2" "$MNT_CHK"
fi

if [ -f "$EXT_FILE" ] && grep -q "video=HDMI-A-1:" "$EXT_FILE"; then
    pass "extlinux.conf + HDMI force"
else
    fail "extlinux.conf ausente ou sem video=HDMI-A-1:"
fi

DEFAULT_MODE=$(cat "$MNT_CHK/etc/linuxbox/default-mode" 2>/dev/null | tr -d ' \t\r\n' || echo "linuxtv")
if [ -f "$EXT_FILE" ] && grep -q "cma=" "$EXT_FILE" && grep -q "linuxbox.mode=" "$EXT_FILE"; then
    pass "extlinux.conf + cma + linuxbox.mode= (default=$DEFAULT_MODE)"
else
    fail "extlinux.conf sem cma= ou linuxbox.mode="
fi

if [ "$DEFAULT_MODE" = "linuxtv" ]; then
    if grep -q "LABEL LinuxTV_Kodi" "$EXT_FILE"; then
        pass "extlinux.conf contem LABEL LinuxTV_Kodi"
    else
        fail "extlinux.conf sem LABEL LinuxTV_Kodi"
    fi
elif [ "$DEFAULT_MODE" = "pcbox" ]; then
    if grep -q "LABEL PCBox_Desktop" "$EXT_FILE"; then
        pass "extlinux.conf contem LABEL PCBox_Desktop"
    else
        fail "extlinux.conf sem LABEL PCBox_Desktop"
    fi
elif [ "$DEFAULT_MODE" = "headless" ]; then
    if grep -q "LABEL LinuxBox_Core" "$EXT_FILE"; then
        pass "extlinux.conf contem LABEL LinuxBox_Core"
    else
        fail "extlinux.conf sem LABEL LinuxBox_Core"
    fi
fi

DTB_REL=$(awk '/^[[:space:]]*fdt[[:space:]]+/{sub(/^\//, "", $2); print $2; exit}' "$EXT_FILE" 2>/dev/null || true)
if [ -n "$DTB_REL" ] && [ -f "$MNT_CHK/$DTB_REL" ]; then
    verify_dtb_leds_off "$MNT_CHK/$DTB_REL" "$DTB_REL"
    if awk '
        /hdmi@200a0000/ { f=1 }
        f && /status =/ { if ($0 ~ /"okay"/) ok=1; f=0 }
        f && /^\t\};/ { f=0 }
        END { exit (ok ? 0 : 1) }
    ' "$TMP_DTS"; then
        pass "DTB $DTB_REL HDMI okay"
    else
        fail "DTB $DTB_REL sem hdmi@200a0000 status=okay"
    fi
else
    fail "DTB $DTB_REL nao encontrado na imagem"
fi

if [ -f "$MNT_CHK/etc/linuxbox/ir-actions.json" ]; then
    pass "SSOT IR actions (/etc/linuxbox/ir-actions.json) presente"
else
    fail "/etc/linuxbox/ir-actions.json ausente"
fi

if [ -f "$MNT_CHK/etc/linuxbox/constants.json" ] && [ -f "$MNT_CHK/etc/linuxbox/i18n.json" ]; then
    pass "SSOT constants.json e i18n.json presentes"
else
    fail "/etc/linuxbox/constants.json ou i18n.json ausente"
fi

if [ -x "$MNT_CHK/usr/local/bin/hw-probe" ]; then
    pass "Multi-ARM /usr/local/bin/hw-probe executavel"
else
    fail "/usr/local/bin/hw-probe ausente ou sem permissao de execucao"
fi

if grep -q "^HandlePowerKey=ignore" "$MNT_CHK/etc/elogind/logind.conf.d/10-linuxbox-power.conf" 2>/dev/null; then
    pass "elogind HandlePowerKey=ignore configurado"
else
    fail "10-linuxbox-power.conf sem HandlePowerKey=ignore"
fi

if [ "$DEFAULT_MODE" = "linuxtv" ]; then
    if [ -x "$MNT_CHK/usr/local/bin/mode-switch" ] && [ -x "$MNT_CHK/usr/local/bin/linuxtv-setup" ]; then
        pass "Scripts LinuxTV (mode-switch + linuxtv-setup) presentes e executaveis"
    else
        fail "Scripts LinuxTV ausentes ou sem permissao de execucao"
    fi
fi

grep -q "^box:" "$MNT_CHK/etc/passwd" 2>/dev/null && pass "Usuario box em /etc/passwd" || fail "Usuario box ausente"

if grep -qE "^vm\.swappiness=" "$MNT_CHK/etc/sysctl.conf" 2>/dev/null && grep -q "vm.oom_kill_allocating_task=0" "$MNT_CHK/etc/sysctl.conf" 2>/dev/null; then
    pass "sysctl zRAM + oom_kill_allocating_task=0"
else
    fail "sysctl sem vm.swappiness ou vm.oom_kill_allocating_task=0"
fi

if grep -q "/usr/local/bin/autologin" "$MNT_CHK/etc/inittab" 2>/dev/null; then
    pass "inittab usa /usr/local/bin/autologin"
else
    fail "inittab sem /usr/local/bin/autologin"
fi

if [ -x "$MNT_CHK/usr/local/bin/start-desktop" ]; then
    if [ -f "$MNT_CHK/etc/firefox/policies/policies.json" ] && [ -x "$MNT_CHK/usr/local/bin/open-url" ] && grep -q "dbus-run-session" "$MNT_CHK/etc/linuxbox/xinitrc" 2>/dev/null; then
        pass "PCBox browser policies + open-url + dbus-run-session"
    else
        fail "Arquivos criticos do PCBox ausentes"
    fi
fi

if { [ -L "$MNT_CHK/etc/runlevels/boot/box-performance" ] || [ -e "$MNT_CHK/etc/runlevels/boot/box-performance" ]; } && [ -x "$MNT_CHK/etc/init.d/box-performance" ] && [ ! -L "$MNT_CHK/etc/runlevels/default/box-performance" ] && [ ! -e "$MNT_CHK/etc/runlevels/default/box-performance" ]; then
    pass "OpenRC box-performance apenas em boot"
else
    fail "Conflito OpenRC em box-performance"
fi

LEGACY_COUNT=$(find "$MNT_CHK/usr/local/bin" "$MNT_CHK/etc/init.d" -maxdepth 1 -name "btv-*" 2>/dev/null | wc -l | tr -d ' ')
if [ "${LEGACY_COUNT:-0}" -eq 0 ]; then
    pass "Zero scripts legados btv-* presentes"
else
    fail "Encontrados $LEGACY_COUNT scripts legados btv-*"
fi

echo "=== Resumo Auditoria: $FAILS falha(s) ==="
[ "$FAILS" -eq 0 ]
