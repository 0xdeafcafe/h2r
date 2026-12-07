// Host test for audio_buf.c: the /audio frame parser (partial reads, byte
// order, bad sizes) and the jitter buffer (priming, underrun, overrun,
// resampling). The frame layout is head_audio.rs's.
//
//   cc -Wall -Wextra -I ship/platform/quest/app/src/main/cpp ship/platform/quest/app/src/main/cpp/audio_buf.c ship/platform/quest/test/audio_test.c -lpthread -o /tmp/audio_test && /tmp/audio_test
#include "audio_buf.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define CHECK(c)                                                                         \
    do {                                                                                 \
        if (!(c)) {                                                                      \
            fprintf(stderr, "%s:%d: failed: %s\n", __FILE__, __LINE__, #c);              \
            exit(1);                                                                     \
        }                                                                                \
    } while (0)

struct got {
    uint32_t frames_seen, count, last_seq;
    int16_t first[64];
};

static void collect(void *ctx, uint32_t seq, const int16_t *pcm, uint32_t frames) {
    struct got *g = ctx;
    if (g->count == 0)
        memcpy(g->first, pcm, sizeof(int16_t) * 2 * (frames < 32 ? frames : 32));
    g->frames_seen += frames;
    g->count++;
    g->last_seq = seq;
}

// One wire frame: seq, frames, then frames of (L, R) from `base`.
static size_t wire(uint8_t *out, uint32_t seq, uint32_t frames, int16_t base) {
    size_t n = 0;
    for (int i = 0; i < 4; i++)
        out[n++] = (uint8_t)(seq >> (8 * i));
    for (int i = 0; i < 4; i++)
        out[n++] = (uint8_t)(frames >> (8 * i));
    for (uint32_t f = 0; f < frames; f++)
        for (int c = 0; c < 2; c++) {
            uint16_t v = (uint16_t)(int16_t)(base + (int16_t)f * 2 + c);
            out[n++] = (uint8_t)(v & 0xff);
            out[n++] = (uint8_t)(v >> 8);
        }
    return n;
}

static void test_byte_order(void) {
    // L = 0x1234, R = -2 (0xFFFE) on the wire as little endian.
    uint8_t b[AUDIO_HEADER + 4] = {7, 0, 0, 0, 1, 0, 0, 0, 0x34, 0x12, 0xFE, 0xFF};
    struct audio_parser p;
    struct got g = {0};
    audio_parser_init(&p);
    CHECK(audio_parser_feed(&p, b, sizeof b, collect, &g));
    CHECK(g.count == 1 && g.last_seq == 7 && g.frames_seen == 1);
    CHECK(g.first[0] == 0x1234 && g.first[1] == -2);
    CHECK(audio_s16le((const uint8_t[]){0x00, 0x80}) == -32768);
}

static void test_partial_reads(void) {
    uint8_t stream[8192];
    size_t n = 0;
    for (uint32_t seq = 0; seq < 5; seq++)
        n += wire(stream + n, seq, 37 + seq, (int16_t)(seq * 100));
    // Every chunk size, including 1 byte (splits the header and each sample).
    for (size_t chunk = 1; chunk <= 41; chunk += (chunk < 9 ? 1 : 8)) {
        struct audio_parser p;
        struct got g = {0};
        audio_parser_init(&p);
        for (size_t at = 0; at < n; at += chunk) {
            size_t take = n - at < chunk ? n - at : chunk;
            CHECK(audio_parser_feed(&p, stream + at, take, collect, &g));
        }
        CHECK(g.count == 5);
        CHECK(g.frames_seen == 37 + 38 + 39 + 40 + 41);
        CHECK(g.last_seq == 4 && p.gaps == 0);
    }
}

static void test_bad_size_and_gaps(void) {
    struct audio_parser p;
    struct got g = {0};
    uint8_t b[AUDIO_HEADER + 64];
    audio_parser_init(&p);
    uint8_t zero[AUDIO_HEADER] = {0};
    CHECK(!audio_parser_feed(&p, zero, sizeof zero, collect, &g)); // 0 frames
    uint8_t huge[AUDIO_HEADER] = {0, 0, 0, 0, 0xFF, 0xFF, 0, 0};
    audio_parser_init(&p);
    CHECK(!audio_parser_feed(&p, huge, sizeof huge, collect, &g));
    // A skipped sequence is counted.
    audio_parser_init(&p);
    size_t n = wire(b, 3, 4, 0);
    CHECK(audio_parser_feed(&p, b, n, collect, &g));
    n = wire(b, 6, 4, 0);
    CHECK(audio_parser_feed(&p, b, n, collect, &g));
    CHECK(p.gaps == 2);
}

static void push_ms(struct audio_jitter *j, int ms, int16_t v) {
    uint32_t frames = j->in_rate * (uint32_t)ms / 1000;
    int16_t *pcm = malloc(sizeof(int16_t) * 2 * frames);
    for (uint32_t i = 0; i < frames * 2; i++)
        pcm[i] = v;
    audio_jitter_push(j, pcm, frames);
    free(pcm);
}

static void test_prime_and_underrun(void) {
    struct audio_jitter j;
    CHECK(audio_jitter_init(&j, 48000, 48000, 50, 90));
    int16_t out[960 * 2];
    push_ms(&j, 20, 1000); // below the target: silence, not a partial play
    audio_jitter_pull(&j, out, 480);
    CHECK(out[0] == 0 && out[2 * 479] == 0 && j.st.underruns == 0);
    push_ms(&j, 40, 1000); // 60 ms queued: primed
    audio_jitter_pull(&j, out, 480);
    CHECK(out[0] == 1000 && out[2 * 479 + 1] == 1000);
    // Drain it: the pull that runs dry fades out, counts once, re-primes.
    for (int i = 0; i < 6; i++)
        audio_jitter_pull(&j, out, 480);
    CHECK(j.st.underruns == 1);
    CHECK(out[2 * 479] == 0); // silence at the end
    // The fade steps down, never jumps from full level to zero.
    int16_t prev = 1000;
    int first_pad = -1;
    for (int i = 0; i < 480; i++) {
        if (out[2 * i] != 1000 && first_pad < 0)
            first_pad = i;
        if (first_pad >= 0 && i >= first_pad && i < first_pad + 20) {
            CHECK(abs(out[2 * i] - prev) <= 1000 / 4);
            prev = out[2 * i];
        }
    }
    audio_jitter_pull(&j, out, 480); // re-priming: silence, no second count
    CHECK(out[0] == 0 && j.st.underruns == 1);
    audio_jitter_free(&j);
}

static void test_overrun_drops_whole_blocks(void) {
    struct audio_jitter j;
    CHECK(audio_jitter_init(&j, 48000, 48000, 50, 90));
    for (int i = 0; i < 12; i++) // 240 ms in 20 ms frames, nothing played
        push_ms(&j, 20, 500);
    struct audio_stats s = audio_jitter_stats(&j);
    CHECK(s.overruns >= 1);
    CHECK(s.fill_ms <= 90 && s.fill_ms >= 40);
    // The drop is whole blocks (5 ms): the fill stays on the block grid
    // relative to the frames pushed.
    CHECK((12u * 960 - j.fill) % j.block == 0);
    // Constant signal in, constant out across the crossfade seams.
    int16_t out[480 * 2];
    audio_jitter_pull(&j, out, 480);
    for (int i = 0; i < 480 * 2; i++)
        CHECK(out[i] == 500);
    audio_jitter_free(&j);
}

static void test_resample(void) {
    struct audio_jitter j;
    CHECK(audio_jitter_init(&j, 44100, 48000, 50, 90));
    // A ramp at 44.1k plays slower per output frame: 48000 out frames
    // consume 44100 in frames.
    uint32_t total = 44100 * 60 / 1000;
    int16_t *pcm = malloc(sizeof(int16_t) * 2 * total);
    for (uint32_t i = 0; i < total; i++)
        pcm[2 * i] = pcm[2 * i + 1] = (int16_t)(i / 4);
    audio_jitter_push(&j, pcm, total);
    free(pcm);
    uint32_t before = j.fill;
    int16_t out[1000 * 2];
    audio_jitter_pull(&j, out, 1000);
    uint32_t used = before - j.fill;
    // 1000 out frames at 44100/48000 is 918.75 in frames (+/- the fraction).
    CHECK(used >= 917 && used <= 919);
    for (int i = 1; i < 1000; i++)
        CHECK(out[2 * i] >= out[2 * (i - 1)]); // still a rising ramp
    audio_jitter_free(&j);
}

int main(void) {
    test_byte_order();
    test_partial_reads();
    test_bad_size_and_gaps();
    test_prime_and_underrun();
    test_overrun_drops_whole_blocks();
    test_resample();
    printf("audio_test: ok\n");
    return 0;
}
