#!/bin/sh
set -u
umask 022
export PATH="/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
STAGE="/tmp/linuxbox_ota/rootfs"
LOCK_DIR="/run/linuxbox-ota.lock"
LINUXBOX_USER="__USER__"
LINUXBOX_HOST="__HOSTNAME__"
HOST_EPOCH="__HOST_EPOCH__"
HOST_UTC="__HOST_UTC__"
SKIP_PKGS="__SKIP_PKGS__"
DO_BACKUP="__DO_BACKUP__"
FORCE_X_RESTART="__FORCE_X__"
HAS_LINUXTV="__HAS_LINUXTV__"
DELTA_MODE="__DELTA_MODE__"
DELTA_RUN_PKGS="__DELTA_RUN_PKGS__"
DELTA_RESTART_DAEMONS="__DELTA_RESTART_DAEMONS__"
DELTA_RELOAD_LINUXTV="__DELTA_RELOAD_LINUXTV__"
DELTA_RELOAD_DESKTOP="__DELTA_RELOAD_DESKTOP__"
LINUXBOX_CMA_MB="__CMA_MB__"

cleanup_ota() {
    rm -rf "$LOCK_DIR" /tmp/linuxbox_ota /run/linuxbox-kodi-restart 2>/dev/null || true
}
trap cleanup_ota EXIT

if ! mkdir "$LOCK_DIR" 2>/dev/null; then
    OLD_PID=$(cat "$LOCK_DIR/pid" 2>/dev/null || true)
    if [ -n "$OLD_PID" ] && kill -0 "$OLD_PID" 2>/dev/null; then
        echo "[OTA_LOCK_BUSY] another OTA process is running (pid=$OLD_PID)" >&2
        exit 1
    fi
    rm -rf "$LOCK_DIR" 2>/dev/null || true
    mkdir "$LOCK_DIR"
fi
echo "$$" > "$LOCK_DIR/pid"

ps_all() {
    ps -eo "$@" 2>/dev/null || ps -o "$@" 2>/dev/null
}

link_runlevel_services() {
    rl="$1"
    shift
    for svc in "$@"; do
        [ -f "/etc/init.d/$svc" ] && ln -sf "/etc/init.d/$svc" "/etc/runlevels/$rl/$svc" 2>/dev/null || true
    done
}

touch_utc_stamp() {
    ts="$1"
    shift
    for target in "$@"; do
        [ -e "$target" ] || [ -L "$target" ] || continue
        TZ=UTC touch -h -t "$ts" "$target" 2>/dev/null || TZ=UTC touch -t "$ts" "$target" 2>/dev/null || true
    done
}

sync_openrc_clockless_deptree() {
    for d in /etc/init.d /etc/runlevels /etc/conf.d /etc/rc.conf.d /etc/local.d; do
        [ -d "$d" ] || continue
        find "$d" -exec sh -c 'TZ=UTC touch -h -t 197001010000.01 "$@" 2>/dev/null || TZ=UTC touch -t 197001010000.01 "$@" 2>/dev/null || true' _ {} +
    done
    touch_utc_stamp 197001010000.01 /etc/rc.conf /etc/conf.d/rc /etc/fstab /etc/pulse/system.pa
    rm -f /var/cache/rc/deptree /var/cache/rc/depconfig /run/openrc/deptree /run/openrc/depconfig /run/openrc/clock-skewed 2>/dev/null || true
    /sbin/rc-update -u >/dev/null 2>&1 || /usr/libexec/rc/bin/rc-depend -u >/dev/null 2>&1 || true
    if [ -r /run/openrc/depconfig ]; then
        while IFS= read -r dep_path || [ -n "$dep_path" ]; do
            [ -n "$dep_path" ] && touch_utc_stamp 197001010000.01 "$dep_path"
        done < /run/openrc/depconfig
    fi
    mkdir -p /var/cache/rc 2>/dev/null || true
    [ -f /run/openrc/deptree ] && cp -f /run/openrc/deptree /var/cache/rc/deptree 2>/dev/null || true
    [ -f /run/openrc/depconfig ] && cp -f /run/openrc/depconfig /var/cache/rc/depconfig 2>/dev/null || true
    touch_utc_stamp 197001010000.02 /run/openrc/deptree /run/openrc/depconfig /var/cache/rc/deptree /var/cache/rc/depconfig
    rm -f /run/openrc/clock-skewed 2>/dev/null || true
    if [ "$(date +%s 2>/dev/null || echo 0)" -ge 1735689600 ]; then
        mkdir -p /var/lib/misc 2>/dev/null || true
        touch /var/lib/misc/openrc-shutdowntime 2>/dev/null || true
    fi
}

stop_kodi_gracefully() {
    wait_steps="${1:-4}"
    pgrep -x kodi-gbm >/dev/null 2>&1 || pgrep -x kodi.bin >/dev/null 2>&1 || return 0
    [ -x /usr/local/bin/linuxbox-daemon ] && /usr/local/bin/linuxbox-daemon kodi-graceful-stop --timeout-ms 7000 >/dev/null 2>&1 || true
    pgrep -x kodi-gbm >/dev/null 2>&1 || pgrep -x kodi.bin >/dev/null 2>&1 || return 0
    pkill -TERM -x kodi-gbm 2>/dev/null || true
    pkill -TERM -x kodi.bin 2>/dev/null || true
    step=0
    while [ "$step" -lt "$wait_steps" ]; do
        pgrep -x kodi-gbm >/dev/null 2>&1 || pgrep -x kodi.bin >/dev/null 2>&1 || break
        sleep 0.5
        step=$((step + 1))
    done
    pkill -KILL -x kodi-gbm 2>/dev/null || true
    pkill -KILL -x kodi.bin 2>/dev/null || true
}

ensure_cyber_wallpaper() {
    bg_path="/usr/share/backgrounds/linuxbox_cyber_hd.ppm"
    if [ -s /usr/share/backgrounds/nura_cyber_hd.ppm ] && [ ! -s "$bg_path" ]; then
        mv -f /usr/share/backgrounds/nura_cyber_hd.ppm "$bg_path" 2>/dev/null || true
    fi
    if [ -x /usr/local/bin/linuxbox-wallpaper ] && { [ ! -s "$bg_path" ] || [ /usr/local/bin/linuxbox-wallpaper -nt "$bg_path" ]; }; then
        /usr/local/bin/linuxbox-wallpaper "$bg_path" 2>/dev/null || true
    fi
    chmod 644 "$bg_path" 2>/dev/null || true
}

WAS_LINUXTV=0
CUR_MODE=$(cat /run/linuxbox-session-mode /run/btv-session-mode 2>/dev/null | head -n1 | tr -d ' \t\r\n')
if [ "$CUR_MODE" = "linuxtv" ] || pidof kodi-gbm >/dev/null 2>&1 || pidof kodi.bin >/dev/null 2>&1; then
    WAS_LINUXTV=1
fi

for g in /sys/devices/system/cpu/cpu*/cpufreq/scaling_governor; do
    [ -f "$g" ] && echo "performance" > "$g" 2>/dev/null || true
done

mount -o remount,rw / 2>/dev/null || true

mkdir -p /var/backups/linuxbox
if [ -s /var/backups/btv/emmc_bootloader_4mb_orig.img ] && [ ! -s /var/backups/linuxbox/emmc_bootloader_4mb_orig.img ]; then
    cp -p /var/backups/btv/emmc_bootloader_4mb_orig.img /var/backups/linuxbox/emmc_bootloader_4mb_orig.img 2>/dev/null || true
fi

if [ "$DO_BACKUP" -eq 1 ]; then
    BACKUP_PATH="/var/backups/linuxbox/pre_$(date -u +%Y%m%d_%H%M%S 2>/dev/null || echo 0).tar.gz"
    ITEMS=""
    # shellcheck disable=SC2043
    for p in __BACKUP_ITEMS__; do
        [ -e "/$p" ] && ITEMS="$ITEMS $p"
    done
    if [ -n "$ITEMS" ]; then
        # shellcheck disable=SC2086
        tar -czf "$BACKUP_PATH" -C / $ITEMS 2>/dev/null || true
        echo "[OTA_BACKUP_PATH] $BACKUP_PATH"
    fi
    ls -1t /var/backups/linuxbox/pre_*.tar.gz /var/backups/btv/pre_*.tar.gz 2>/dev/null | {
        BCOUNT=0
        while IFS= read -r bf; do
            BCOUNT=$((BCOUNT + 1))
            [ "$BCOUNT" -gt 3 ] && rm -f "$bf" 2>/dev/null || true
        done
    }
fi

# shellcheck disable=SC2043
for bmod in __BLACKLIST_MODS__; do
    rmmod "$bmod" 2>/dev/null || modprobe -r "$bmod" 2>/dev/null || true
