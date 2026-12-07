// Spatiotemporal blue noise for the froxel grid's jitter and the apply's
// dither (docs/engine/native-render/lighting/dynamic-live-gi.md, "Haze and
// shafts"; Wolfe et al., "Spatiotemporal Blue Noise Masks", EGSR 2022):
// a 64 x 64 x 16 scalar mask by void and cluster (Ulichney 1993) with the
// paper's energy, a Gaussian over space inside each slice plus a Gaussian
// over time at each pixel, both toroidal, sigma 1.9.
//
// Writes crates/engine/native-render/src/stbn_64x64x16.bin: one byte a
// texel, x fastest, then y, then the slice; value (rank * 256) / N.
//
//   cc -O2 -o /tmp/stbn scripts/stbn.c -lm && /tmp/stbn crates/engine/native-render/src/stbn_64x64x16.bin
//
// Fixed seed: the output is the same on every run.

#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define W 64
#define T 16
#define N (W * W * T)
#define R 8 /* the spatial kernel's reach, texels */

static double ks[2 * R + 1][2 * R + 1];
static double kt[T];
static double energy[N];
static uint8_t on[N];
static int rank_of[N];

static int at(int x, int y, int t) {
    return ((t & (T - 1)) * W + (y & (W - 1))) * W + (x & (W - 1));
}

static void splat(int i, double sign) {
    int x = i % W, y = (i / W) % W, t = i / (W * W);
    for (int dy = -R; dy <= R; dy++)
        for (int dx = -R; dx <= R; dx++)
            energy[at(x + dx, y + dy, t)] += sign * ks[dy + R][dx + R];
    // Time at the same pixel; dt 0 is the spatial kernel's centre already.
    for (int dt = 1; dt < T; dt++)
        energy[at(x, y, t + dt)] += sign * kt[dt];
}

static int extreme(int want_on, int largest) {
    int best = -1;
    for (int i = 0; i < N; i++) {
        if (on[i] != want_on) continue;
        if (best < 0 || (largest ? energy[i] > energy[best] : energy[i] < energy[best])) best = i;
    }
    return best;
}

static uint64_t rng = 0x9e3779b97f4a7c15ull;
static uint32_t next(void) {
    rng ^= rng << 13;
    rng ^= rng >> 7;
    rng ^= rng << 17;
    return (uint32_t)(rng >> 16);
}

int main(int argc, char **argv) {
    if (argc != 2) {
        fprintf(stderr, "usage: stbn <out.bin>\n");
        return 2;
    }
    const double s = 1.9;
    for (int dy = -R; dy <= R; dy++)
        for (int dx = -R; dx <= R; dx++)
            ks[dy + R][dx + R] = exp(-(dx * dx + dy * dy) / (2 * s * s));
    for (int dt = 0; dt < T; dt++) {
        int d = dt < T - dt ? dt : T - dt;
        kt[dt] = exp(-(d * d) / (2 * s * s));
    }
    // The initial pattern: a tenth of the texels, then swap the tightest
    // cluster into the largest void until they are the same texel.
    int ones = N / 10;
    for (int k = 0; k < ones;) {
        int i = next() % N;
        if (!on[i]) {
            on[i] = 1;
            splat(i, 1);
            k++;
        }
    }
    for (;;) {
        int c = extreme(1, 1);
        on[c] = 0;
        splat(c, -1);
        int v = extreme(0, 0);
        if (v == c) {
            on[c] = 1;
            splat(c, 1);
            break;
        }
        on[v] = 1;
        splat(v, 1);
    }
    static uint8_t initial[N];
    static double initial_energy[N];
    memcpy(initial, on, sizeof on);
    memcpy(initial_energy, energy, sizeof energy);
    // Phase 1: take the tightest clusters away, ranks down from ones - 1.
    for (int r = ones - 1; r >= 0; r--) {
        int c = extreme(1, 1);
        on[c] = 0;
        splat(c, -1);
        rank_of[c] = r;
    }
    // Phases 2 and 3: fill the largest voids, ranks up from ones.
    memcpy(on, initial, sizeof on);
    memcpy(energy, initial_energy, sizeof energy);
    for (int r = ones; r < N; r++) {
        int v = extreme(0, 0);
        on[v] = 1;
        splat(v, 1);
        rank_of[v] = r;
    }
    static uint8_t out[N];
    for (int i = 0; i < N; i++) out[i] = (uint8_t)(((int64_t)rank_of[i] * 256) / N);
    FILE *f = fopen(argv[1], "wb");
    if (!f || fwrite(out, 1, N, f) != N) {
        fprintf(stderr, "stbn: cannot write %s\n", argv[1]);
        return 1;
    }
    fclose(f);
    return 0;
}
