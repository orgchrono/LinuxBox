# LinuxBox — Guia do Usuário (Português - Brasil)

> Idioma: [English](../../../README.md) · **Português (Brasil)** · [Español](../es/README.md)

O **LinuxBox** (<https://github.com/orgchrono/LinuxBox>) transforma TV Boxes Rockchip RK3228A / RK3228B / RK3229 em um sistema modular gravado diretamente na memória **eMMC interna** (zero cartão microSD após o flash inicial):

- **Validado em hardware:** **BTV E9**, **BTV E9+**, **R29 (`XT-MX5_V01`)**.
- **Perfis SSOT incluídos:** **A95X R1 / Nexbox**, **MXQ 4K / MXQ Pro / V88 Mars (`R329Q`)**, **XMS6 / H96 Mini**, starters ARM64 **`rk3318-box`**, **`h616-tvbox`**, **`amlogic-s905x3`** e **`generic-x86-64`** (PC/HTPC `amd64`).
- **Família compatível via `linuxbox board match` / `board probe`:** **MXQ Pro 4K (`R329Q_V2/V3`)**, **Scishion V88 / Piano / Pro**, **TX2 / TX2-R2**, **T95D / T95Z / T95K**, **Mini M8S (RK3229)**, **Beelink X2**, **MK809V**, **Q+ / Q-Box (RK3229)**, **Sunvell R69**, **XT-MX4N / R28** e placas Multi-ARM — veja [**Dispositivos Compatíveis (EN)**](../../COMPATIBLE-DEVICES.md).

Com pipeline de **rootfs em 3 camadas** (`minirootfs` -> `core-rootfs` -> `tv-rootfs` + `pc-rootfs`), você escolhe a edição exata em [`editions/*.toml`](../../../editions/):

- **`LinuxBox` *(Padrão)*:** edição flagship dual-mode; inicia direto no **LinuxTV (`Kodi 21 Omega GBM + VPU Hardware + Mali-400`)** e alterna em ~3 s para o **PCBox (`E16 + PCManFM + GTK3 linuxbox-control + HUD C11 SSOT + API :8080`)** sob demanda (zero HTML/JS/CSS de navegador), economizando RAM e espaço numa única partição eMMC.
- **`LinuxBox Core` (~75 MB RAM):** base headless OpenRC ultraleve para servidores, NAS, impressão/AirPlay ou IoT.
- **`LinuxBox LibreELEC` (~300 MB RAM):** imagem LibreELEC RK322x com DTB, controle IR e calibração LED do projeto.

---

## 1. Instalação Limpa Direto na eMMC (Sem Cartão SD)

```sh
# 1. Gere e valide sua configuracao local (linuxbox.toml)
cargo run --release -p linuxbox-cli -- init --edition linuxbox --board btv-e9-xt-mx5
cargo run --release -p linuxbox-cli -- validate

# 2. Verifique fontes e compile a imagem comprimida em 3 camadas
cargo run --release -p linuxbox-cli -- sources check
cargo run --release -p linuxbox-cli -- build --target linuxbox --compress

# 3. Grave diretamente na eMMC via cabo USB-A Macho-Macho na porta OTG
cargo run --release -p linuxbox-cli -- flash
```

No Windows, `linuxbox flash` integra **WSL2 (`usbipd-win`) + `rkdeveloptool` (`db` -> `wl 0x0` -> `rd`)** (`VID 2207 / PID 320b`) ou **RKDevTool**. Detalhes completos em [**Flashing & Pipeline (EN)**](../../flashing-and-pipeline.md).

---

## 2. Desempenho Máximo (`1080p60` na TV, `720p60` no OBS)

- **Smart TVs / Monitores (`1080p60`):** `linuxtv-init` lê o EDID DRM e ativa `1920x1080 @ 60 Hz` automaticamente quando o pixel clock DTD passa de `75000 kHz`.
- **Captura no OBS (Blackmagic `BMD HDMI` antiga):** detectando `BMD` / `HXA` ou `pclk <= 75000 kHz`, entrega `1280x720 @ 60 Hz` cristalino com áudio ALSA HDMI travado em **`48000 Hz`** (`pulseaudio` encerrado no modo LinuxTV).
- **Zero engasgos e baixo uso de RAM (`zRAM 512 MiB` `lz4`):** remoção de daemons desnecessários e do antigo Conky, `zram` `lz4` (`512 MiB`, `swappiness=80`, `vfs_cache_pressure=65`, `page-cluster=0`, MGLRU `lru_gen=7`), `cma=128M`, CPU a `1.2 GHz` (`schedutil` / fallback `ondemand`), GPU Mali-400 em `simple_ondemand` (`50 ms` até `500 MHz`), VPU V4L2-Request isolado (`/usr/local/lib/linuxbox-ffmpeg-v4l2request`) + fallback CPU automático e cache de `24 MiB`. HUD unificado C11 (`linuxbox-perf-hud`) escalado para TV no PCBox e visível sem deslocar barras também em vídeo tela cheia no LinuxTV.
- **Add-ons mais rápidos e menus instantâneos:** barramento `NotifyAll` no `service.linuxbox.accounts` evita reiniciar o interpretador Python único do Kodi (preservando o invoker quente do Disney+), enquanto o `linuxtv-init` aplica `pycaption` lazy no SlyGuy, timeout de `5 s` em telemetria `update_resume()` do Disney+ e feeds paralelos com cache (`180 s`) no **YouTube Livre**.
- **Continuidade real de episódios (`playback_prompt` + `playback_tracks`):** pills `[OK]` de **Pular abertura**, **Pular créditos** e **Próximo episódio**, proteção contra travamento de EOF em DASH, troca persistente da trilha de áudio escolhida entre episódios e desbloqueio automático de legendas forçadas.

---

## 3. LinuxTV como Padrão, Acesso ao PCBox & Streamings

- **Abrindo o PCBox pelo LinuxTV (~3 s):**
  - Na tela inicial ou menu Energia do Kodi (`skin.linuxbox`): selecione **Abrir PCBox (Desktop E16)** / **PCBox (Desktop)**.
  - No controle IR (`remotes/btv-e9-nec.toml`): pressione **Mouse** (`KEY_F6`) no LinuxTV para abrir o PCBox, e **TV** (`KEY_TV`) ou **Filme/Cinema** (`KEY_VIDEO`) no PCBox para voltar ao LinuxTV.
  - Via API headless (`:8080/action`) ou SSH (`sudo mode-switch pcbox` / `sudo mode-switch linuxtv`).
- **`linuxbox deploy --host <IP> --skip-packages --suite all`:** deploy OTA delta rápido + validação paralela completa por modo, preservando **Disney+**, **Netflix** e **YouTube**.
- **Idiomas, YouTube Livre e Kodi Account Router (`service.linuxbox.accounts` + `plugin.video.linuxbox.ytfree`):** tradução nativa em **Português (Brasil)**, **English** e **Español**, login guiado da Netflix direto na TV com QR Code nativo em `linuxbox-control` / Kodi (`linuxbox://pair`), sincronização determinística de assets (`rev 1` por fingerprint de conteúdo), teclado efêmero na TV, **YouTube Livre (Sem API)** e rotação cega de senha sem exibir credenciais.

---

## 4. LEDs Frontais, Controle IR Dual-Mode & Ferramentas `linuxbox`

- **LEDs PWM (`led-ctl` / `linuxbox-daemon led-daemon`, 125 Hz `SCHED_FIFO` em cgroup raiz + dimmer gamma 2.0):** `POWER` pisca verde no boot, fica verde durante reprodução/PCBox, amarelo em pausa/carregando, **lima** em menus/ocupado, laranja em alerta térmico (`>= 92 °C`), vermelho fraco em standby e vermelho forte no shutdown; `NET` permanece apagado no boot (`--uboot-fdt`) e indica Ethernet (verde), Wi-Fi (lima), degradado (laranja) ou desconectado (vermelho). Efeitos inclui `candle` (sem verde puro/lima), `xmas`, `semaphore`, `breathe`, `heartbeat` e `warmshift` sincronizados em `POWER` e `NET`.
- **Botão Power IR:** 1 toque alterna **Standby ↔ Acordado**; 3 toques dentro de `3,0 s` (`3000 ms`) executam `led-ctl --shutdown` + `/sbin/poweroff`.
- **Mapeador Dinâmico IR 1-para-1, Modo Desenvolvedor & ADB Opt-In (`:5555`):** pelo menu rápido/energia do Kodi (**Mapear Controle IR** / **Modo Desenvolvedor**), menus nativos E16 / `linuxbox-control`, ou `linuxbox dev enable --host <IP> --adb`, remapeie botões sem reiniciar o Kodi e ative **ADB TCP (`:5555`)** sob demanda (fechado por padrão).
- **Comandos úteis da CLI:**
  - `linuxbox build-daemon --arch <armv7|aarch64|x86_64>` — compila o daemon estático `musl` sem Docker ou WSL.
  - `linuxbox board match --host <IP>` / `linuxbox board probe --host <IP> --out boards/nova-placa.toml` — sonda Multi-ARM (`hw-probe`).
  - `linuxbox dev status|enable --adb|disable|export-remote --host <IP>` — gerencia Modo Desenvolvedor, ADB TCP `:5555` e exporta `remotes/*.toml`.
  - `linuxbox ir capture --host <IP> --out remotes/meu-controle.toml` — captura teclas NEC e gera dual-mode `linuxtv`/`pcbox`.
  - `linuxbox screen --mode obs --out .linuxbox/tela.png` — captura HDMI via OBS WebSocket v5 (`:4455`), Kodi GBM, DRM ou X11.

---

## 5. Documentação Técnica Completa

- [`README.md`](../../../README.md) · [`ABOUT.md`](../../../ABOUT.md) · [`RELEASE.md`](../../../RELEASE.md) · [`WHATSNEXT.md`](../../../WHATSNEXT.md) · [`CHANGELOG.md`](../../../CHANGELOG.md) · [**Comparativo de Funcionalidades (EN)**](../../FEATURE-COMPARISON.md)
- [`docs/ABOUT.md`](../../ABOUT.md) — Blueprint arquitetural, daemon Rust `linuxbox-daemon`, shims C11 e otimização de RAM
- [`CONTRIBUTING.md`](../../../CONTRIBUTING.md) · [`docs/ROADMAP.md`](../../ROADMAP.md) — Como contribuir e marcos concluídos/futuros
- [`docs/architecture-ssot.md`](../../architecture-ssot.md) · [`docs/linuxtv-kodi-vpu.md`](../../linuxtv-kodi-vpu.md) · [`docs/hardware-btv-e9.md`](../../hardware-btv-e9.md) · [`docs/HARDWARE-DEBUG.md`](../../HARDWARE-DEBUG.md) · [`docs/flashing-and-pipeline.md`](../../flashing-and-pipeline.md)
