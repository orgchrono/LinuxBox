#!/bin/bash
set -euo pipefail

# Compila FFmpeg 6.0.1 com patches LibreELEC-12.2 (v4l2-request + v4l2-drmprime)
# para acelerar H.264, HEVC, VP9, VP8 e MPEG-2 na VPU do Rockchip RK3229 (rkvdec + hantro)
# sem quebrar a ABI do kodi-gbm no Alpine Linux edge.

FFMPEG_VERSION="6.0.1"
FFMPEG_URL="https://ffmpeg.org/releases/ffmpeg-${FFMPEG_VERSION}.tar.xz"
FFMPEG_SHA256="9b16b8731d78e596b4be0d720428ca42df642bb2d78342881ff7f5bc29fc9623"

LE_BASE_URL="https://raw.githubusercontent.com/LibreELEC/LibreELEC.tv/libreelec-12.2/packages/multimedia/ffmpeg/patches"
PATCH_LIBREELEC="libreelec/ffmpeg-001-libreelec.patch"
PATCH_V4L2_REQUEST="v4l2-request/ffmpeg-001-v4l2-request.patch"
PATCH_V4L2_DRMPRIME="v4l2-drmprime/ffmpeg-001-v4l2-drmprime.patch"

INSTALL_DIR="/usr/local/lib/btv-ffmpeg-v4l2request"
WORK_DIR="/var/tmp/btv-ffmpeg-build"
INSTALL_APK_DEPS=0
KEEP_DEPS=0
JOBS=""

usage() {
    cat <<'EOF'
Uso: build-ffmpeg-v4l2request.sh [opcoes]
  --install-dir DIR    Destino das bibliotecas (padrao: /usr/local/lib/btv-ffmpeg-v4l2request)
  --work-dir DIR       Diretorio temporario de build (padrao: /var/tmp/btv-ffmpeg-build)
  --install-apk-deps   Instala dependencias .btv-ffmpeg-build via apk e remove ao sair
  --keep-deps          Mantem .btv-ffmpeg-build instaladas apos o build
  --jobs N             Numero de threads make -jN (padrao: nproc)
EOF
}

while [ "$#" -gt 0 ]; do
    case "$1" in
        --install-dir) INSTALL_DIR="$2"; shift 2 ;;
        --work-dir) WORK_DIR="$2"; shift 2 ;;
        --install-apk-deps) INSTALL_APK_DEPS=1; shift 1 ;;
        --keep-deps) KEEP_DEPS=1; shift 1 ;;
        --jobs) JOBS="$2"; shift 2 ;;
        -h|--help) usage; exit 0 ;;
        *) echo "[ffmpeg-vpu] ERRO: argumento desconhecido: $1" >&2; exit 2 ;;
    esac
done

if [ -z "$JOBS" ]; then
    JOBS=$(nproc 2>/dev/null || echo 4)
fi

ADDED_VIRT=0
cleanup() {
    set +e
    if [ "$ADDED_VIRT" -eq 1 ] && [ "$KEEP_DEPS" -eq 0 ]; then
        echo "[ffmpeg-vpu] Removendo pacotes temporarios (.btv-ffmpeg-build)..."
        apk del .btv-ffmpeg-build >/dev/null 2>&1 || true
    fi
    rm -rf "$WORK_DIR"
}
trap cleanup EXIT

if [ "$INSTALL_APK_DEPS" -eq 1 ]; then
    echo "[ffmpeg-vpu] Instalando dependencias de compilacao (.btv-ffmpeg-build)..."
    apk add --no-cache --virtual .btv-ffmpeg-build \
        gcc musl-dev make perl patch pkgconf linux-headers \
        libdrm-dev eudev-dev openssl-dev zlib-dev bzip2-dev dav1d-dev libxml2-dev \
        curl xz tar
    ADDED_VIRT=1
fi

for cmd in gcc make perl patch pkg-config curl tar xz sha256sum python3; do
    if ! command -v "$cmd" >/dev/null 2>&1; then
        echo "[ffmpeg-vpu] ERRO: comando obrigatorio ausente: $cmd" >&2
        exit 1
    fi
done

mkdir -p "$WORK_DIR/patches"
TARBALL="$WORK_DIR/ffmpeg-${FFMPEG_VERSION}.tar.xz"
echo "[ffmpeg-vpu] Baixando FFmpeg ${FFMPEG_VERSION}..."
curl -fSL --retry 3 -o "$TARBALL" "$FFMPEG_URL"
GOT_SHA=$(sha256sum "$TARBALL" | awk '{print $1}')
if [ "$GOT_SHA" != "$FFMPEG_SHA256" ]; then
    echo "[ffmpeg-vpu] ERRO: SHA-256 divergente (esperado $FFMPEG_SHA256, obtido $GOT_SHA)" >&2
    exit 1
fi

for rel in "$PATCH_LIBREELEC" "$PATCH_V4L2_REQUEST" "$PATCH_V4L2_DRMPRIME"; do
    out_p="$WORK_DIR/patches/$(basename "$rel")"
    echo "[ffmpeg-vpu] Baixando patch LibreELEC-12.2: $rel"
    curl -fSL --retry 3 -o "$out_p" "${LE_BASE_URL}/${rel}"
