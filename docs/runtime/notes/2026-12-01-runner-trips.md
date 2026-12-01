# The runner's trips: the retail image's sites and the wasm boot

Evidence for [runner-trips.md](../runner-trips.md) and the wasm tier's host
calls in place ([wasm-tier.md](../../recompiler/wasmgen/wasm-tier.md),
"Host calls in place").

## 2026-12-01: sites and boot trips

Taken on the branch that adds the census and host calls in place, on top
of commit `07ca79049`, on an Apple silicon Mac, debug test profile.

### The module's direct sites

```sh
H2_XBE=<default.xbe> cargo xtask test -p wasmgen --disc -E 'test(image_lifts)'
```

`tests/image.rs` prints `wasmgen::Sites` for the lifted retail image
(18,647 owners, 159 MB module):

| Site | Count |
|---|---|
| calls to a function entry | 48,374 |
| calls to no entry | 0 |
| calls through a register or memory | 4,710 |
| calls that are not a site (continuation not a selector of the caller) | 573 |
| tail jumps to a function entry | 1,490 |
| tail jumps to no entry | 0 |
| tail jumps through a register or memory | 81 |
| returns | 24,318 |

Before host calls in place, a call to an entry the runtime overrides or
watches, and a call or jump through a register or memory that lands on no
function entry (a kernel import's thunk, a Rust port), left for the
runner. With them, every one of the 4,710 + 81 dynamic sites and every
static site whose entry holds the thunk can run in place.

### The boot's trips through wasmi

```sh
RUST_MIN_STACK=268435456 H2_XBE=<default.xbe> H2_WEB_STEPS=120 \
  cargo xtask test -p web-runtime --disc -E 'test(retail_boot)'
```

The harness runs with direct calls off (its context's second word is 0),
so every transfer is a trip. The boot stops at its first unanswered kernel
call after 569 handler calls, as in the
[2026-11-29 note](../../recompiler/wasmgen/notes/2026-11-29-wasm-retail-boot.md):

| Kind | Trips |
|---|---|
| start | 2 |
| after-host | 249 |
| call-gen | 160 |
| call-host | 249 |
| jump-gen | 3 |
| jump-host | 1 |
| return | 155 |
| total | 819 |

Direct calls remove the generated kinds (`call-gen`, `jump-gen`,
`return`: 318, 39%). The host kinds (`call-host`, `jump-host` and the
`after-host` trip that follows each: 499, 61%) stayed with the runner
before this change; host calls in place run them inside the caller, so
only those that block, stop or end the slice reach the runner. This is
the boot's first slices, not a game frame.

Without `RUST_MIN_STACK` the test thread overflowed its default stack in
the first step (wasmi in the debug profile); whether the base commit does
the same was not checked.

### The unit harness

`crates/recompiler/wasmgen/tests/direct.rs`, a module whose calls reach
host functions: 16 runner trips to 1 and 6 to 1
(`host_calls_run_in_place_and_end_as_the_runners`), and an overridden
callee 10 to 3
(`an_overridden_entry_runs_in_place_through_the_thunk_and_a_dead_one_goes_through_the_runner`).
