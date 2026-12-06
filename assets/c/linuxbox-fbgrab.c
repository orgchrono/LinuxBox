/* LinuxBox C11 /dev/fb0 PNG screen capture helper (no external libs). */
#define _POSIX_C_SOURCE 200809L

#include <errno.h>
#include <fcntl.h>
#include <linux/fb.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <unistd.h>

static uint32_t crc32_update(uint32_t crc, const uint8_t *buf, size_t len) {
    crc = ~crc;
    for (size_t i = 0; i < len; i++) {
        crc ^= buf[i];
        for (int b = 0; b < 8; b++) {
            uint32_t mask = (uint32_t)(-(int32_t)(crc & 1u));
            crc = (crc >> 1) ^ (0xEDB88320u & mask);
        }
    }
    return ~crc;
}

static void put_be32(uint8_t *dst, uint32_t v) {
    dst[0] = (uint8_t)((v >> 24) & 0xFFu);
    dst[1] = (uint8_t)((v >> 16) & 0xFFu);
    dst[2] = (uint8_t)((v >> 8) & 0xFFu);
    dst[3] = (uint8_t)(v & 0xFFu);
}

static int write_all(int fd, const uint8_t *buf, size_t len) {
    size_t off = 0;
    while (off < len) {
        ssize_t n = write(fd, buf + off, len - off);
        if (n < 0) {
            if (errno == EINTR) continue;
            return -1;
        }
        if (n == 0) return -1;
        off += (size_t)n;
    }
    return 0;
}

static int write_png_chunk(int fd, const char tag[4], const uint8_t *data, uint32_t len) {
    uint8_t hdr[8];
    put_be32(hdr, len);
    memcpy(hdr + 4, tag, 4);
    if (write_all(fd, hdr, 8) != 0) return -1;
    if (len > 0 && write_all(fd, data, len) != 0) return -1;
    uint32_t crc = crc32_update(0u, (const uint8_t *)tag, 4u);
    if (len > 0) crc = crc32_update(crc, data, len);
    uint8_t tail[4];
    put_be32(tail, crc);
    return write_all(fd, tail, 4);
}

static uint32_t adler32_update(uint32_t s, const uint8_t *buf, size_t len) {
    uint32_t a = s & 0xFFFFu, b = (s >> 16) & 0xFFFFu;
    for (size_t i = 0; i < len; i++) {
        a = (a + buf[i]) % 65521u;
        b = (b + a) % 65521u;
    }
    return (b << 16) | a;
}

static uint8_t chan8(uint32_t px, const struct fb_bitfield *bf, uint8_t fallback_shift, uint8_t fallback_bits) {
    uint32_t bits = bf->length;
    uint32_t off = bf->offset;
    if (bits == 0u || bits > 8u || off + bits > 32u) {
        bits = fallback_bits;
        off = fallback_shift;
    }
    uint32_t mask = (1u << bits) - 1u;
    uint32_t v = (px >> off) & mask;
    return (bits == 8u) ? (uint8_t)v : (uint8_t)((v * 255u) / mask);
}

static void unpack_scanline(uint8_t *rgb, const uint8_t *src, uint32_t w, uint32_t bpp, const struct fb_var_screeninfo *vi) {
    if (bpp == 32u) {
        for (uint32_t x = 0; x < w; x++) {
            uint32_t px = (uint32_t)src[x * 4u] | ((uint32_t)src[x * 4u + 1u] << 8)
                | ((uint32_t)src[x * 4u + 2u] << 16) | ((uint32_t)src[x * 4u + 3u] << 24);
            rgb[x * 3u + 0u] = chan8(px, &vi->red, 16u, 8u);
            rgb[x * 3u + 1u] = chan8(px, &vi->green, 8u, 8u);
            rgb[x * 3u + 2u] = chan8(px, &vi->blue, 0u, 8u);
        }
    } else if (bpp == 24u) {
        for (uint32_t x = 0; x < w; x++) {
            rgb[x * 3u + 0u] = src[x * 3u + 2u];
            rgb[x * 3u + 1u] = src[x * 3u + 1u];
            rgb[x * 3u + 2u] = src[x * 3u + 0u];
        }
    } else {
        for (uint32_t x = 0; x < w; x++) {
            uint32_t px = (uint32_t)src[x * 2u] | ((uint32_t)src[x * 2u + 1u] << 8);
            rgb[x * 3u + 0u] = chan8(px, &vi->red, 11u, 5u);
            rgb[x * 3u + 1u] = chan8(px, &vi->green, 5u, 6u);
            rgb[x * 3u + 2u] = chan8(px, &vi->blue, 0u, 5u);
        }
    }
}