done

SRC_DIR="$WORK_DIR/ffmpeg-${FFMPEG_VERSION}"
echo "[ffmpeg-vpu] Extraindo fontes..."
rm -rf "$SRC_DIR"
tar -xJf "$TARBALL" -C "$WORK_DIR"
cd "$SRC_DIR"

echo "${FFMPEG_VERSION}" > RELEASE

for rel in "$PATCH_LIBREELEC" "$PATCH_V4L2_REQUEST" "$PATCH_V4L2_DRMPRIME"; do
    pfile="$WORK_DIR/patches/$(basename "$rel")"
    echo "[ffmpeg-vpu] Aplicando patch $(basename "$rel")..."
    patch -p1 --batch --forward -i "$pfile"
done

# Fix upstream FFmpeg commit 4c688845a5: binutils >= 2.43 rejeita label numerico com zero a esquerda (01:/01b)
if [ -f libavcodec/arm/mlpdsp_armv5te.S ]; then
    sed -i -e 's/^01:$/1:/' -e 's/bne     01b/bne     1b/' libavcodec/arm/mlpdsp_armv5te.S
fi

STAGE_DIR="$WORK_DIR/stage"
rm -rf "$STAGE_DIR"
mkdir -p "$STAGE_DIR"

EXTRA_CFLAGS="-O2 -mfpu=neon -Wno-error=incompatible-pointer-types -Wno-error=int-conversion -Wno-error=implicit-function-declaration"
ARCH_CONF=""
case "$(uname -m)" in
    armv7*)
        ARCH_CONF="--arch=armv7-a --enable-neon"
        ;;
esac

# Build local no dispositivo vinculando OpenSSL do sistema (libssl3/libcrypto3) exige --enable-nonfree com --enable-gpl
echo "[ffmpeg-vpu] Configurando FFmpeg ${FFMPEG_VERSION} (--enable-v4l2-request --enable-libdrm)..."
./configure \
    --prefix="$INSTALL_DIR" \
    --libdir="$INSTALL_DIR" \
    $ARCH_CONF \
    --disable-static \
    --enable-shared \
    --enable-gpl \
    --enable-version3 \
    --enable-logging \
    --disable-doc \
    --disable-debug \
    --enable-stripping \
    --enable-pic \
    --enable-optimizations \
    --disable-extra-warnings \
    --enable-avcodec \
    --enable-avformat \
    --enable-swscale \
    --enable-postproc \
    --enable-avfilter \
    --enable-swresample \
    --disable-avdevice \
    --disable-devices \
    --disable-programs \
    --enable-pthreads \
    --enable-network \
    --disable-gnutls \
    --enable-openssl \
    --enable-nonfree \
    --enable-bzlib \
    --disable-lzma \
    --enable-zlib \
    --enable-libxml2 \
    --enable-libdav1d \
    --enable-v4l2_m2m \
    --enable-libdrm \
    --enable-libudev \
    --enable-v4l2-request \
    --enable-hwaccels \
    --enable-asm \
    --enable-runtime-cpudetect \
    --disable-vaapi \
    --disable-vdpau \
    --disable-vulkan \
    --disable-alsa \
    --disable-libfreetype \
    --disable-libx264 \
    --disable-libx265 \
    --disable-libvpx \
    --disable-libvorbis \
    --disable-libtheora \
    --disable-encoders \
    --enable-encoder=ac3,aac,wmav2,mjpeg,png \
    --disable-muxers \
    --enable-muxer=spdif,adts,asf,ipod,mpegts,mp4,matroska \
    --enable-demuxers \
    --enable-parsers \
    --enable-bsfs \
    --disable-filters \
    --enable-filter=buffer,abuffer,buffersink,abuffersink,format,aformat,scale,yadif,bwdif,hwupload,hwdownload,hwmap,aresample,atempo,anull,null,copy,fifo,afifo,trim,atrim,setpts,asetpts,fps,crop,pad,transpose,hflip,vflip,volume,pan,channelmap,amerge,amix,loudnorm,overlay,split,asplit \
    --disable-indevs \
    --disable-outdevs \
    --extra-cflags="$EXTRA_CFLAGS"

echo "[ffmpeg-vpu] Compilando com -j${JOBS}..."
make -j"$JOBS"
make DESTDIR="$STAGE_DIR" install

BUILT_LIBDIR="${STAGE_DIR}${INSTALL_DIR}"
for soname in libavcodec.so.60 libavformat.so.60 libavfilter.so.9 libavutil.so.58 libswscale.so.7 libswresample.so.4 libpostproc.so.57; do
    if [ ! -e "${BUILT_LIBDIR}/${soname}" ]; then
        echo "[ffmpeg-vpu] ERRO: SONAME ausente apos build: ${soname}" >&2
        exit 1
    fi
done

