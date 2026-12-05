# Kernel scheduler overhead: lab profile 0078

Evidence for [scheduler.md](../scheduler.md).

## 2026-12-05: where the HLE kernel's per-slice time goes

Master at `a2567b4737`, a lab profile on Delta 05a (flat, perf build; the
guest runs on the thread named `main`), 26.73 s at 1000 Hz. Source:
`~/.config/rush/keep/h2recomp-b5afe71a/cc8c7878/lab/0078/profile/`
(`profile.txt`, `profile.folded`, `profile.json`).

3,195 samples, 1,507 on CPU; the rest are paced waits. The `kernel`
category is 342 of the on-CPU samples (23%).

Inclusive counts and callers come from `profile.folded`: each line is one
stack and its self count; a frame's inclusive count is the sum over the
lines it appears in, counted once per line.

| Frame | Incl. | Self | Called from | What it spends on |
|---|---|---|---|---|
| `Machine::run` (less `Runner::run_from`, 591) | 363 | 18 | `boot::run_configured` | the loop below, two `Memory::lock`s |
| `Core::wake` | 221 | 25 | `Machine::run` only | everything in this table down to `wake_waiters` |
| `Core::acquire` | 77 | 18 | `wake` (per waiter, per pass) | `ensure_object` 24, `Vec` growth 21, frees 9 |
| `Core::collect_objects` | 37 | 1 | `wake` | the filter closure 28: a handle-table scan per owned object |
| `Periodic::fire` | 31 | 16 | `wake` via `fire_periodic` | `__udivti3` 15: a 128-bit divide for the deadline on every call |
| `TaggedAllocator::alloc` under `wake` | 22 | | `wake` | per-pass `Vec`s: each waiter's state clone, the sleeper list, the rebuilt wait queue |
| `wake_waiters` sleeper scan | 11 | 3 | `wake` | `BTreeMap` walk of every thread record |
| `drain_deferred_into_failures` | 42 | 9 | `Machine::run` | `drain_locked` 33, its collected `Vec` 23 |
| `Machine::collect_threads` | 26 | 18 | `Machine::run` | a walk of every record each slice for a new thread |
| `Memory::lock` | 29 | 9 | `Machine::run` 24 | `Mutex::try_lock` 12, TLS lookups 7 |
| `Core::ensure_object` | 24 | 24 | `acquire` | three map lookups and a 16-byte guest read per object |
| `WriteWatch::mark` | 12 | 12 | `Guest::write_bytes` 11 | outside the kernel |
| `Core::file_call_with` | 13 | 0 | `Kernel::invoke` | `Vfs::read` 9, `Vfs::write` 3 |

Ranking by what a change can remove, heaviest first:

1. `wake`'s per-pass allocation (alloc 22, acquire's growth and frees 30):
   about 50 samples.
2. `collect_objects`' handle scans: 37.
3. `Periodic::fire`'s divide: 15 of its 31.
4. `drain_deferred_into_failures` on an empty queue: up to 42.
5. `collect_threads` with no new thread: 26.
6. `ensure_object` (24) and `Memory::lock` (29): kept, see
   [scheduler.md](../scheduler.md), "Not verified".

### Reproduce

```sh
python3 - profile.folded <<'EOF'
import sys, collections
inc = collections.Counter()
for line in open(sys.argv[1]):
    stack, _, n = line.rstrip().rpartition(' ')
    for f in set(stack.split(';')):
        inc[f] += int(n)
for f, n in inc.most_common():
    if 'kernel' in f:
        print(n, f[:120])
EOF
```

The change that follows this profile (the branch that adds this note) has
not been profiled yet; the next lab profile of master gives its numbers.
