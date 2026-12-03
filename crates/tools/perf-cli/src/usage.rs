// Shared with the shell completion generator.

pub const PROFILE_USAGE: &str = "usage: h2 profile <scenario> [options]
       h2 profile budget <trace.json> [--json]   (see h2 profile budget --help)
       h2 profile remote <dump.h2prof> [options] (see h2 profile remote --help)

Run a benchmark scenario repeatedly under the sampling profiler (and,
optionally, the timeline) and write profile.folded, profile.txt and
profile.json. `h2 bench list` names the scenarios.

  --out DIR         output directory (default $TMPDIR/h2profile)
  --seconds S       how long to keep running the scenario (default 3)
  --hz N            samples per second (default 1000)
  --top N           rows per table (default 25)
  --cpu             leave out samples where the thread was not running
  --by-category     root each folded stack at its category
  --no-insns        no guest-instruction leaf frames in the folded stacks
  --full-stacks     keep the start-up frames (main, lang_start) in them
  --timeline FILE   also write a Chrome/Perfetto trace JSON
  --cats SPEC       timeline categories (default: all but hle)
  --work DIR        build scratch (default $TMPDIR/h2perf-work)
  --disc ISO        for the boot scenario (default $H2_DISC)
  --quick           the scenarios' small workloads

Any run can be profiled without this command: set H2_PROFILE=<dir>
and/or H2_TIMELINE=<file.json> for a binary that opens a perf::Session
(docs/tools/perf/profiling.md).";

pub const BENCH_USAGE: &str = "usage:
  h2 bench [run] [--out DIR] [--label NAME] [--only PATTERN]... [--samples N]
           [--warmup N] [--frames N] [--work DIR] [--disc ISO] [--quick]
  h2 bench list
  h2 bench compare <base.json|DIR> [<new.json>] [--threshold PCT] [--json]

run      runs every scenario (or those whose name contains a PATTERN) and
         writes <DIR>/<unix time>-<label>.json (default DIR $TMPDIR/h2bench)
compare  compares two runs; with a directory and no second file, its two
         newest. Exits 1 when any scenario regressed by more than the
         threshold (default 5%) and twice its noise (MAD).";

pub const BUDGET_USAGE: &str = "usage: h2 profile budget <trace.json> [--json]

Split each frame of a timeline trace (H2_TIMELINE, or --timeline) into
the self time of the game thread's spans, with logical time, idle
advances, slices, accesses and vblanks per frame and the contended guest
memory lock waits (docs/live/sim-bench/notes/menu-budget.md). Record it with the default
categories (all but hle) or `all` to split HLE calls out of guest slices.";

pub const REMOTE_USAGE: &str = "usage: h2 profile remote <dump.h2prof> [options]

Symbolise a profile the Xbox app took (agent `profile.sample.stop`,
docs/apps/uwp-host/xbox.md \"Profiling on the console\") against the binaries
that were deployed, and print the top functions by self time; write
profile.folded, profile.txt and profile.json too.

  --image PE        a deployed image (h2game.dll, h2uwp.exe); repeat. The
                    generated module's entry table names guest functions
  --map MAP         an lld-link /map for the image of the same stem
                    (h2uwp.map for h2uwp.exe); repeat
  --names TSV       guest function names (disc/ghidra-functions.tsv)
  --out DIR         output directory (default: beside the dump, <stem>/)
  --top N           rows per table (default 40)
  --cpu             leave out samples where the thread was not running
  --by-category     root each folded stack at its category
  --full-stacks     keep the thread start-up frames in folded stacks";
