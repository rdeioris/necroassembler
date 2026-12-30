/* Runs a .neo file on Geolith's core (0.5.1, BSD-3-Clause; the Dockerfile fetches it) with no window, through its
   own headers' functions:
       geolith_run SYSTEM.zip ROM.neo aes|mvs FRAMES OUT [CARD|-] [F:N:BITS,...]
   Writes OUT/frame-N.ppm (320x256, the borders too) for the last frames, the memories as they are after the last,
   and OUT/audio.wav. Ports and bits are necro-vm's: 0 and 1 the pads, 2 the cabinet (coin 1, coin 2, service). */
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "geo.h"
#include "geo_lspc.h"
#include "geo_mixer.h"
#include "geo_neo.h"

enum { KEPT = 5 };
static uint32_t picture[LSPC_WIDTH * LSPC_SCANLINES];
static int16_t sound[65536];
static FILE *wav;
static size_t samples;
static unsigned held[4], mvs, card;

static void put32(uint32_t v) { for (int k = 0; k < 4; k++) fputc(v >> (8 * k), wav); }
static void put16(uint32_t v) { fputc(v, wav); fputc(v >> 8, wav); }
static void on_log(int level, const char *f, ...) {
    va_list a;
    if (level < GEO_LOG_WRN) return;
    va_start(a, f); vfprintf(stderr, f, a); va_end(a);
}
static void on_sound(size_t n) { samples += n; fwrite(sound, 2, n, wav); }
static unsigned pad(unsigned p) { return ~held[p] & 0xFF; }
static unsigned status_a(void) { return (~held[2] & 7) | 0x38; }
static unsigned status_b(void) {
    return 0x0F & ~((held[0] >> 8 & 3) | (held[1] >> 8 & 3) << 2) | (card ? 0 : 0x70);
}
static unsigned systype(void) { return mvs ? 0xBF : 0xFF; }
static unsigned dips(void) { return 0xFF; }

static void *slurp(const char *path, size_t *n) {
    FILE *f = fopen(path, "rb");
    if (!f) { perror(path); exit(1); }
    fseek(f, 0, SEEK_END); *n = ftell(f); rewind(f);
    void *d = malloc(*n);
    if (fread(d, 1, *n, f) != *n) exit(1);
    fclose(f);
    return d;
}
static void dump(const char *out, const char *name, unsigned kind) {
    char path[1024]; size_t n = 0;
    const void *d = geo_mem_ptr(kind, &n);
    snprintf(path, sizeof path, "%s/%s.bin", out, name);
    FILE *f = fopen(path, "wb");
    if (d) fwrite(d, 1, n, f);
    fclose(f);
}

int main(int argc, char **argv) {
    if (argc < 6) { fprintf(stderr, "usage: geolith_run SYSTEM.zip ROM.neo aes|mvs FRAMES OUT [CARD|-] [F:N:BITS,...]\n"); return 2; }
    mvs = !strcmp(argv[3], "mvs");
    int frames = atoi(argv[4]);
    const char *out = argv[5];
    char path[1024];
    size_t n;
    geo_log_set_callback(on_log);
    geo_set_region(REGION_US);
    geo_set_system(mvs ? SYSTEM_MVS : SYSTEM_AES);
    geo_set_adpcm_wrap(1);
    geo_mixer_set_raw(1);
    geo_mixer_set_rate(56319);     /* its own rate, so that it doesn't resample: 144 clocks a sample */
    geo_mixer_init();
    geo_mixer_set_buffer(sound);
    geo_mixer_set_callback(on_sound);
    geo_lspc_set_buffer(picture);
    geo_lspc_set_palette(0);
    geo_init();
    geo_set_region(REGION_US);
    if (!geo_bios_load_file(argv[1])) return 1;
    void *neo = slurp(argv[2], &n);
    if (!geo_neo_load(neo, n)) { fprintf(stderr, "the .neo was refused\n"); return 1; }
    if (argc > 6 && strcmp(argv[6], "-")) {
        card = 1;
        geo_savedata_load(GEO_SAVEDATA_MEMCARD, argv[6]);
    }
    for (unsigned p = 0; p < 2; p++) geo_input_set_callback(p, pad);
    geo_input_sys_set_callback(0, status_a);
    geo_input_sys_set_callback(1, status_b);
    geo_input_sys_set_callback(2, systype);
    geo_input_sys_set_callback(3, dips);
    snprintf(path, sizeof path, "%s/audio.wav", out);
    wav = fopen(path, "wb+");
    for (int k = 0; k < 44; k++) fputc(0, wav);
    geo_reset(1);
    for (int f = 0; f < frames + KEPT / 2 + 1; f++) {
        for (const char *s = argc > 7 ? argv[7] : ""; *s;) {
            int at, port, bits, used;
            if (sscanf(s, "%d:%d:%d%n", &at, &port, &bits, &used) != 3) break;
            if (at == f && port < 4) held[port] = bits;
            s += used; if (*s == ',') s++;
        }
        geo_exec();
        if (f + 1 == frames) {
            dump(out, "ram", GEO_MEMTYPE_MAINRAM); dump(out, "z80", GEO_MEMTYPE_Z80RAM);
            dump(out, "vram", GEO_MEMTYPE_VRAM); dump(out, "palette", GEO_MEMTYPE_PALRAM);
            dump(out, "backup", GEO_MEMTYPE_NVRAM); dump(out, "card", GEO_MEMTYPE_MEMCARD);
        }
        if (abs(f + 1 - frames) <= KEPT / 2) {
            snprintf(path, sizeof path, "%s/frame-%d.ppm", out, f + 1);
            FILE *p = fopen(path, "wb");
            fprintf(p, "P6 %d %d 255\n", LSPC_WIDTH, LSPC_HEIGHT);
            for (int k = 0; k < LSPC_WIDTH * LSPC_HEIGHT; k++) { fputc(picture[k] >> 16, p); fputc(picture[k] >> 8, p); fputc(picture[k], p); }
            fclose(p);
        }
    }
    uint32_t bytes = samples * 2;
    rewind(wav);
    fwrite("RIFF", 1, 4, wav); put32(36 + bytes); fwrite("WAVEfmt ", 1, 8, wav); put32(16); put16(1); put16(2);
    put32(55556); put32(55556 * 4); put16(4); put16(16); fwrite("data", 1, 4, wav); put32(bytes);
    fclose(wav);
    printf("%zu values in %d frames\n", samples, frames + KEPT / 2 + 1);
    return 0;
}