done
if [ "$DELTA_MODE" -eq 0 ] || [ "$DELTA_RESTART_DAEMONS" -eq 1 ]; then
    for pfile in /run/btv-led-ctl.pid /run/btv-web-hub.pid /run/linuxbox-led-ctl.pid /run/linuxbox-web-hub.pid /run/linuxbox-ir-mouse.pid; do
        start-stop-daemon --stop --pidfile "$pfile" 2>/dev/null || true
    done
    for old_svc in btv-ir-remote btv-boot-ready btv-performance btv-leds-early ir-remote boot-ready; do
        [ -x "/etc/init.d/$old_svc" ] && "/etc/init.d/$old_svc" stop >/dev/null 2>&1 || true
    done
fi

echo ">>> [1/6] Installing binaries and scripts in /usr/local/bin..."
mkdir -p /usr/local/bin /usr/local/lib /usr/local/src/linuxbox /etc/linuxbox /etc/init.d /etc/conf.d /etc/security/limits.d /etc/profile.d /etc/elogind/logind.conf.d /etc/X11/xorg.conf.d /etc/firefox/policies /etc/rc_keymaps /etc/modprobe.d /etc/modules-load.d /etc/udev/rules.d /etc/NetworkManager/conf.d /etc/NetworkManager/system-connections /etc/polkit-1/rules.d /etc/chrony /etc/nftables.d /var/lib/chrony /var/lib/misc /etc/dnsmasq.d /etc/sudoers.d /usr/share/backgrounds
if [ -f "$STAGE/usr/local/bin/linuxbox-daemon" ]; then
    rm -f /usr/local/bin/linuxbox-daemon 2>/dev/null || true
