#ifndef H2QUEST_TEXTURE_STATS_H
#define H2QUEST_TEXTURE_STATS_H

#include <stdbool.h>
#include <stdint.h>

/// Distinct SurfaceTexture presentation timestamps and the monotonic
/// intervals between them. This observes texture latches, not xrEndFrame.
struct texture_stats {
    uint64_t last_pts_us;
    uint64_t last_ns;
    uint64_t gap_count;
    uint64_t last_gap_ns;
    uint64_t longest_gap_ns;
};

static inline void texture_stats_reset(struct texture_stats *stats) {
    *stats = (struct texture_stats){0};
}

/// Returns true only when a nonzero timestamp differs from the last one.
/// `observed_ns` must use CLOCK_MONOTONIC. Repeated observations of the
/// retained SurfaceTexture image do not count as a fresh texture.
static inline bool texture_stats_observe(struct texture_stats *stats,
                                         uint64_t pts_us,
                                         uint64_t observed_ns) {
    if (!pts_us || pts_us == stats->last_pts_us)
        return false;
    if (stats->last_ns) {
        stats->gap_count++;
        stats->last_gap_ns = observed_ns - stats->last_ns;
        if (stats->last_gap_ns > stats->longest_gap_ns)
            stats->longest_gap_ns = stats->last_gap_ns;
    }
    stats->last_pts_us = pts_us;
    stats->last_ns = observed_ns;
    return true;
}

static inline uint64_t texture_stats_current_gap(const struct texture_stats *stats,
                                                 uint64_t now_ns) {
    return stats->last_ns ? now_ns - stats->last_ns : 0;
}

#endif
