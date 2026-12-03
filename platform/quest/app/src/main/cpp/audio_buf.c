// The /audio frame parser and the jitter buffer (audio_buf.h).
#include "audio_buf.h"

#include <stdlib.h>
#include <string.h>

static uint32_t le32(const uint8_t *b) {
    return (uint32_t)b[0] | (uint32_t)b[1] << 8 | (uint32_t)b[2] << 16 | (uint32_t)b[3] << 24;
}

void audio_parser_init(struct audio_parser *p) {
    memset(p, 0, sizeof(*p));
}

bool audio_parser_feed(struct audio_parser *p, const uint8_t *data, size_t n, audio_emit_fn emit,
                       void *ctx) {
    while (n > 0) {
        if (p->head_n < AUDIO_HEADER) {
            size_t take = AUDIO_HEADER - p->head_n;
            if (take > n)
                take = n;
            memcpy(p->head + p->head_n, data, take);
            p->head_n += (uint32_t)take;
            data += take;
            n -= take;
            if (p->head_n < AUDIO_HEADER)
                break;
            p->seq = le32(p->head);
            p->frames = le32(p->head + 4);
            if (p->frames == 0 || p->frames > AUDIO_FRAME_MAX) {
                p->head_n = 0;
                return false;
            }
            p->pay_n = 0;
        }
        size_t need = (size_t)p->frames * AUDIO_CHANNELS * 2 - p->pay_n;
        size_t take = need < n ? need : n;
        memcpy(p->pay + p->pay_n, data, take);
        p->pay_n += (uint32_t)take;
        data += take;
        n -= take;
        if (take < need)
            break;
        int16_t pcm[AUDIO_FRAME_MAX * AUDIO_CHANNELS];
        for (uint32_t i = 0; i < p->frames * AUDIO_CHANNELS; i++)
            pcm[i] = audio_s16le(p->pay + 2 * i);
        if (p->have_seq && p->seq != p->want_seq)
            p->gaps += (uint32_t)(p->seq - p->want_seq);
        p->have_seq = true;
        p->want_seq = p->seq + 1;
        emit(ctx, p->seq, pcm, p->frames);
        p->head_n = 0;
    }
    return true;
}

bool audio_jitter_init(struct audio_jitter *j, uint32_t in_rate, uint32_t out_rate,
                       uint32_t target_ms, uint32_t high_ms) {
    memset(j, 0, sizeof(*j));
    if (in_rate == 0 || out_rate == 0 || high_ms <= target_ms)
        return false;
    j->in_rate = in_rate;
    j->out_rate = out_rate;
    j->target = (uint32_t)((uint64_t)in_rate * target_ms / 1000);
    j->high = (uint32_t)((uint64_t)in_rate * high_ms / 1000);
    j->block = in_rate / 200;
    j->xfade = j->block / 4;
    j->cap = j->high + 2 * AUDIO_FRAME_MAX;
    j->buf = calloc((size_t)j->cap * AUDIO_CHANNELS, sizeof(int16_t));
    if (!j->buf)
        return false;
    pthread_mutex_init(&j->lock, NULL);
    return true;
}

void audio_jitter_free(struct audio_jitter *j) {
    if (j->buf) {
        pthread_mutex_destroy(&j->lock);
        free(j->buf);
        j->buf = NULL;
    }
}

static int16_t *at(struct audio_jitter *j, uint32_t i) {
    return j->buf + (size_t)((j->head + i) % j->cap) * AUDIO_CHANNELS;
}

