# The runner's trips on the main menu

Evidence for [runner-trips.md](../runner-trips.md), "Callouts in place".
The 2026-12-02 section supersedes the fast-tier one for the game's own
tier: the fast tier has no direct calls, so its counts do not carry to
the real game.

## 2026-12-01: the fast tier's main menu

Taken on the branch that adds callouts in place and `profile.trips`, on
top of commit `f67b5cbbe`, on an Apple silicon Mac, debug test profile,
the fast-tier module built from the retail image by the test.

```sh
H2_OBJ_CACHE=~/Library/Caches/h2recomp/obj H2_XBE=<default.xbe> H2_DISC=<halo2.iso> \
  cargo xtask test -p boot --disc -E 'test(menu_trips_disc)'
```

The headless run boots to the main menu and counts presents 480 to 600
(120 presents). The fast tier (Cranelift) has no direct calls, so every
transfer is the runner's and nothing runs in the thunk; the counts say
which Rust handlers the runner invokes and how they are reached, not what
the browser's direct calls leave.

| Kind | Trips | A present |
|---|---|---|
| start | 2,559 | 21 |
| after-host | 1,375,747 | 11,465 |
| call-gen | 1,275,274 | 10,627 |
| call-host | 283,465 | 2,362 |
| jump-gen | 6,663 | 56 |
| jump-host | 5,488 | 46 |
| resume | 167,004 | 1,392 |
| return | 1,483,838 | 12,365 |
| preempt (not a trip) | 449 | 4 |

The busiest `after-host` targets (the Rust handler that returned):

| Handler | after-host | call-host into it |
|---|---|---|
| `FUNCTION_EVALUATE` `0x13b390` | 126,029 | 126,008 |
| `ANIM_MANAGER_0x1dd840` | 117,480 | under 11,892 |
| `SIM_GRAPH_RESOLVE` `0x1dd9d0` | 106,560 | under 11,892 |
| `ANIM_MANAGER_0x1daea0` | 66,600 | 12,120 |
| `OBJECT_TRANSFORM_COMPOSE` `0x142a60` | 65,170 | under 11,892 |
| `ANIM_MANAGER_0x1236f0` | 62,400 | under 11,892 |
| `OBJECT_POSE_MATRIX` `0x1421f0` | 57,720 | under 11,892 |
| `ANIM_MANAGER_0x1c6470`, `0x1cb410` | 28,800 each | under 11,892 |
| `ANIM_MANAGER_0x1cb490` | 21,600 | under 11,892 |
| five more of the animation group | 17,040 each | under 11,892 |
| `ANIM_MANAGER_0x1dd560` | 15,750 | 15,450 |
| `CLUSTER_IS_VIEWERS` `0x3eb20` | 14,028 | 14,028 |

("under 11,892": not among the 60 busiest pairs, whose last is 11,892.)

A handler whose `after-host` count equals the calls into it from
generated code (`FUNCTION_EVALUATE`, `CLUSTER_IS_VIEWERS`) is a leaf: a
host call in place takes it. Of the 1,375,747 `after-host` trips,
call-host and jump-host (288,953) account for the leaves at most; the
other 1,086,794 (79%) follow Rust handlers the runner entered some other
way: the animation group's managers, the graph resolve, the transform and
pose ports, each calling the next through a continuation
(`sim_bridge::port_callout::finish`, `ExecCtx::call_guest_named`), and
the continuations themselves. Those are the trips a host call in place
still left to the runner, since the port handed its callout up; with
callouts in place the thunk routes them when the chain's first port was
entered in place.

### What the browser should show

Not measured here: the browser's counts come from the page's `pace:`
line. By the shares above, the browser title screen's 200,000
`after-host` trips a second are mostly callout chains, and each callout
the thunk routes takes with it the `call-*` or `return` trip before its
`after-host`. What stays with the runner: chains whose first port the
runner itself entered (a run's start, a transfer handed up for another
reason), callouts made with the word set or no budget left, and callees
that block.

## 2026-12-02: the clang tier, before and after the hold and routing

Taken on the branch that holds a slice's end with the word clear, adds
`H2_HCALL` and routes callouts and tail jumps in place in the runner and
the thunk, on top of commit `555c96181`, on an Apple silicon Mac, debug
test profile, clang's module (`H2_TIER=clang`, which `menu_trips_disc`
builds under `$TMPDIR/h2boot` when it is not current). "Before" is
`555c96181`'s runtime and generator; "after" is the branch's (its module
rebuilt for `H2_HCALL`). Presents 480 to 600 (120).