int main(int argc, char **argv) {
    int out_fd = STDOUT_FILENO, fb = -1, rc = 1;
    void *mapped = NULL;
    size_t map_len = 0;
    uint8_t *raw = NULL, *scan = NULL, *idat = NULL;

    if (argc >= 3 && strcmp(argv[1], "-o") == 0) {
        out_fd = open(argv[2], O_WRONLY | O_CREAT | O_TRUNC | O_CLOEXEC, 0644);
        if (out_fd < 0) { perror("open output"); return 1; }
    }
    fb = open("/dev/fb0", O_RDONLY | O_CLOEXEC);
    if (fb < 0) { perror("open /dev/fb0"); goto cleanup; }

    struct fb_var_screeninfo vinfo;
    struct fb_fix_screeninfo finfo;
    memset(&vinfo, 0, sizeof(vinfo));
    memset(&finfo, 0, sizeof(finfo));
    if (ioctl(fb, FBIOGET_VSCREENINFO, &vinfo) != 0 || ioctl(fb, FBIOGET_FSCREENINFO, &finfo) != 0) {
        perror("fb ioctl"); goto cleanup;
    }

    uint32_t w = vinfo.xres, h = vinfo.yres, bpp = vinfo.bits_per_pixel;
    uint32_t bytes_pp = bpp / 8u;
    uint32_t stride = finfo.line_length ? finfo.line_length : (w * bytes_pp);
    if (w == 0 || h == 0 || w > 4096 || h > 4096 || (bpp != 32 && bpp != 24 && bpp != 16)
        || ((size_t)vinfo.xoffset + w) * bytes_pp > (size_t)stride) {
        fprintf(stderr, "unsupported fb geometry %ux%u bpp=%u\n", w, h, bpp);
        goto cleanup;
    }

    size_t need_bytes = ((size_t)vinfo.yoffset + (size_t)h) * (size_t)stride;
    size_t yres_v = vinfo.yres_virtual >= h ? (size_t)vinfo.yres_virtual : (size_t)h;
    map_len = finfo.smem_len ? (size_t)finfo.smem_len : (size_t)stride * yres_v;
    const uint8_t *base = NULL;
    size_t base_yoff = (size_t)vinfo.yoffset;

    if (map_len >= need_bytes) {
        mapped = mmap(NULL, map_len, PROT_READ, MAP_SHARED, fb, 0);
        if (mapped == MAP_FAILED) mapped = NULL;
        else base = (const uint8_t *)mapped;
    }
    if (!base) {
        size_t fb_bytes = (size_t)stride * (size_t)h;
        raw = (uint8_t *)malloc(fb_bytes);
        if (!raw) goto cleanup;
        size_t got = 0;
        while (got < fb_bytes) {
            ssize_t n = pread(fb, raw + got, fb_bytes - got, (off_t)(base_yoff * (size_t)stride + got));
            if (n < 0 && errno == EINTR) continue;
            if (n <= 0) break;
            got += (size_t)n;
        }
        if (got < fb_bytes) goto cleanup;
        base = raw;
        base_yoff = 0;
    }

    size_t row_bytes = 1u + (size_t)w * 3u;
    size_t scan_total = row_bytes * (size_t)h;
    scan = (uint8_t *)malloc(scan_total);
    if (!scan) goto cleanup;
    for (uint32_t y = 0; y < h; y++) {
        const uint8_t *src = base + (base_yoff + (size_t)y) * (size_t)stride + (size_t)vinfo.xoffset * bytes_pp;
        uint8_t *dst = scan + (size_t)y * row_bytes;
        dst[0] = 0u;
        unpack_scanline(dst + 1, src, w, bpp, &vinfo);
    }

    size_t n_blocks = (scan_total + 65534u) / 65535u;
    size_t idat_len = 2u + n_blocks * 5u + scan_total + 4u;
    idat = (uint8_t *)malloc(idat_len);
    if (!idat) goto cleanup;
    idat[0] = 0x78u; idat[1] = 0x01u;
    size_t ipos = 2u, spos = 0u;
    while (spos < scan_total) {
        size_t chunk = scan_total - spos;
        if (chunk > 65535u) chunk = 65535u;
        idat[ipos++] = (spos + chunk >= scan_total) ? 1u : 0u;
        idat[ipos++] = (uint8_t)(chunk & 0xFFu);
        idat[ipos++] = (uint8_t)((chunk >> 8) & 0xFFu);
        idat[ipos++] = (uint8_t)((~chunk) & 0xFFu);
        idat[ipos++] = (uint8_t)(((~chunk) >> 8) & 0xFFu);
        memcpy(idat + ipos, scan + spos, chunk);
        ipos += chunk; spos += chunk;
    }
    put_be32(idat + ipos, adler32_update(1u, scan, scan_total));

    static const uint8_t png_sig[8] = {0x89u, 'P', 'N', 'G', 0x0Du, 0x0Au, 0x1Au, 0x0Au};
    uint8_t ihdr[13];
    put_be32(ihdr, w); put_be32(ihdr + 4, h);
    ihdr[8] = 8u; ihdr[9] = 2u; ihdr[10] = 0u; ihdr[11] = 0u; ihdr[12] = 0u;

    if (write_all(out_fd, png_sig, 8u) == 0 && write_png_chunk(out_fd, "IHDR", ihdr, 13u) == 0
        && write_png_chunk(out_fd, "IDAT", idat, (uint32_t)idat_len) == 0
        && write_png_chunk(out_fd, "IEND", NULL, 0u) == 0) {
        rc = 0;
    }

cleanup:
    free(idat);
    free(scan);
    free(raw);
    if (mapped) munmap(mapped, map_len);
    if (fb >= 0) close(fb);
    if (out_fd != STDOUT_FILENO && out_fd >= 0) close(out_fd);
    return rc;
}