// Past `high` queued: skip whole blocks down to the target. The frames the
// skip lands on are blended from the ones it leaves, so the seam is a
// short crossfade, not a step.
static void trim(struct audio_jitter *j) {
    if (j->fill <= j->high)
        return;
    uint32_t skip = (j->fill - j->target) / j->block * j->block;
    if (skip < j->block || skip + j->xfade > j->fill)
        return;
    int32_t n = (int32_t)j->xfade + 1;
    for (uint32_t i = 0; i < j->xfade; i++) {
        int32_t t = (int32_t)i + 1;
        int16_t *a = at(j, i), *b = at(j, skip + i);
        for (int c = 0; c < AUDIO_CHANNELS; c++)
            b[c] = (int16_t)((a[c] * (n - t) + b[c] * t) / n);
    }
    j->head = (j->head + skip) % j->cap;
    j->fill -= skip;
    j->st.overruns++;
}

void audio_jitter_push(struct audio_jitter *j, const int16_t *pcm, uint32_t frames) {
    pthread_mutex_lock(&j->lock);
    if (frames > AUDIO_FRAME_MAX)
        frames = AUDIO_FRAME_MAX;
    // high + two frames of room: trim keeps fill under high between pushes.
    for (uint32_t i = 0; i < frames; i++) {
        int16_t *d = at(j, j->fill + i);
        d[0] = pcm[2 * i];
        d[1] = pcm[2 * i + 1];
    }
    j->fill += frames;
    trim(j);
    if (j->fill > j->cap - AUDIO_FRAME_MAX) {
        // trim could not (a tiny block): never run into the unread.
        uint32_t over = j->fill - (j->cap - AUDIO_FRAME_MAX);
        j->head = (j->head + over) % j->cap;
        j->fill -= over;
        j->st.overruns++;
    }
    pthread_mutex_unlock(&j->lock);
}

void audio_jitter_pull(struct audio_jitter *j, int16_t *out, uint32_t n) {
    pthread_mutex_lock(&j->lock);
    uint32_t done = 0;
    if (j->primed || j->fill >= j->target) {
        j->primed = true;
        double step = (double)j->in_rate / (double)j->out_rate;
        while (done < n) {
            uint32_t idx = (uint32_t)j->pos;
            double f = j->pos - idx;
            if (idx + (f > 0.0 ? 2 : 1) > j->fill)
                break;
            const int16_t *a = at(j, idx);
            if (f > 0.0) {
                const int16_t *b = at(j, idx + 1);
                for (int c = 0; c < AUDIO_CHANNELS; c++)
                    out[2 * done + c] = (int16_t)(a[c] + (b[c] - a[c]) * f);
            } else {
                out[2 * done] = a[0];
                out[2 * done + 1] = a[1];
            }
            done++;
            j->pos += step;
        }
        uint32_t used = (uint32_t)j->pos;
        if (used > j->fill)
            used = j->fill;
        j->head = (j->head + used) % j->cap;
        j->fill -= used;
        j->pos -= used;
        if (done > 0) {
            j->last[0] = out[2 * (done - 1)];
            j->last[1] = out[2 * (done - 1) + 1];
        }
        if (done < n) {
            // Ran dry: fade the last sample out over what is left (up to
            // 2 ms), then silence, and fill to the target before playing.
            j->st.underruns++;
            j->primed = false;
            j->pos = 0;
            uint32_t fade = j->out_rate / 500, left = n - done;
            if (fade > left)
                fade = left;
            for (uint32_t i = 0; i < fade; i++)
                for (int c = 0; c < AUDIO_CHANNELS; c++)
                    out[2 * (done + i) + c] =
                        (int16_t)((int32_t)j->last[c] * (int32_t)(fade - i - 1) / (int32_t)fade);
            done += fade;
            j->last[0] = j->last[1] = 0;
        }
    }
    if (done < n)
        memset(out + 2 * done, 0, (size_t)(n - done) * AUDIO_CHANNELS * sizeof(int16_t));
    pthread_mutex_unlock(&j->lock);
}

struct audio_stats audio_jitter_stats(struct audio_jitter *j) {
    pthread_mutex_lock(&j->lock);
    struct audio_stats s = j->st;
    s.fill_ms = (uint32_t)((uint64_t)j->fill * 1000 / j->in_rate);
    pthread_mutex_unlock(&j->lock);
    return s;
}