fi
[ -d "$STAGE/usr/local/bin" ] && cp -R -f "$STAGE/usr/local/bin/." /usr/local/bin/ 2>/dev/null || true
if [ -d "$STAGE/usr/local/src/linuxbox" ]; then
    cp -R -f "$STAGE/usr/local/src/linuxbox/." /usr/local/src/linuxbox/ 2>/dev/null || true
    chown -R root:root /usr/local/src/linuxbox 2>/dev/null || true
    chmod 644 /usr/local/src/linuxbox/* 2>/dev/null || true
fi
for lb_bin in account-hub appliance-ctl autologin enter-loader expand-rootfs hdmi-init hw-probe ir-mouse-daemon irq-balance led-ctl linuxbox-control linuxbox-daemon linuxbox-perf-hud linuxtv-init linuxtv-setup mode-switch open-url start-desktop start-linuxtv streaming-validator theme-switcher tty-splash web-hub; do
    [ -e "/usr/local/bin/$lb_bin" ] && chown root:root "/usr/local/bin/$lb_bin" && chmod 755 "/usr/local/bin/$lb_bin" 2>/dev/null || true
done
if [ -f /usr/local/lib/libbtv-wvcompat.so ] && [ ! -e /usr/local/lib/liblinuxbox-wvcompat.so ]; then
    ln -sfn /usr/local/lib/libbtv-wvcompat.so /usr/local/lib/liblinuxbox-wvcompat.so 2>/dev/null || true
fi
if [ -d /usr/local/lib/btv-ffmpeg-v4l2request ] && [ ! -e /usr/local/lib/linuxbox-ffmpeg-v4l2request ]; then
    ln -sfn /usr/local/lib/btv-ffmpeg-v4l2request /usr/local/lib/linuxbox-ffmpeg-v4l2request 2>/dev/null || true
fi
rm -f /usr/local/bin/btv-* /usr/local/bin/settings-gui /usr/local/bin/app-menu 2>/dev/null || true

if { [ "$DELTA_MODE" -eq 0 ] || [ -f "$STAGE/usr/local/bin/expand-rootfs" ]; } && [ -x /usr/local/bin/expand-rootfs ]; then
    /usr/local/bin/expand-rootfs 2>/dev/null || true
fi

echo ">>> [2/6] Applying SSOT configs (runtime.env, leds.conf, ir-actions.json, asound.conf, X11, desktop)..."
echo "$LINUXBOX_HOST" > /etc/hostname
hostname "$LINUXBOX_HOST" 2>/dev/null || true
cp -R -f "$STAGE/etc/linuxbox/." /etc/linuxbox/ 2>/dev/null || true
cp -R -f "$STAGE/etc/firefox/." /etc/firefox/ 2>/dev/null || true
cp -R -f "$STAGE/etc/X11/." /etc/X11/ 2>/dev/null || true
cp -R -f "$STAGE/etc/rc_keymaps/." /etc/rc_keymaps/ 2>/dev/null || true
cp -R -f "$STAGE/etc/modprobe.d/." /etc/modprobe.d/ 2>/dev/null || true
cp -R -f "$STAGE/etc/modules-load.d/." /etc/modules-load.d/ 2>/dev/null || true
cp -R -f "$STAGE/etc/udev/." /etc/udev/ 2>/dev/null || true
if { [ "$DELTA_MODE" -eq 0 ] || [ -d "$STAGE/etc/udev" ]; } && command -v udevadm >/dev/null 2>&1; then
    udevadm control --reload-rules >/dev/null 2>&1 || true
    udevadm trigger --subsystem-match=input >/dev/null 2>&1 || true
fi
cp -R -f "$STAGE/etc/NetworkManager/." /etc/NetworkManager/ 2>/dev/null || true
rm -f /etc/NetworkManager/conf.d/10-btv-wifi.conf \
      /etc/NetworkManager/conf.d/10-btv-wifi-dhcp.conf \
      /etc/NetworkManager/system-connections/btv-eth0.nmconnection \
      /etc/nftables.d/60_btv_appliance.nft \
      /etc/modprobe.d/btv-rk3229.conf \
      /etc/modules-load.d/btv-rk3229.conf \
      /etc/modprobe.d/linuxbox-rk3229.conf \
      /etc/modules-load.d/linuxbox-rk3229.conf \
      /etc/X11/xorg.conf.d/20-rockchip-display.conf \
      /etc/polkit-1/rules.d/50-btv-desktop.rules 2>/dev/null || true
if [ -f /etc/modprobe.d/blacklist-uio.conf ] && ! grep -q "ssv6051" /etc/modprobe.d/linuxbox.conf 2>/dev/null; then
    sed -i '/ssv6051/d' /etc/modprobe.d/blacklist-uio.conf 2>/dev/null || true
fi
chmod 644 /lib/firmware/ssv6051-* 2>/dev/null || true
[ -s /etc/linuxbox/runtime.env ] && rm -rf /etc/btv 2>/dev/null || true
[ -d "$STAGE/etc/polkit-1/rules.d" ] && cp -R -f "$STAGE/etc/polkit-1/rules.d/." /etc/polkit-1/rules.d/ 2>/dev/null || true
[ -d "$STAGE/etc/elogind/logind.conf.d" ] && cp -R -f "$STAGE/etc/elogind/logind.conf.d/." /etc/elogind/logind.conf.d/ 2>/dev/null || true
cp -R -f "$STAGE/etc/chrony/." /etc/chrony/ 2>/dev/null || true
[ -d "$STAGE/etc/nftables.d" ] && cp -R -f "$STAGE/etc/nftables.d/." /etc/nftables.d/ 2>/dev/null || true
cp -R -f "$STAGE/etc/conf.d/." /etc/conf.d/ 2>/dev/null || true
[ -d "$STAGE/etc/security/limits.d" ] && cp -R -f "$STAGE/etc/security/limits.d/." /etc/security/limits.d/ 2>/dev/null || true
[ -d "$STAGE/etc/profile.d" ] && cp -R -f "$STAGE/etc/profile.d/." /etc/profile.d/ 2>/dev/null || true
cp -R -f "$STAGE/etc/sysctl.conf" /etc/sysctl.conf 2>/dev/null || true
[ -f "$STAGE/etc/asound.conf" ] && cp -f "$STAGE/etc/asound.conf" /etc/asound.conf 2>/dev/null || true
[ -d "$STAGE/usr/share/pixmaps" ] && cp -R -f "$STAGE/usr/share/pixmaps/." /usr/share/pixmaps/ 2>/dev/null || true
[ "$DELTA_MODE" -eq 0 ] && [ -d "$STAGE/usr/share/applications" ] && rm -f /usr/share/applications/*-linuxbox-*.desktop 2>/dev/null || true
[ -d "$STAGE/usr/share/applications" ] && cp -R -f "$STAGE/usr/share/applications/." /usr/share/applications/ 2>/dev/null || true
rm -f /usr/share/applications/*-nura-*.desktop /usr/share/pixmaps/nura_*.svg 2>/dev/null || true

chown -R root:root /etc/linuxbox /etc/X11 /etc/firefox /etc/chrony /etc/nftables.d /etc/NetworkManager/system-connections /etc/polkit-1/rules.d /etc/elogind/logind.conf.d /etc/security/limits.d /etc/profile.d 2>/dev/null || true
chown root:root /etc/asound.conf /etc/sysctl.conf /etc/NetworkManager/conf.d/10-linuxbox-wifi.conf /etc/modprobe.d/linuxbox.conf /etc/modules-load.d/linuxbox.conf 2>/dev/null || true
chmod 700 /etc/NetworkManager/system-connections 2>/dev/null || true
chmod 600 /etc/NetworkManager/system-connections/*.nmconnection 2>/dev/null || true
chmod 644 /etc/linuxbox/leds.conf /etc/linuxbox/runtime.env /etc/linuxbox/constants.json /etc/linuxbox/i18n.json /etc/linuxbox/linuxbox-leds-overlay.dts /etc/linuxbox/ir-actions.json /etc/linuxbox/irq-policy.conf /etc/linuxbox/default-mode /etc/linuxbox/manifest.json /etc/linuxbox/profiles.json /etc/linuxbox/sources.json /etc/modprobe.d/linuxbox.conf /etc/modules-load.d/linuxbox.conf /etc/chrony/chrony.conf /etc/nftables.d/60_linuxbox_appliance.nft /etc/NetworkManager/conf.d/10-linuxbox-wifi.conf /etc/polkit-1/rules.d/*.rules /etc/elogind/logind.conf.d/*.conf /etc/security/limits.d/*.conf /etc/profile.d/*.sh /etc/asound.conf /etc/sysctl.conf /etc/locale.conf /etc/vconsole.conf 2>/dev/null || true
chmod 755 /etc/X11 /etc/X11/xorg.conf.d /etc/linuxbox /etc/linuxbox/xinitrc /etc/firefox /etc/firefox/policies \
          /etc/init.d /etc/udev /etc/udev/rules.d /etc/rc_keymaps /etc/modprobe.d \
          /etc/modules-load.d /etc/NetworkManager /etc/NetworkManager/conf.d /etc/polkit-1 /etc/polkit-1/rules.d /etc/elogind /etc/elogind/logind.conf.d /etc/security /etc/security/limits.d /etc/profile.d /etc/chrony /etc/nftables.d /etc/conf.d \
          /usr/local/bin /usr/share/pixmaps /usr/share/applications /usr/share/backgrounds 2>/dev/null || true

ensure_cyber_wallpaper
[ -x /usr/local/bin/theme-switcher ] && /usr/local/bin/theme-switcher --ensure-only >/dev/null 2>&1 || true
chmod -R a+rX /usr/share/e16/themes 2>/dev/null || true

if [ -x /usr/local/bin/linuxbox-daemon ]; then
    /usr/local/bin/linuxbox-daemon led-ctl --busy >/dev/null 2>&1 || true
fi

if ! grep -q "^$LINUXBOX_USER:" /etc/passwd 2>/dev/null; then
    if grep -q "^tvbox:" /etc/passwd 2>/dev/null; then
        sed -i "s|^tvbox:|${LINUXBOX_USER}:|g; s|/home/tvbox|/home/${LINUXBOX_USER}|g" /etc/passwd 2>/dev/null || true
        [ -f /etc/shadow ] && sed -i "s|^tvbox:|${LINUXBOX_USER}:|g" /etc/shadow 2>/dev/null || true
        [ -f /etc/group ] && sed -i "s|tvbox|${LINUXBOX_USER}|g" /etc/group 2>/dev/null || true
    elif command -v adduser >/dev/null 2>&1; then
        adduser -D -s /bin/sh "$LINUXBOX_USER" 2>/dev/null || true
    fi
fi
if command -v addgroup >/dev/null 2>&1; then
    for grp in wheel video audio input plugdev netdev; do
        addgroup "$LINUXBOX_USER" "$grp" >/dev/null 2>&1 || true
    done
elif command -v usermod >/dev/null 2>&1; then
    usermod -aG video,audio,input,plugdev,netdev "$LINUXBOX_USER" >/dev/null 2>&1 || true
fi

mkdir -p "/home/$LINUXBOX_USER/.config/linuxbox"
for cfgf in accounts.json ytfree.json; do
    if [ -f "/home/$LINUXBOX_USER/.config/btv/$cfgf" ] && [ ! -f "/home/$LINUXBOX_USER/.config/linuxbox/$cfgf" ]; then
        cp -p "/home/$LINUXBOX_USER/.config/btv/$cfgf" "/home/$LINUXBOX_USER/.config/linuxbox/$cfgf" 2>/dev/null || true
    fi
done
[ "$DELTA_MODE" -eq 0 ] && [ -d "$STAGE/home/$LINUXBOX_USER/Desktop" ] && rm -f "/home/$LINUXBOX_USER/Desktop/"*-linuxbox-*.desktop 2>/dev/null || true
[ -d "$STAGE/home/$LINUXBOX_USER" ] && cp -R -f "$STAGE/home/$LINUXBOX_USER/." "/home/$LINUXBOX_USER/" 2>/dev/null || true
rm -f "/home/$LINUXBOX_USER/Desktop/"*-nura-*.desktop 2>/dev/null || true
[ -d "$STAGE/root" ] && cp -R -f "$STAGE/root/." /root/ 2>/dev/null || true
chmod +x "/home/$LINUXBOX_USER/.xinitrc" /root/.xinitrc 2>/dev/null || true
chmod 600 "/home/$LINUXBOX_USER/.config/linuxbox/accounts.json" 2>/dev/null || true

rm -f "/etc/sudoers.d/$LINUXBOX_USER" 2>/dev/null || true
mkdir -p /etc/sudoers.d
cat << EOF_SUDO_APP > /etc/sudoers.d/linuxbox-appliance
Cmnd_Alias LINUXBOX_APPLIANCE = /usr/local/bin/mode-switch, /usr/local/bin/mode-switch *, /usr/local/bin/hdmi-init, /usr/local/bin/led-ctl, /usr/local/bin/led-ctl *, /usr/local/bin/linuxbox-daemon led-ctl *, /usr/local/bin/linuxbox-daemon hw-probe *, /usr/local/bin/linuxbox-daemon ir-daemon *, /usr/local/bin/linuxbox-daemon perf-hud *, /usr/local/bin/linuxbox-daemon display-ctl *, /usr/local/bin/linuxbox-daemon wifi-ctl *, /usr/local/bin/linuxbox-daemon cast-ctl *, /usr/local/bin/linuxbox-daemon settings-ctl *, /usr/local/bin/linuxbox-daemon session-ctl *, /usr/local/bin/linuxbox-daemon input-bridge --send *, /usr/local/bin/linuxbox-daemon auth-ctl --status, /usr/local/bin/appliance-ctl *, /sbin/reboot, /sbin/reboot loader, /sbin/poweroff
$LINUXBOX_USER ALL=(root) NOPASSWD: LINUXBOX_APPLIANCE
EOF_SUDO_APP
printf '%%wheel ALL=(ALL:ALL) ALL\n' > /etc/sudoers.d/linuxbox-admin
chmod 440 /etc/sudoers.d/linuxbox-appliance /etc/sudoers.d/linuxbox-admin 2>/dev/null || true

USER_UID=$(id -u "$LINUXBOX_USER" 2>/dev/null || id -u)
USER_GID=$(id -g "$LINUXBOX_USER" 2>/dev/null || id -g)
rm -f /tmp/linuxbox-kodi-action*.json /tmp/linuxbox-active-qr.json /tmp/linuxbox-account-autofill.json /run/linuxbox_standby_hold 2>/dev/null || true
mkdir -p /tmp/linuxbox-kodi-ipc 2>/dev/null || true
chown "${USER_UID}:${USER_GID}" /tmp/linuxbox-kodi-ipc 2>/dev/null || true
chmod 755 /tmp/linuxbox-kodi-ipc 2>/dev/null || true
NEED_X_RESTART="$FORCE_X_RESTART"
WM_OWNER=$(ps_all user,args | awk '/(e16|tint2)/ && !/awk/ {print $1; exit}')
if [ -n "$WM_OWNER" ] && [ "$WM_OWNER" != "$LINUXBOX_USER" ]; then
    NEED_X_RESTART=1
fi
if [ "$WAS_LINUXTV" -eq 0 ]; then
    TTY1_ROOT=$(ps_all user,tty,args | awk '$1=="root" && ($2=="tty1" || $2=="/dev/tty1") && $3 ~ /(^|\/)(sh|ash|bash)$/ && $0 !~ /btv-autologin|autologin|startx|xinit/ {print $1; exit}')
    if [ -n "$TTY1_ROOT" ]; then
        NEED_X_RESTART=1
    fi
    if ! pidof e16 >/dev/null 2>&1 && ! pidof Xorg >/dev/null 2>&1 && [ -x /usr/local/bin/start-desktop ]; then
        NEED_X_RESTART=1
    fi
    if [ -f "/home/$LINUXBOX_USER/.Xauthority" ] && [ "$(stat -c '%u' "/home/$LINUXBOX_USER/.Xauthority" 2>/dev/null || echo "$USER_UID")" -ne "$USER_UID" ]; then
        NEED_X_RESTART=1
    fi
fi
if [ "$DELTA_MODE" -eq 0 ] || [ -d "$STAGE/home/$LINUXBOX_USER" ]; then
    find "/home/$LINUXBOX_USER" -maxdepth 3 \( ! -user "$USER_UID" -o ! -group "$USER_GID" \) -exec chown "${USER_UID}:${USER_GID}" {} + 2>/dev/null || true
fi
[ -d "/home/$LINUXBOX_USER/.ssh" ] && chmod 700 "/home/$LINUXBOX_USER/.ssh" && chmod 600 "/home/$LINUXBOX_USER/.ssh/authorized_keys" 2>/dev/null || true
[ -d "/root/.ssh" ] && chmod 700 "/root/.ssh" && chmod 600 "/root/.ssh/authorized_keys" 2>/dev/null || true

# Lock direct root password login cleanly and harden sshd when SSH keys are enrolled.
if [ "$DELTA_MODE" -eq 0 ] || [ ! -s /etc/ssh/sshd_config.d/50-linuxbox-hardening.conf ] || [ -d "$STAGE/home/$LINUXBOX_USER/.ssh" ] || [ -d "$STAGE/root/.ssh" ]; then
    command -v passwd >/dev/null 2>&1 && passwd -l root >/dev/null 2>&1 || true
    if [ -d /etc/ssh ] && [ -x /usr/sbin/sshd ]; then
        mkdir -p /etc/ssh/sshd_config.d
        SSHD_HARDEN="/etc/ssh/sshd_config.d/50-linuxbox-hardening.conf"
        SSHD_TMP="/tmp/lb_sshd_harden.tmp"
        {
            echo "PermitRootLogin prohibit-password"
            echo "PubkeyAuthentication yes"
            echo "MaxAuthTries 3"
            echo "X11Forwarding no"
            if [ -s "/home/$LINUXBOX_USER/.ssh/authorized_keys" ] || [ -s "/root/.ssh/authorized_keys" ]; then
                echo "PasswordAuthentication no"
                echo "KbdInteractiveAuthentication no"
            fi
        } > "$SSHD_TMP"
        if [ ! -f "$SSHD_HARDEN" ] || ! cmp -s "$SSHD_TMP" "$SSHD_HARDEN"; then
            mv -f "$SSHD_TMP" "$SSHD_HARDEN"
            chmod 600 "$SSHD_HARDEN"
            if /usr/sbin/sshd -t 2>/dev/null; then
                rc-service sshd reload >/dev/null 2>&1 || { [ -r /run/sshd.pid ] && kill -HUP "$(cat /run/sshd.pid 2>/dev/null)" 2>/dev/null; } || true
            else
                rm -f "$SSHD_HARDEN"
            fi
        else
            rm -f "$SSHD_TMP"
        fi
    fi
fi

if command -v apk >/dev/null 2>&1; then
    echo ">>> [3/6] Configuring Alpine + OpenRC repositories..."
    cp -R -f "$STAGE/etc/init.d/." /etc/init.d/ 2>/dev/null || true
    for svc in leds-early box-performance ir-remote boot-ready; do
        [ -f "/etc/init.d/$svc" ] && chown root:root "/etc/init.d/$svc" && chmod +x "/etc/init.d/$svc" 2>/dev/null || true
    done
    chmod 755 /etc/init.d 2>/dev/null || true
    [ -f /etc/inittab ] && sed -i 's|^tty1::respawn:.*|tty1::respawn:/sbin/getty -n -l /usr/local/bin/autologin 38400 tty1 linux|g' /etc/inittab 2>/dev/null || true
    kill -HUP 1 2>/dev/null || true

    rm -f /etc/runlevels/boot/hwclock /etc/runlevels/boot/postmarketos-zram-swap /etc/runlevels/default/postmarketos-zram-swap \
          /etc/runlevels/boot/zram-init /etc/runlevels/default/zram-init /etc/runlevels/default/alsa \
          /etc/runlevels/default/swapfile /etc/runlevels/default/box-performance /etc/runlevels/default/dbus \
          /etc/runlevels/boot/leds-early /etc/runlevels/default/leds-early \
          /etc/runlevels/sysinit/boot-ready /etc/runlevels/boot/boot-ready \
          /etc/runlevels/sysinit/btv-* /etc/runlevels/boot/btv-* /etc/runlevels/default/btv-* \
          /etc/init.d/btv-leds-early /etc/init.d/btv-performance /etc/init.d/btv-ir-remote /etc/init.d/btv-boot-ready \
          /etc/init.d/zram-init /etc/init.d/postmarketos-zram-swap 2>/dev/null || true

    mkdir -p /etc/modprobe.d 2>/dev/null || true
    printf 'options zram num_devices=1\n' > /etc/modprobe.d/zram.conf 2>/dev/null || true
    if [ -d /usr/lib/firefox-esr/distribution ] && [ -f /etc/firefox/policies/policies.json ]; then
        ln -sf /etc/firefox/policies/policies.json /usr/lib/firefox-esr/distribution/policies.json 2>/dev/null || true
    fi

    for bloat in sleep-inhibitor haveged mpd shairport-sync mosquitto dnsmasq routewrangler nftables logbookd; do
        # shellcheck disable=SC2194
        case " __SVC_DEFAULT__ " in
            *" $bloat "*) ;;
            *)
                [ -x "/etc/init.d/$bloat" ] && rc-service "$bloat" stop >/dev/null 2>&1 || true
                [ -x "/etc/init.d/$bloat" ] && rc-service "$bloat" zap >/dev/null 2>&1 || true
                pkill -x "$bloat" 2>/dev/null || true
                rm -f "/etc/runlevels/default/$bloat" "/etc/runlevels/boot/$bloat" "/etc/runlevels/sysinit/$bloat" \
                      "/run/openrc/started/$bloat" "/run/openrc/crashed/$bloat" 2>/dev/null || true
                ;;
        esac
    done

    mkdir -p /etc/runlevels/sysinit /etc/runlevels/boot /etc/runlevels/default
    link_runlevel_services sysinit __SVC_SYSINIT__
    link_runlevel_services boot __SVC_BOOT__
    link_runlevel_services default __SVC_DEFAULT__
    if ! ls /sys/class/bluetooth/hci* >/dev/null 2>&1; then
        [ -x /etc/init.d/bluetooth ] && rc-service bluetooth stop >/dev/null 2>&1 || true
        rm -f /etc/runlevels/default/bluetooth /etc/runlevels/boot/bluetooth 2>/dev/null || true
    fi
    if [ -f /etc/rc.conf ] && ! grep -q '^rc_parallel="YES"' /etc/rc.conf 2>/dev/null; then
        if grep -qE '^#?rc_parallel=' /etc/rc.conf; then
            sed -i -E 's|^#?rc_parallel=.*|rc_parallel="YES"|' /etc/rc.conf 2>/dev/null || true
        else
            printf '\nrc_parallel="YES"\n' >> /etc/rc.conf 2>/dev/null || true
        fi
    fi

    # shellcheck disable=SC2194
    case " __SVC_DEFAULT__ " in
        *" networkmanager "*)
            rm -f /etc/runlevels/default/dhcpcd /etc/runlevels/boot/dhcpcd \
                  /etc/runlevels/default/networking /etc/runlevels/boot/networking 2>/dev/null || true
            killall -KILL dhcpcd >/dev/null 2>&1 || true
            rm -rf /run/dhcpcd 2>/dev/null || true
            if ip -4 addr show dev eth0 2>/dev/null | grep -qE 'inet (10\.|172\.(1[6-9]|2[0-9]|3[01])\.|192\.168\.)'; then
                for apipa in $(ip -4 addr show dev eth0 2>/dev/null | awk '/inet 169\.254\./ {print $2}'); do
                    ip addr del "$apipa" dev eth0 2>/dev/null || true
                done
            fi
            ;;
    esac

    printf "nameserver 1.1.1.1\nnameserver 8.8.8.8\n" > /etc/resolv.conf.head 2>/dev/null || true
    if ! grep -qE '^nameserver[[:space:]]+[0-9]+\.' /etc/resolv.conf 2>/dev/null; then
        printf "nameserver 1.1.1.1\nnameserver 8.8.8.8\n" > /etc/resolv.conf 2>/dev/null || true
    fi
    if [ -d /etc/apk/keys ]; then
        chmod 644 /etc/apk/keys/*.rsa.pub 2>/dev/null || true
    fi
    if [ -f /etc/apk/repositories ]; then
        sed -i 's|http://cdn.alpinelinux.org|https://dl-cdn.alpinelinux.org|g; s|dl-cdn.alpinelinux.org/edge/|dl-cdn.alpinelinux.org/alpine/edge/|g; s|mirror\.postmarketos\.org|mirror.nura.eco|g; s|^/mnt/pmbootstrap/packages|#/mnt/pmbootstrap/packages|g' /etc/apk/repositories 2>/dev/null || true
        grep -q "__BRANCH__/main" /etc/apk/repositories || echo "__MIRROR__/__BRANCH__/main" >> /etc/apk/repositories
        grep -q "__BRANCH__/community" /etc/apk/repositories || echo "__MIRROR__/__BRANCH__/community" >> /etc/apk/repositories
    fi
    if [ ! -f /etc/pam.d/base-session ] && [ -f /usr/lib/pam.d/base-session ]; then
        mkdir -p /etc/pam.d 2>/dev/null || true
        cp -p /usr/lib/pam.d/base-session /etc/pam.d/base-session 2>/dev/null || true
    fi
    if [ -f /etc/pam.d/base-session ] && grep -q 'pam_gnome_keyring\.so' /etc/pam.d/base-session 2>/dev/null; then
        sed -i '/^[[:space:]]*#/!{/pam_gnome_keyring\.so/s/^/# /}' /etc/pam.d/base-session 2>/dev/null || true
    fi

    filter_missing_apk() {
        [ -f /lib/apk/db/installed ] || { printf '%s\n' "$1"; return 0; }
        awk -v want="$1" '
        BEGIN { n = split(want, arr, /[[:space:]]+/) }
        /^P:/ { inst[substr($0, 3)] = 1; next }
        /^p:/ {
            m = split(substr($0, 3), ps, /[[:space:]]+/)
            for (i = 1; i <= m; i++) {
                sub(/=.*/, "", ps[i])
                inst[ps[i]] = 1
            }
            next
        }
        END {
            out = ""
            for (i = 1; i <= n; i++) {
                p = arr[i]
                if (p != "" && !(p in inst)) {
                    out = (out == "" ? p : out " " p)
                }
            }
            printf "%s\n", out
        }' /lib/apk/db/installed
    }

    INSTALLED_ANY_PKG=0
    if [ "$SKIP_PKGS" -eq 1 ] || { [ "$DELTA_MODE" -eq 1 ] && [ "$DELTA_RUN_PKGS" -eq 0 ]; }; then
        echo ">>> [4/6] Packages skipped (--skip-packages / delta)"
    else
        MISSING_REQ=$(filter_missing_apk "__ALP_REQ__")
        MISSING_OPT=$(filter_missing_apk "__ALP_OPT__")
        if ! command -v sudo >/dev/null 2>&1; then
            MISSING_REQ="${MISSING_REQ:+$MISSING_REQ }sudo"
        fi
        if [ -z "$MISSING_REQ" ] && [ -z "$MISSING_OPT" ]; then
            echo ">>> [4/6] All required/optional packages already installed (0 missing)"
        else
            echo ">>> [4/6] Installing missing packages..."
            if [ "$(date +%s 2>/dev/null || echo 0)" -lt "$HOST_EPOCH" ]; then
                echo ">>> [clock] Setting target clock to $HOST_UTC UTC..."
                date -u -s "$HOST_UTC" >/dev/null 2>&1 || true
                command -v chronyc >/dev/null 2>&1 && chronyc makestep >/dev/null 2>&1 || true
            fi
            apk update || true
            apk fix >/dev/null 2>&1 || true
            if [ -n "$MISSING_REQ" ]; then
                # shellcheck disable=SC2086
                if ! apk add --no-cache $MISSING_REQ; then
                    for req in $MISSING_REQ; do
                        apk add --no-cache "$req" >/dev/null || echo "  [warn] required package failed: $req"
                    done
                fi
                INSTALLED_ANY_PKG=1
            fi
            if [ -n "$MISSING_OPT" ]; then
                # shellcheck disable=SC2086
                if ! apk add --no-cache $MISSING_OPT >/dev/null 2>&1; then
                    for opt in $MISSING_OPT; do
                        apk add --no-cache "$opt" >/dev/null || echo "  [warn] optional package unavailable on $(uname -m 2>/dev/null || echo target): $opt"
                    done
                fi
                INSTALLED_ANY_PKG=1
            fi
            rm -rf /var/cache/apk/* 2>/dev/null || true
        fi
    fi
    DIRTY_C_SPECS=""
    for _c_spec in \
        "/usr/local/src/linuxbox/linuxbox-led-pwm.c:/usr/local/lib/linuxbox-led-pwm:/usr/local/lib/linuxbox-led-pwm.sha256" \
        "/usr/local/src/linuxbox/linuxbox-splash.c:/usr/local/bin/linuxbox-splash:/usr/local/lib/linuxbox-splash.sha256" \
        "/usr/local/src/linuxbox/linuxbox-fbgrab.c:/usr/local/bin/linuxbox-fbgrab:/usr/local/lib/linuxbox-fbgrab.sha256" \
        "/usr/local/src/linuxbox/linuxbox-wallpaper.c:/usr/local/bin/linuxbox-wallpaper:/usr/local/lib/linuxbox-wallpaper.sha256" \
        "/usr/local/src/linuxbox/linuxbox-wvcheck.c:/usr/local/bin/linuxbox-wvcheck:/usr/local/lib/linuxbox-wvcheck.sha256" \
        "/usr/local/src/linuxbox/linuxbox-kodi-db.c:/usr/local/bin/linuxbox-kodi-db:/usr/local/lib/linuxbox-kodi-db.sha256" \
        "/usr/local/src/linuxbox/linuxbox-cursor.c:/usr/local/bin/linuxbox-cursor:/usr/local/lib/linuxbox-cursor.sha256" \
        "/usr/local/src/linuxbox/linuxbox-perf-hud.c:/usr/local/bin/linuxbox-perf-hud:/usr/local/lib/linuxbox-perf-hud.sha256" \
        "/usr/local/src/linuxbox/linuxbox-control.c:/usr/local/bin/linuxbox-control:/usr/local/lib/linuxbox-control.sha256"; do
        C_SRC="${_c_spec%%:*}"
        _c_rest="${_c_spec#*:}"
        C_BIN="${_c_rest%%:*}"
        C_SHA="${_c_rest#*:}"
        [ -f "$C_SRC" ] || continue
        C_HDRS=""
        for _h in "${C_SRC%.c}"-*.h; do [ -f "$_h" ] && C_HDRS="$C_HDRS $_h"; done
        if [ -f /usr/local/src/linuxbox/linuxbox-json-util.h ]; then
            # shellcheck disable=SC2086
            if grep -q 'linuxbox-json-util\.h' "$C_SRC" $C_HDRS 2>/dev/null; then
                C_HDRS="$C_HDRS /usr/local/src/linuxbox/linuxbox-json-util.h"
            fi
        fi
        # shellcheck disable=SC2086
        SRC_SHA=$(cat "$C_SRC" $C_HDRS 2>/dev/null | sha256sum | cut -d' ' -f1)
        SAVED_SHA=$(cat "$C_SHA" 2>/dev/null || true)
        if [ ! -x "$C_BIN" ] || [ -z "$SRC_SHA" ] || [ "$SRC_SHA" != "$SAVED_SHA" ]; then
            DIRTY_C_SPECS="${DIRTY_C_SPECS}${_c_spec}:${SRC_SHA}
"
        fi
    done
    ADDED_C_BUILD=0
    if [ -n "$DIRTY_C_SPECS" ]; then
        if [ "$(date +%s 2>/dev/null || echo 0)" -lt "$HOST_EPOCH" ]; then
            date -u -s "$HOST_UTC" >/dev/null 2>&1 || true
        fi
        if ! command -v gcc >/dev/null 2>&1; then
            if apk add --no-cache --virtual .lb-c-build gcc musl-dev linux-headers >/dev/null 2>&1; then
                ADDED_C_BUILD=1
            fi
        fi
        MAX_C_JOBS=$(nproc 2>/dev/null || echo 2)
        [ "$MAX_C_JOBS" -lt 1 ] && MAX_C_JOBS=1
        JOB_N=0
        compile_one_c_helper() {
            c_src="$1" c_bin="$2" c_sha="$3" src_sha="$4"
            echo ">>> [C] Compiling native helper $c_bin..."
            mkdir -p "$(dirname "$c_bin")" "$(dirname "$c_sha")" 2>/dev/null || true
            c_extra=""
            case "$c_src" in
                *linuxbox-wvcheck.c|*linuxbox-kodi-db.c|*linuxbox-cursor.c|*linuxbox-perf-hud.c|*linuxbox-control.c) c_extra="-ldl" ;;
            esac
            c_err="/tmp/lb_c_err_$(basename "$c_bin").log"
            # shellcheck disable=SC2086
            if command -v gcc >/dev/null 2>&1 && nice -n 15 gcc -std=c11 -O2 -Wall -Wextra -Werror -fstack-protector-strong -D_FORTIFY_SOURCE=2 -pthread -I/usr/local/src/linuxbox "$c_src" $c_extra -o "${c_bin}.new" 2>"$c_err"; then
                rm -f "$c_err" 2>/dev/null || true
                chmod 755 "${c_bin}.new" 2>/dev/null || true
                chown root:root "${c_bin}.new" 2>/dev/null || true
                mv -f "${c_bin}.new" "$c_bin"
                if [ -n "$src_sha" ]; then
                    printf '%s\n' "$src_sha" > "$c_sha" 2>/dev/null || true
                fi
                echo ">>> [C] Native helper $c_bin compiled and installed."
            else
                rm -f "${c_bin}.new" 2>/dev/null || true
                echo "  [warn] C compile of $c_bin failed; keeping existing fallback."
                [ -s "$c_err" ] && head -n 8 "$c_err" || true
                rm -f "$c_err" 2>/dev/null || true
            fi
        }
        while IFS= read -r _entry; do
            [ -z "$_entry" ] && continue
            _s="${_entry%%:*}"
            _r1="${_entry#*:}"
            _b="${_r1%%:*}"
            _r2="${_r1#*:}"
            _hfile="${_r2%%:*}"
            _ssha="${_r2#*:}"
            compile_one_c_helper "$_s" "$_b" "$_hfile" "$_ssha" &
            JOB_N=$((JOB_N + 1))
            if [ "$JOB_N" -ge "$MAX_C_JOBS" ]; then
                wait
                JOB_N=0
            fi
        done << EOF_C_SPECS
$DIRTY_C_SPECS
EOF_C_SPECS
        wait
    fi
    ensure_cyber_wallpaper
    if [ "$ADDED_C_BUILD" -eq 1 ]; then
        ROOT_FREE_MB=$(df -Pm / 2>/dev/null | awk 'NR==2{print $4}')
        if [ "${ROOT_FREE_MB:-0}" -lt 512 ]; then
            apk del .lb-c-build >/dev/null 2>&1 || true
        fi
    fi
    rm -rf /var/cache/apk/* 2>/dev/null || true
    if [ "$INSTALLED_ANY_PKG" -eq 1 ] && command -v python3 >/dev/null 2>&1; then
        PY_TAG=$(python3 -c 'import sys;print(f"cpython-{sys.version_info[0]}{sys.version_info[1]}.pyc")' 2>/dev/null || true)
        [ -n "$PY_TAG" ] && find "/home/$LINUXBOX_USER/.kodi/addons" -name '*.cpython-*.pyc' ! -name "*.${PY_TAG}" -delete 2>/dev/null || true
        python3 -m compileall -j 0 -q -o 0 -o 1 -x 'diagnose\.py$' /usr/share/kodi/addons "/home/$LINUXBOX_USER/.kodi/addons" >/dev/null 2>&1 || true
        chown -R "$LINUXBOX_USER:$LINUXBOX_USER" "/home/$LINUXBOX_USER/.kodi/addons" 2>/dev/null || true
    fi
    # Syntax gate: validate staged POSIX scripts in delta mode (or full tree in full OTA) under BusyBox ash.
    if [ "$DELTA_MODE" -eq 1 ] && [ -d /tmp/linuxbox_ota/rootfs ]; then
        SYN_GLOB="/tmp/linuxbox_ota/rootfs/usr/local/bin/* /tmp/linuxbox_ota/rootfs/etc/init.d/*"
    else
        SYN_GLOB="/usr/local/bin/* /etc/init.d/*"
    fi
    # shellcheck disable=SC2086
    for f in $SYN_GLOB; do
        [ -f "$f" ] || continue
        head -n 1 "$f" 2>/dev/null | grep -qE '^#!.*(/sh|/ash|openrc-run)' || continue
        if ! /bin/sh -n "$f" 2>/tmp/lb_sh_err; then
            echo "ERROR: ash syntax check failed for $f: $(head -n 2 /tmp/lb_sh_err | tr '\n' ' ')"
        fi
    done
    rm -f /tmp/lb_sh_err
    if [ "$DELTA_MODE" -eq 0 ] || [ "$DELTA_RESTART_DAEMONS" -eq 1 ]; then
        link_runlevel_services sysinit __SVC_SYSINIT__
        link_runlevel_services boot __SVC_BOOT__
        link_runlevel_services default __SVC_DEFAULT__
        sync_openrc_clockless_deptree
    elif [ -e /run/openrc/clock-skewed ] || [ ! -f /var/cache/rc/deptree ] || [ /etc/rc.conf -nt /var/cache/rc/deptree ] || [ /etc/fstab -nt /var/cache/rc/deptree ]; then
        sync_openrc_clockless_deptree
    fi
elif command -v apt-get >/dev/null 2>&1; then
    if [ "$SKIP_PKGS" -eq 1 ] || { [ "$DELTA_MODE" -eq 1 ] && [ "$DELTA_RUN_PKGS" -eq 0 ]; }; then
        echo ">>> [4/6] Debian packages skipped (--skip-packages / delta)"
    else
        echo ">>> [3/6] Installing Debian/Armbian packages..."
        apt-get update || true
        # shellcheck disable=SC2157
        if [ -n "__DEB_REQ__" ]; then
            DEBIAN_FRONTEND=noninteractive apt-get install -y __DEB_REQ__ || true
        fi
        # shellcheck disable=SC2043
        for opt in __DEB_OPT__; do
            DEBIAN_FRONTEND=noninteractive apt-get install -y "$opt" >/dev/null 2>&1 || echo "  [warn] optional unavailable: $opt"
        done
    fi
fi

if [ -x /bin/bash ]; then
    sed -i "s|^\(${LINUXBOX_USER}:[^:]*:[^:]*:[^:]*:[^:]*:[^:]*:\).*|\1/bin/bash|" /etc/passwd 2>/dev/null || true
    if [ ! -f "/home/$LINUXBOX_USER/.bashrc" ]; then
        cat << 'EOF_BASHRC' > "/home/$LINUXBOX_USER/.bashrc"
export PATH="/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
export PS1='\u@\h:\w\$ '
[ -f /usr/share/bash-completion/bash_completion ] && . /usr/share/bash-completion/bash_completion
EOF_BASHRC
        chown "${USER_UID}:${USER_GID}" "/home/$LINUXBOX_USER/.bashrc" 2>/dev/null || true
    fi
fi

echo ">>> [5/6] Applying HDMI, sysctl, theme, and services..."
if [ "$DELTA_MODE" -eq 0 ] || [ -f "$STAGE/etc/sysctl.conf" ]; then
    sysctl -p /etc/sysctl.conf >/dev/null 2>&1 || true
fi
if [ "$DELTA_MODE" -eq 0 ] || [ "$DELTA_RESTART_DAEMONS" -eq 1 ] || [ -f "$STAGE/usr/local/bin/hdmi-init" ]; then
    /usr/local/bin/hdmi-init --force 2>/dev/null || true
fi
NEED_ZRAM_RECONF=0
if [ -r /sys/block/zram0/disksize ] && grep -q "/dev/zram0" /proc/swaps 2>/dev/null; then
    TARGET_ZRAM_MB=""
    [ -f /etc/linuxbox/runtime.env ] && TARGET_ZRAM_MB=$(awk -F= '$1=="LINUXBOX_ZRAM_SIZE_MB"{gsub(/"/,"",$2); print $2; exit}' /etc/linuxbox/runtime.env 2>/dev/null || true)
    TARGET_ZRAM_BYTES=$(( ${TARGET_ZRAM_MB:-512} * 1024 * 1024 ))
    CUR_ZRAM_BYTES=$(cat /sys/block/zram0/disksize 2>/dev/null || echo 0)
    if [ "${CUR_ZRAM_BYTES:-0}" -ne "$TARGET_ZRAM_BYTES" ]; then
        MEM_AVAIL_KB=$(awk '/^MemAvailable:/{print $2; exit}' /proc/meminfo 2>/dev/null || echo 0)
        SWAP_USED_KB=$(awk '($1=="/dev/zram0"){print $4; exit}' /proc/swaps 2>/dev/null || echo 0)
        if [ "${SWAP_USED_KB:-0}" -lt 32768 ] && [ "${MEM_AVAIL_KB:-0}" -gt 131072 ] && [ "${MEM_AVAIL_KB:-0}" -gt $(( ${SWAP_USED_KB:-0} + 131072 )) ]; then
            swapoff /dev/zram0 2>/dev/null || true
            NEED_ZRAM_RECONF=1
        fi
    fi
fi
if [ "$DELTA_MODE" -eq 0 ] || [ "$DELTA_RESTART_DAEMONS" -eq 1 ] || [ "$NEED_ZRAM_RECONF" -eq 1 ]; then
    if [ -x /etc/init.d/box-performance ]; then
        /etc/init.d/box-performance restart 2>/dev/null || true
    fi
fi
if [ "$DELTA_MODE" -eq 0 ] || [ "$DELTA_RESTART_DAEMONS" -eq 1 ]; then
    if [ -x /etc/init.d/ir-remote ]; then
        /etc/init.d/ir-remote restart 2>/dev/null || true
    fi
fi
if [ -x /etc/init.d/elogind ]; then
    rc-service elogind reload >/dev/null 2>&1 || true
fi
if [ -x /etc/init.d/chronyd ] && { [ "$DELTA_MODE" -eq 0 ] || [ -f "$STAGE/etc/chrony/chrony.conf" ] || ! rc-service chronyd status >/dev/null 2>&1; }; then
    rc-service chronyd restart >/dev/null 2>&1 || rc-service chronyd start >/dev/null 2>&1 || true
fi
if { [ "$DELTA_MODE" -eq 0 ] || [ -d "$STAGE/etc/nftables.d" ]; } && { [ -e /etc/runlevels/default/nftables ] || [ -e /etc/runlevels/boot/nftables ]; } && [ -x /etc/init.d/nftables ] && command -v nft >/dev/null 2>&1; then
    if nft -c -f /etc/nftables.nft >/dev/null 2>&1; then
        rc-service nftables reload >/dev/null 2>&1 || true
    fi
fi
if [ "$DELTA_MODE" -eq 0 ] || [ -d "$STAGE/etc/NetworkManager" ]; then
    for nmf in /etc/NetworkManager/system-connections/*.nmconnection; do
        [ -f "$nmf" ] || continue
        if grep -q '^psk-flags=1$' "$nmf" 2>/dev/null && ! grep -q '^psk=' "$nmf" 2>/dev/null; then
            rm -f "$nmf" 2>/dev/null || true
        fi
    done
    if command -v nmcli >/dev/null 2>&1 && pidof NetworkManager >/dev/null 2>&1; then
        nmcli general reload conf >/dev/null 2>&1 || true
        nmcli connection reload >/dev/null 2>&1 || true
        [ -e /sys/class/net/wlan0 ] && nmcli device set wlan0 managed yes >/dev/null 2>&1 || true
    fi
fi
if [ "$DELTA_MODE" -eq 0 ] || [ "$DELTA_RESTART_DAEMONS" -eq 1 ]; then
    killall -HUP dbus-daemon 2>/dev/null || true
fi
if [ "$WAS_LINUXTV" -eq 1 ] && ! pgrep -x Xorg >/dev/null 2>&1; then
    pkill -u "$LINUXBOX_USER" -f 'at-spi-bus-launcher|at-spi2/accessibility\.conf|gnome-keyring-daemon|dbus-daemon.*--session' 2>/dev/null || true
fi
# shellcheck disable=SC2043
for s in __SVC_DEFAULT__; do
    case "$s" in
        sshd|networkmanager|bluetooth|ir-remote|chronyd) continue ;;
    esac
    if [ "$s" = "boot-ready" ] && [ -x "/etc/init.d/$s" ]; then
        if [ "$DELTA_MODE" -eq 0 ] || [ "$DELTA_RESTART_DAEMONS" -eq 1 ]; then
            /etc/init.d/boot-ready restart >/dev/null 2>&1 || true
        fi
    elif [ -x "/etc/init.d/$s" ] && ! rc-service "$s" status >/dev/null 2>&1; then
        rc-service "$s" start >/dev/null 2>&1 || true
    fi
done

if [ "$NEED_X_RESTART" -eq 1 ] && [ "$WAS_LINUXTV" -eq 0 ]; then
    echo ">>> Restarting PCBox session (X11) for user '$LINUXBOX_USER' (UID $USER_UID)..."
    mkdir -p /run && printf 'pcbox\n' > /run/linuxbox-session-mode 2>/dev/null || true
    stop_kodi_gracefully 4
    killall -TERM e16 tint2 pcmanfm Xorg X theme-switcher eesh linuxbox-perf-hud linuxbox-cursor dunst clipit udiskie conky 2>/dev/null || true
    sleep 1
    rm -f "/home/$LINUXBOX_USER/.Xauthority" /home/"$LINUXBOX_USER"/.serverauth.* /tmp/.X0-lock /tmp/.X11-unix/X0 2>/dev/null || true
    TTY1_PIDS=$(ps_all pid,tty | awk '($2=="tty1" || $2=="/dev/tty1") {print $1}')
    if [ -z "$TTY1_PIDS" ]; then
        TTY1_PIDS=$(ps_all pid,args | awk '/tty1/ && !/awk/ {print $1}')
    fi
    if [ -n "$TTY1_PIDS" ]; then
        kill -HUP $TTY1_PIDS 2>/dev/null || true
        sleep 1
        kill -KILL $TTY1_PIDS 2>/dev/null || true
    fi
    mkdir -p /run && printf 'pcbox\n' > /run/linuxbox-session-mode 2>/dev/null || true
    kill -HUP 1 2>/dev/null || true
elif [ "$WAS_LINUXTV" -eq 0 ] && (pidof Xorg >/dev/null 2>&1 || pidof X >/dev/null 2>&1) && { [ "$DELTA_MODE" -eq 0 ] || [ "$DELTA_RELOAD_DESKTOP" -eq 1 ]; }; then
    export DISPLAY=:0
    E16_PID=$(pidof e16 2>/dev/null | awk '{print $1}')
    DBUS_ADDR=""
    if [ -n "$E16_PID" ] && [ -r "/proc/$E16_PID/environ" ]; then
        DBUS_ADDR=$(tr '\0' '\n' < "/proc/$E16_PID/environ" 2>/dev/null | awk -F= '$1=="DBUS_SESSION_BUS_ADDRESS"{sub(/^[^=]*=/,""); print; exit}')
    fi
    if [ -z "$DBUS_ADDR" ]; then
        DBUS_PID=$(ps_all pid,user,args | awk -v u="$LINUXBOX_USER" '$2==u && /dbus-daemon.*--session/ && !/awk/{print $1; exit}')
        if [ -n "$DBUS_PID" ] && [ -r "/proc/$DBUS_PID/environ" ]; then
            DBUS_ADDR=$(tr '\0' '\n' < "/proc/$DBUS_PID/environ" 2>/dev/null | awk -F= '$1=="DBUS_SESSION_BUS_ADDRESS"{sub(/^[^=]*=/,""); print; exit}')
        fi
    fi
    XRT="/tmp/linuxbox-runtime-$USER_UID"
    mkdir -p "$XRT" "/home/$LINUXBOX_USER/Desktop" "/home/$LINUXBOX_USER/.config" 2>/dev/null || true
    chown "${USER_UID}:${USER_GID}" "$XRT" "/home/$LINUXBOX_USER/Desktop" "/home/$LINUXBOX_USER/.config" 2>/dev/null || true
    chmod 700 "$XRT" 2>/dev/null || true
    if [ ! -s "/home/$LINUXBOX_USER/.config/user-dirs.dirs" ]; then
        printf 'XDG_DESKTOP_DIR="$HOME/Desktop"\n' > "/home/$LINUXBOX_USER/.config/user-dirs.dirs" 2>/dev/null || true
        chown "${USER_UID}:${USER_GID}" "/home/$LINUXBOX_USER/.config/user-dirs.dirs" 2>/dev/null || true
    fi
    if command -v su-exec >/dev/null 2>&1; then
        XAUTHORITY="/home/$LINUXBOX_USER/.Xauthority" XDG_RUNTIME_DIR="$XRT" DBUS_SESSION_BUS_ADDRESS="$DBUS_ADDR" su-exec "$LINUXBOX_USER" /usr/local/bin/theme-switcher >/dev/null 2>&1 || true
        if [ -s /usr/share/backgrounds/linuxbox_cyber_hd.ppm ] && command -v feh >/dev/null 2>&1; then
            XAUTHORITY="/home/$LINUXBOX_USER/.Xauthority" XDG_RUNTIME_DIR="$XRT" su-exec "$LINUXBOX_USER" feh --bg-scale /usr/share/backgrounds/linuxbox_cyber_hd.ppm >/dev/null 2>&1 || true
        fi
        killall pcmanfm tint2 volumeicon nm-applet blueman-applet dunst clipit udiskie linuxbox-perf-hud linuxbox-cursor 2>/dev/null || true
        XAUTHORITY="/home/$LINUXBOX_USER/.Xauthority" XDG_RUNTIME_DIR="$XRT" DBUS_SESSION_BUS_ADDRESS="$DBUS_ADDR" su-exec "$LINUXBOX_USER" nohup pcmanfm --desktop --profile default </dev/null >/tmp/linuxbox-pcmanfm.log 2>&1 &
        XAUTHORITY="/home/$LINUXBOX_USER/.Xauthority" XDG_RUNTIME_DIR="$XRT" DBUS_SESSION_BUS_ADDRESS="$DBUS_ADDR" su-exec "$LINUXBOX_USER" nohup tint2 </dev/null >/dev/null 2>&1 &
        sleep 1
        if command -v volumeicon >/dev/null 2>&1; then
            XAUTHORITY="/home/$LINUXBOX_USER/.Xauthority" XDG_RUNTIME_DIR="$XRT" DBUS_SESSION_BUS_ADDRESS="$DBUS_ADDR" su-exec "$LINUXBOX_USER" nohup volumeicon </dev/null >/tmp/linuxbox-volumeicon.log 2>&1 &
        fi
        if command -v nm-applet >/dev/null 2>&1; then
            XAUTHORITY="/home/$LINUXBOX_USER/.Xauthority" XDG_RUNTIME_DIR="$XRT" DBUS_SESSION_BUS_ADDRESS="$DBUS_ADDR" su-exec "$LINUXBOX_USER" nohup nm-applet </dev/null >/tmp/linuxbox-nm-applet.log 2>&1 &
        fi
        if command -v blueman-applet >/dev/null 2>&1 && ls /sys/class/bluetooth/hci* >/dev/null 2>&1; then
            XAUTHORITY="/home/$LINUXBOX_USER/.Xauthority" XDG_RUNTIME_DIR="$XRT" DBUS_SESSION_BUS_ADDRESS="$DBUS_ADDR" su-exec "$LINUXBOX_USER" nohup blueman-applet </dev/null >/tmp/linuxbox-blueman-applet.log 2>&1 &
        fi
        if command -v dunst >/dev/null 2>&1; then
            XAUTHORITY="/home/$LINUXBOX_USER/.Xauthority" XDG_RUNTIME_DIR="$XRT" DBUS_SESSION_BUS_ADDRESS="$DBUS_ADDR" su-exec "$LINUXBOX_USER" nohup dunst </dev/null >/dev/null 2>&1 &
        fi
        if command -v clipit >/dev/null 2>&1; then
            XAUTHORITY="/home/$LINUXBOX_USER/.Xauthority" XDG_RUNTIME_DIR="$XRT" DBUS_SESSION_BUS_ADDRESS="$DBUS_ADDR" su-exec "$LINUXBOX_USER" nohup clipit </dev/null >/dev/null 2>&1 &
        fi
        if command -v udiskie >/dev/null 2>&1; then
            XAUTHORITY="/home/$LINUXBOX_USER/.Xauthority" XDG_RUNTIME_DIR="$XRT" DBUS_SESSION_BUS_ADDRESS="$DBUS_ADDR" su-exec "$LINUXBOX_USER" nohup udiskie --tray --automount --no-notify </dev/null >/dev/null 2>&1 &
        fi
        if [ -x /usr/local/bin/linuxbox-perf-hud ]; then
            XAUTHORITY="/home/$LINUXBOX_USER/.Xauthority" XDG_RUNTIME_DIR="$XRT" DBUS_SESSION_BUS_ADDRESS="$DBUS_ADDR" su-exec "$LINUXBOX_USER" /usr/local/bin/linuxbox-daemon perf-hud on --auto >/dev/null 2>&1 || true
            XAUTHORITY="/home/$LINUXBOX_USER/.Xauthority" XDG_RUNTIME_DIR="$XRT" DBUS_SESSION_BUS_ADDRESS="$DBUS_ADDR" su-exec "$LINUXBOX_USER" nohup /usr/local/bin/linuxbox-perf-hud </dev/null >/dev/null 2>&1 &
        fi
        killall conky 2>/dev/null || true
        rm -f "/home/$LINUXBOX_USER/.config/conky/conky.conf" 2>/dev/null || true
        if [ -x /usr/local/bin/linuxbox-cursor ]; then
            XAUTHORITY="/home/$LINUXBOX_USER/.Xauthority" XDG_RUNTIME_DIR="$XRT" DBUS_SESSION_BUS_ADDRESS="$DBUS_ADDR" su-exec "$LINUXBOX_USER" nohup /usr/local/bin/linuxbox-cursor </dev/null >/dev/null 2>&1 &
        fi
    fi
fi

if [ "$WAS_LINUXTV" -eq 1 ] && [ "$NEED_X_RESTART" -eq 0 ] && { [ "$DELTA_MODE" -eq 0 ] || [ "$DELTA_RELOAD_LINUXTV" -eq 1 ]; }; then
    echo ">>> Reloading LinuxTV GBM (saving playback position and preserving guisettings/skin.linuxbox)..."
    mkdir -p /run && touch /run/linuxbox-kodi-restart 2>/dev/null || true
    stop_kodi_gracefully 10
fi

if { [ "$DELTA_MODE" -eq 0 ] || [ "$DELTA_RELOAD_LINUXTV" -eq 1 ] || [ -f "$STAGE/etc/linuxbox/runtime.env" ]; } && [ -x /usr/local/bin/linuxbox-daemon ]; then
    if [ "$HAS_LINUXTV" -eq 1 ]; then
        /usr/local/bin/linuxbox-daemon extlinux-sync --cma-mb "$LINUXBOX_CMA_MB" --include-linuxtv || true
    else
        /usr/local/bin/linuxbox-daemon extlinux-sync --cma-mb "$LINUXBOX_CMA_MB" || true
    fi
fi

if [ "$HAS_LINUXTV" -eq 1 ]; then
    if [ -d /usr/lib/kodi/addons ] && [ ! -e /usr/bin/addons ]; then
        ln -sfn /usr/lib/kodi/addons /usr/bin/addons 2>/dev/null || true
    fi
    if [ "$DELTA_MODE" -eq 0 ] || [ "$DELTA_RELOAD_LINUXTV" -eq 1 ]; then
        if [ "$SKIP_PKGS" -eq 0 ] && { [ "$DELTA_MODE" -eq 0 ] || [ "$INSTALLED_ANY_PKG" -eq 1 ] || [ -f /tmp/linuxbox_ota/rootfs/etc/linuxbox/sources.json ] || [ ! -e /usr/local/lib/liblinuxbox-wvcompat.so ]; } && [ -x /usr/local/bin/linuxbox-daemon ]; then
            /usr/local/bin/linuxbox-daemon linuxtv-setup --ensure-only --home "/home/$LINUXBOX_USER" || echo "  [warn] linuxtv-setup --ensure-only failed (check network/Widevine)"
        elif [ -x /usr/local/bin/linuxbox-daemon ]; then
            /usr/local/bin/linuxbox-daemon linuxtv-init --home "/home/$LINUXBOX_USER" >/dev/null 2>&1 || true
        fi
        if command -v python3 >/dev/null 2>&1; then
            python3 -m compileall -j 0 -q -o 0 -o 1 "/home/$LINUXBOX_USER/.kodi/addons/service.linuxbox.accounts" "/home/$LINUXBOX_USER/.kodi/addons/plugin.video.linuxbox.ytfree" >/dev/null 2>&1 || true
            chown -R "${USER_UID}:${USER_GID}" "/home/$LINUXBOX_USER/.kodi/addons/service.linuxbox.accounts" "/home/$LINUXBOX_USER/.kodi/addons/plugin.video.linuxbox.ytfree" "/home/$LINUXBOX_USER/.kodi/addons/skin.linuxbox" 2>/dev/null || true
        fi
        if [ "$WAS_LINUXTV" -eq 1 ] && [ "$NEED_X_RESTART" -eq 0 ] && [ -x /usr/local/bin/mode-switch ]; then
            rm -f /run/linuxbox-kodi-restart 2>/dev/null || true
            /usr/local/bin/mode-switch linuxtv >/dev/null 2>&1 || true
            j=0
            while [ "$j" -lt 60 ]; do
                (pgrep -x kodi-gbm >/dev/null 2>&1 || pgrep -x kodi.bin >/dev/null 2>&1) && break
                sleep 0.25
                j=$((j + 1))
            done
            if [ -x /usr/local/bin/linuxbox-daemon ]; then
                k=0
                while [ "$k" -lt 40 ]; do
                    if /usr/local/bin/linuxbox-daemon kodi-ping --timeout-ms 1200 >/dev/null 2>&1; then
                        break
                    fi
                    sleep 0.25
                    k=$((k + 1))
                done
            else
                sleep 2
            fi
        fi
    fi
fi

echo ">>> [6/6] Finalizing..."
sync
if command -v fstrim >/dev/null 2>&1; then
    nohup fstrim / </dev/null >/dev/null 2>&1 &
fi
echo "[OTA_COMMIT_SUCCESS] host=$LINUXBOX_HOST user=$LINUXBOX_USER"

