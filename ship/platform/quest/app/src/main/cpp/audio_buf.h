// The headset's sound path, minus Android: the /audio frame parser and the
// jitter buffer (docs/extensions/game/vr-head-look.md, "Sound"). audio.c
// owns the socket and AAudio; this file has no platform dependency, so
// ship/platform/quest/test/audio_test.c builds it on the host.
#ifndef H2QUEST_AUDIO_BUF_H
#define H2QUEST_AUDIO_BUF_H

#include <pthread.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#define AUDIO_CHANNELS 2
// A frame carries at most 20 ms (head_audio.rs MAX_FRAME_MS); the
// ceiling leaves room for a high rate.
#define AUDIO_FRAME_MAX 4096
#define AUDIO_HEADER 8

// ---- framing ---------------------------------------------------------------

typedef void (*audio_emit_fn)(void *ctx, uint32_t seq, const int16_t *pcm, uint32_t frames);

// Reassembles frames (u32 LE seq, u32 LE frames, frames * 4 bytes of s16le
// L R) from reads of any size.
struct audio_parser {
    uint8_t head[AUDIO_HEADER];
    uint32_t head_n;
    uint32_t seq, frames;
    uint32_t pay_n; // payload bytes held
    uint8_t pay[AUDIO_FRAME_MAX * AUDIO_CHANNELS * 2];
    uint32_t want_seq;
    bool have_seq;
    uint64_t gaps; // frames missing by sequence
};

void audio_parser_init(struct audio_parser *p);
// Consumes n bytes; calls emit once per whole frame. False on a bad frame
// size (the stream is out of step: the caller drops the connection).
bool audio_parser_feed(struct audio_parser *p, const uint8_t *data, size_t n, audio_emit_fn emit,
                       void *ctx);

// ---- jitter buffer ---------------------------------------------------------

struct audio_stats {
    uint64_t underruns; // device pulls that ran dry
    uint64_t overruns;  // times whole blocks were dropped
    uint32_t fill_ms;
};

struct audio_jitter {
    pthread_mutex_t lock;
    int16_t *buf; // cap frames, interleaved
    uint32_t cap;
    uint32_t head, fill; // frames
    uint32_t in_rate, out_rate;
    uint32_t target, high, block, xfade; // frames at in_rate
    double pos;                          // fractional read position past head
    bool primed;
    int16_t last[AUDIO_CHANNELS];
    struct audio_stats st;
};

// Holds about target_ms; past high_ms queued it drops whole blocks (about
// 5 ms, crossfaded) back to the target. Samples arrive at in_rate and are
// played at out_rate (linear resampling when they differ).
bool audio_jitter_init(struct audio_jitter *j, uint32_t in_rate, uint32_t out_rate,
                       uint32_t target_ms, uint32_t high_ms);
void audio_jitter_free(struct audio_jitter *j);
void audio_jitter_push(struct audio_jitter *j, const int16_t *pcm, uint32_t frames);
// Fills out with n frames: audio when primed, silence while it is not; an
// underrun fades out and re-primes to the target.
void audio_jitter_pull(struct audio_jitter *j, int16_t *out, uint32_t n);
struct audio_stats audio_jitter_stats(struct audio_jitter *j);

// One little-endian s16 from two bytes.
static inline int16_t audio_s16le(const uint8_t *b) {
    return (int16_t)(uint16_t)((uint16_t)b[0] | ((uint16_t)b[1] << 8));
}

#endif
