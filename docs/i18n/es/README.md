# LinuxBox — Guía del Usuario (Español)

> Idioma: [English](../../../README.md) · [Português (Brasil)](../pt-BR/README.md) · **Español**

**LinuxBox** (<https://github.com/orgchrono/LinuxBox>) convierte TV Boxes Rockchip RK3228A / RK3228B / RK3229 en un sistema modular **grabado directamente en la eMMC interna** (cero tarjeta SD tras la instalación):

- **Verificado en hardware:** **BTV E9**, **BTV E9+**, **R29 (`XT-MX5_V01`)**.
- **Perfiles SSOT incluidos:** **A95X R1 / Nexbox**, **MXQ 4K / MXQ Pro / V88 Mars (`R329Q`)**, **XMS6 / H96 Mini**, junto a **`rk3318-box`**, **`h616-tvbox`**, **`amlogic-s905x3`** y **`generic-x86-64`**.
- **Familia compatible mediante `linuxbox board match` / `board probe`:** **MXQ Pro 4K (`R329Q_V2/V3`)**, **Scishion V88 / Piano / Pro**, **TX2 / TX2-R2**, **T95D / T95Z / T95K**, **Mini M8S (RK3229)**, **Beelink X2**, **MK809V**, **Q+ / Q-Box (RK3229)**, **Sunvell R69**, **XT-MX4N / R28** y dispositivos Multi-ARM — ver [**Dispositivos Compatibles (EN)**](../../COMPATIBLE-DEVICES.md).

Con compilación de **rootfs en 3 capas** (`minirootfs` -> `core-rootfs` -> `tv-rootfs` + `pc-rootfs`), puedes elegir entre 3 ediciones en [`editions/*.toml`](../../../editions/):

- **`LinuxBox` *(Por defecto)*:** edición dual-mode; inicia directamente en **LinuxTV (`Kodi 21 Omega GBM + VPU Hardware + Mali-400`)** y cambia en ~3 s a **PCBox (`E16 + PCManFM + GTK3 linuxbox-control + HUD C11 SSOT + API :8080`)** bajo demanda (cero HTML/JS/CSS de navegador) compartiendo una sola partición eMMC.
- **`LinuxBox Core` (~75 MB RAM):** base headless OpenRC ultraligera para servidores, NAS, impresión o IoT.
- **`LinuxBox LibreELEC` (~300 MB RAM):** imagen LibreELEC RK322x parcheada con DTB, IR y controlador LED SSOT.

---

## 1. Grabación Directa en eMMC (Sin Tarjeta SD)

```sh
# 1. Genere y valide su configuracion local (linuxbox.toml)
cargo run --release -p linuxbox-cli -- init --edition linuxbox --board btv-e9-xt-mx5
cargo run --release -p linuxbox-cli -- validate

# 2. Compruebe las fuentes y compile la imagen comprimida en 3 capas
cargo run --release -p linuxbox-cli -- sources check
cargo run --release -p linuxbox-cli -- build --target linuxbox --compress

# 3. Grabe directamente en la eMMC por USB Maskrom (puerto OTG)
cargo run --release -p linuxbox-cli -- flash
```

En Windows, `linuxbox flash` orquesta **WSL2 (`usbipd-win`) + `rkdeveloptool` (`db` -> `wl 0x0` -> `rd`)** (`VID 2207 / PID 320b`) o **RKDevTool**. Más detalles en [**Flashing & Pipeline (EN)**](../../flashing-and-pipeline.md).

---

## 2. Máximo Rendimiento (`1080p60` en TV, `720p60` en OBS)

- **Smart TVs / Monitores (`1080p60`):** `linuxtv-init` inspecciona el EDID DRM y activa `1920x1080 @ 60 Hz` automáticamente cuando el pixel clock DTD supera `75000 kHz`.
- **Capturadoras HDMI (Blackmagic `BMD HDMI`):** al detectar `<= 75000 kHz`, selecciona `1280x720 @ 60 Hz` con audio ALSA HDMI fijado en **`48000 Hz`** (`pulseaudio` detenido en modo LinuxTV).
- **Fluidez y bajo uso de RAM (`zRAM 512 MiB` `lz4`):** eliminación de daemons innecesarios y Conky heredado, `zram` `lz4` (`512 MiB`, `swappiness=80`, `vfs_cache_pressure=65`, `page-cluster=0`, MGLRU `lru_gen=7`), `cma=128M`, CPU `schedutil` (`1.2 GHz`), GPU Mali-400 `simple_ondemand` (`50 ms` hasta `500 MHz`), FFmpeg V4L2-Request aislado y búfer de `24 MiB`. HUD C11 unificado (`linuxbox-perf-hud`) escalado para TV en PCBox y visible sin tapar subtítulos durante vídeo en LinuxTV.
- **Add-ons más rápidos y continuidad de reproducción:** eventos `NotifyAll` instantáneos (sin reiniciar el intérprete Python), carga diferida de `pycaption` en SlyGuy, `timeout=5s` en telemetría de Disney+, caché paralela (`180 s`) en **YouTube Libre**, avisos `[OK]` (**Saltar intro**, **Créditos**, **Siguiente episodio**), protección contra bloqueo EOF en DASH y persistencia de pista de audio elegida.

---

## 3. LinuxTV por Defecto, Acceso a PCBox y Streaming

- **Cambiar a PCBox desde LinuxTV (~3 s):** desde el menú principal o menú Energía de `skin.linuxbox` (**Abrir PCBox (Escritorio E16)** / **PCBox (Escritorio)**), la API headless (`:8080`), el botón IR (`KEY_F6`) o `sudo mode-switch pcbox`. Pulsa **TV** (`KEY_TV`) o **Cine** (`KEY_VIDEO`) en PCBox para volver a LinuxTV.
- **Sesiones protegidas:** el despliegue OTA delta rápido (`linuxbox deploy --host <IP> --skip-packages --suite all`) con validación paralela mantiene intactas tus cuentas de **Disney+**, **Netflix** y **YouTube**.
- **Multi-idioma y Kodi Account Router (`service.linuxbox.accounts` + `plugin.video.linuxbox.ytfree`):** interfaz en **Español**, **Português (Brasil)** y **English**, QR Code nativo en `linuxbox-control` / Kodi (`linuxbox://pair`), sincronización determinística (`rev 1` por huella de contenido), teclado efímero, y **YouTube Libre (Sin API)**.

---

## 4. LEDs Frontales, Control IR Dual-Mode y CLI `linuxbox`

- **LEDs PWM (`led-ctl` / `linuxbox-daemon led-daemon`, 125 Hz `SCHED_FIFO` en cgroup raíz, dimmer gamma 2.0):** `POWER` verde en reproducción/PCBox, amarillo en pausa/carga, **lima** en menús, naranja por alerta térmica (`>= 92 °C`), rojo suave en standby y rojo intenso al apagar; `NET` silencioso en arranque (`--uboot-fdt`) e indicador vivo de red. Incluye efectos `candle`, `xmas`, `semaphore`, `breathe`, `heartbeat` y `warmshift`.
- **Botón Power IR:** 1 toque alterna **Standby ↔ Activo**; 3 toques rápidos dentro de `3,0 s` (`3000 ms`) apagan el sistema de forma segura (`led-ctl --shutdown` + `/sbin/poweroff`).
- **Mapeo Dinámico IR 1-a-1, Modo Desarrollador y ADB Opt-In (`:5555`):** desde el menú rápido de Kodi, menús nativos E16 / `linuxbox-control`, o `linuxbox dev enable --host <IP> --adb`, remapea botones en caliente protegiendo navegación y activa **ADB TCP (`:5555`)** bajo demanda (desactivado por defecto).
- **Herramientas útiles:** `linuxbox build-daemon --arch armv7|aarch64|x86_64`, `linuxbox board match|probe`, `linuxbox dev status|enable --adb|disable|export-remote`, `linuxbox ir capture|test`, `linuxbox test --suite all`, `linuxbox screen --mode obs|kodi`.

---

## 5. Documentación Técnica Completa

- [`README.md`](../../../README.md) · [`ABOUT.md`](../../../ABOUT.md) · [`RELEASE.md`](../../../RELEASE.md) · [`WHATSNEXT.md`](../../../WHATSNEXT.md) · [`CHANGELOG.md`](../../../CHANGELOG.md) · [**Comparativa de Funcionalidades (EN)**](../../FEATURE-COMPARISON.md)
- [`docs/ABOUT.md`](../../ABOUT.md) — Arquitectura híbrida, daemon `linuxbox-daemon`, helpers C11 y memoria
- [`CONTRIBUTING.md`](../../../CONTRIBUTING.md) · [`docs/ROADMAP.md`](../../ROADMAP.md) — Guía para contribuir y próximos pasos
- [`docs/architecture-ssot.md`](../../architecture-ssot.md) · [`docs/linuxtv-kodi-vpu.md`](../../linuxtv-kodi-vpu.md) · [`docs/hardware-btv-e9.md`](../../hardware-btv-e9.md) · [`docs/HARDWARE-DEBUG.md`](../../HARDWARE-DEBUG.md) · [`docs/flashing-and-pipeline.md`](../../flashing-and-pipeline.md)
