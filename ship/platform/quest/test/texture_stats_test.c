#include "texture_stats.h"

// cc -Wall -Wextra -Werror -I ship/platform/quest/app/src/main/cpp \
//   ship/platform/quest/test/texture_stats_test.c -o "$TMPDIR/texture_stats_test"
// "$TMPDIR/texture_stats_test"

#include <stdio.h>

static int fail(const char *what) {
    fprintf(stderr, "FAIL: %s\n", what);
    return 1;
}

int main(void) {
    struct texture_stats stats;
    texture_stats_reset(&stats);
    if (texture_stats_observe(&stats, 0, 10)) return fail("zero PTS is missing data");
    if (!texture_stats_observe(&stats, 1, 100)) return fail("first PTS is fresh");
    if (texture_stats_observe(&stats, 1, 200)) return fail("retained PTS is not fresh");
    if (stats.last_gap_ns != 0 || stats.longest_gap_ns != 0)
        return fail("retained PTS does not close a gap");
    if (!texture_stats_observe(&stats, 2, 300)) return fail("second PTS is fresh");
    if (stats.gap_count != 1 || stats.last_gap_ns != 200 || stats.longest_gap_ns != 200)
        return fail("gap spans fresh PTS observations");

    // A report boundary resets its per-window count, not the PTS latch.
    unsigned next_window_fresh = 0;
    if (texture_stats_observe(&stats, 2, 400)) next_window_fresh++;
    if (texture_stats_observe(&stats, 3, 500)) next_window_fresh++;
    if (next_window_fresh != 1) return fail("same PTS across reports is deduplicated");
    if (stats.gap_count != 2 || stats.last_gap_ns != 200 || stats.longest_gap_ns != 200)
        return fail("complete gap updates across reports");
    if (texture_stats_current_gap(&stats, 900) != 400)
        return fail("ongoing gap stays separate from completed maximum");

    texture_stats_reset(&stats);
    if (texture_stats_current_gap(&stats, 1000) != 0 || stats.last_pts_us != 0)
        return fail("stream reset makes missing data explicit");
    puts("texture_stats_test: ok");
    return 0;
}