```sh
H2_TIER=clang H2_OBJ_CACHE=~/Library/Caches/h2recomp/obj H2_XBE=<default.xbe> H2_DISC=<halo2.iso> \
  cargo xtask test -p boot --disc -E 'test(menu_trips_disc)'
```

| Count | Before | A present | After | A present |
|---|---|---|---|---|
| start | 2,776 | 23 | 2,785 | 23 |
| after-host | 1,320,551 | 11,005 | 26,002 | 217 |
| call-gen | 198,701 | 1,656 | 787 | 7 |
| call-host | 266,298 | 2,219 | 3,858 | 32 |
| jump-gen | 264 | 2 | 3 | 0 |
| jump-host | 1,680 | 14 | 151 | 1 |
| resume | 226,209 | 1,885 | 3,205 | 27 |
| return | 555,241 | 4,627 | 11,831 | 99 |
| all trips | 2,571,719 | 21,431 | 48,622 | 405 |
| direct (not a trip) | 2,102,608 | 17,522 | 3,573,715 | 29,781 |
| thunk (not a trip) | 53,463 | 446 | 721,187 | 6,010 |
| callout (not a trip) | | | 767,546 | 6,396 |
| preempt | 756 | 6 | 756 | 6 |

Where the trips came from, read with a temporary census on the same
runs (each runner safe point: was the word set, had the slice expired
with an atomic continuation live; each chain into Rust handlers: the trip
that started it and the `after-host` trips after it):

- **The hold.** 1,523,657 of the 2,572,476 safe points (59%) came while a
  slice that had expired was held for an atomic continuation (an async
  hook body's guest call: the tick's walks), and the word was set at
  1,524,413 of them: `preempt_decide` set it again at every safe point.
  With the word set every direct call, host call in place and callout in
  place refused and every loop header left: 227,515 of the 228,002
  `resume` trips (`0x16d962` among them) came then, and the
  `0x248df0`/`0x173bf1` `call-gen`/`return` pair is a direct call and its
  return refused for the word. Holding with the word clear took the
  safe points with the word set to 1,023, `resume` to 3,205 and
  `call-gen` to 1,984. The hold lasted under 2^17 accesses every time
  (120 of the holds between 2^16 and 2^17), so `HOLD_GRACE` was never
  used up.
- **Static calls to ports.** On the C tier a static call to a port whose
  guest code the lift leaves out (no function entry: `FUNCTION_EVALUATE`
  `0x13b390` from `0x246cf9`, 118,970 calls; `ANIM_MANAGER_0x1cd590` from
  `0xbdbd5`; `PARTICLE_SYSTEM_UPDATE`; `CLUSTER_IS_VIEWERS`) went to the
  runner as `call-host`. `H2_HCALL` takes the thunk there, as the wasm
  tier's `direct_enter_host` already did: `call-host` 253,794 to 3,855.
- **Chains the runner entered.** The animation chains (`0x1dd840`,
  `SIM_GRAPH_RESOLVE`, `0x1daea0`, `0x1236f0`, `OBJECT_TRANSFORM_COMPOSE`,
  `OBJECT_POSE_MATRIX`, ...) started from a generated callee's return
  into a body's continuation (`0xbdb60`, `0x1d9370`, `0x1c62f0`,
  `0x16d940`, `0x1d9240`: 183,840, 143,520, 43,680, 35,734 and 24,960
  `after-host` trips after them) and, once the thunk took `0x1dd840`,
  from its tail jump to `0x1236f0` handed up as `jump-host` (26,747
  chains, 82,288 `after-host`). With the hold and `H2_HCALL` alone
  `after-host` was 693,762; the runner's callout routing took it to
  84,867, and the tail jumps in the thunk and the runner to 26,002.

What stays: `SIM_UNIT_POSE` from `0x1090a7` (3,600 `call-host`, a call
the C tier makes through the runner), `OBJECT_TYPE_AFTER_ROOT` and other
ports whose next transfer is a plain return to generated code, and the
runner's own starts.

The browser's counts come from the page's `pace:` line; not measured
here.
