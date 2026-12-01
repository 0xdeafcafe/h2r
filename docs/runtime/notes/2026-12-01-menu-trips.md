# The runner's trips on the main menu

Evidence for [runner-trips.md](../runner-trips.md), "Callouts in place".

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