echo "[ffmpeg-vpu] Verificando hwaccels v4l2request compilados em libavcodec.so.60..."
python3 - "${BUILT_LIBDIR}/libavcodec.so.60" << 'EOF_V4L2'
import sys

raw = open(sys.argv[1], "rb").read()
required = (b"h264_v4l2request", b"hevc_v4l2request", b"vp9_v4l2request", b"mpeg2_v4l2request", b"vp8_v4l2request")
missing = [tok.decode() for tok in required if tok not in raw]
print("v4l2request strings checked:", [t.decode() for t in required], "missing:", missing)
if missing:
    raise SystemExit(f"Missing v4l2request hwaccels: {missing}")
EOF_V4L2

if [ -x /usr/bin/kodi-gbm ]; then
    echo "[ffmpeg-vpu] Verificando compatibilidade ABI de simbolos ELF contra /usr/bin/kodi-gbm..."
    python3 - "${BUILT_LIBDIR}" /usr/bin/kodi-gbm /usr/lib/kodi/addons/inputstream.ffmpegdirect/inputstream.ffmpegdirect.so << 'EOF_ABI'
import glob, os, struct, sys

libdir = sys.argv[1]
targets = [p for p in sys.argv[2:] if os.path.isfile(p)]

def read_dynsym(path, wanted_undef=True):
    with open(path, "rb") as f:
        ehdr = f.read(52)
        e_shoff, = struct.unpack_from("<I", ehdr, 32)
        e_shentsize, e_shnum, e_shstrndx = struct.unpack_from("<HHH", ehdr, 46)
        f.seek(e_shoff)
        shdrs = [struct.unpack("<IIIIIIIIII", f.read(40)) for _ in range(e_shnum)]
        dynsym = next(s for s in shdrs if s[1] == 11)
        strtab = shdrs[dynsym[6]]
        f.seek(strtab[4])
        strs = f.read(strtab[5])
        f.seek(dynsym[4])
        raw = f.read(dynsym[5])
        out = set()
        for off in range(0, len(raw), 16):
            st_name, st_value, st_size, st_info, st_other, st_shndx = struct.unpack_from("<IIIBBH", raw, off)
            if not st_name:
                continue
            is_undef = (st_shndx == 0)
            if is_undef == wanted_undef:
                end = strs.find(b"\x00", st_name)
                out.add(strs[st_name:end].decode("ascii", "ignore"))
        return out

defined = set()
for so in glob.glob(os.path.join(libdir, "lib*.so.*")):
    if os.path.isfile(so):
        defined.update(read_dynsym(so, wanted_undef=False))

prefixes = ("av_", "avcodec_", "avformat_", "avutil_", "avfilter_", "sws_", "swr_", "pp_")
for bin_path in targets:
    needed = {s for s in read_dynsym(bin_path, wanted_undef=True) if s.startswith(prefixes)}
    missing = sorted(s for s in needed if s not in defined)
    print(f"ABI check {os.path.basename(bin_path)}: needed={len(needed)} missing={len(missing)}")
    if missing:
        raise SystemExit(f"Missing symbols in {bin_path}: {missing[:20]}")
EOF_ABI
fi

if [ "$ADDED_VIRT" -eq 1 ] && [ "$KEEP_DEPS" -eq 0 ]; then
    echo "[ffmpeg-vpu] Removendo pacotes temporarios (.btv-ffmpeg-build) antes do ldd final..."
    apk del .btv-ffmpeg-build
    ADDED_VIRT=0
fi

if [ -x /usr/bin/kodi-gbm ]; then
    LDD_KODI_OUT=$(LD_LIBRARY_PATH="${BUILT_LIBDIR}" ldd /usr/bin/kodi-gbm 2>&1 || true)
    case "$LDD_KODI_OUT" in
        *"Not found"*)
            echo "[ffmpeg-vpu] ERRO: ldd /usr/bin/kodi-gbm reportou biblioteca ausente:" >&2
            printf '%s\n' "$LDD_KODI_OUT" | grep "Not found" >&2 || true
            exit 1
            ;;
    esac
fi

echo "[ffmpeg-vpu] Instalando bibliotecas em ${INSTALL_DIR}..."
NEW_DIR="${INSTALL_DIR}.new.$$"
OLD_DIR="${INSTALL_DIR}.old.$$"
mkdir -p "$(dirname "$INSTALL_DIR")"
rm -rf "$NEW_DIR" "$OLD_DIR"
cp -a "$BUILT_LIBDIR" "$NEW_DIR"
rm -rf "${NEW_DIR}/pkgconfig" "${NEW_DIR}/include" "${NEW_DIR}/share"
if [ -d "$INSTALL_DIR" ]; then
    mv "$INSTALL_DIR" "$OLD_DIR"
fi
mv "$NEW_DIR" "$INSTALL_DIR"
rm -rf "$OLD_DIR"

ls -la "$INSTALL_DIR"
echo "[ffmpeg-vpu] OK: FFmpeg ${FFMPEG_VERSION} V4L2-Request instalado e validado em ${INSTALL_DIR}"
