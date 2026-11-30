# AI boundary: the measurements

Supports [ai-boundary.md](../ai-boundary.md).

## 2026-11-30: every AI piece by side, the ports that exist, and the seam of each boundary

Commit `04a35de12`. Graph database `~/Library/Caches/h2recomp/graph/h2.db`
(schema 3, built 2026-11-30 from the retail image by `h2 graph build`), and
the Rust source of `crates/rewrites/sim-ai/src`. Static only: no build and no
run. No game data: addresses only.

How to reproduce:

| Number | Method |
|---|---|
| Functions, KB, side | `functions` rows whose `addr` is inside a window of [the census](2026-11-29-ai-census.md), "The windows"; `bytes` summed by `side` |
| Written | every address in a module's `PORTS` in `sim-ai/src`, plus the 17 functions the table in `sim-ai/src/path/search.rs` maps to typed code (they have no `PORTS` row) |
| Hooked | written and `side = 'rust'` in the graph |
| Live from row 3 | written, not hooked, and reached from `update::ai_update` or an `Entry` thunk through calls between Rust functions of `sim-ai` (a name match over each function's body, so a few rows can sit on the wrong side) |
| Not reached | written and neither of the two above |
| Calls | `calls` rows of kind `call`, `tail` or `branch` between two rows of `functions`; a seam counts distinct callees, then sites (`n` summed) |
| Table roots | AI functions with no caller of those three kinds |
| Shared written globals | `accesses.base` values a subsystem touches that some function writes and a function outside the subsystem also touches; counted once against other AI code and once against code outside the AI |
| Islands | `h2 graph islands --json`: islands of more than one function whose entry is inside the subsystem |

The graph has 1,460 functions and 461.5 KB in the windows; the census has
1,485 and 470.9 KB because it counts the lifter's split tails.

### Pieces

| Subsystem | Piece | Fn | KB | Lifted KB | Rust KB | Dropped KB | Written fn | Written KB |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| actor update | top | 54 | 13.5 | 11.2 | 1.8 | 0.4 | 22 | 6.1 |
| actor update | actors | 97 | 23.3 | 20.7 | 1.8 | 0.7 | 28 | 9.9 |
| swarms, flocks | swarms | 54 | 16.0 | 15.7 | 0.2 | 0.0 | 15 | 5.4 |
| swarms, flocks | flock refs | 8 | 3.2 | 3.2 | 0.0 | 0.0 | 0 | 0.0 |
| swarms, flocks | flocks | 32 | 16.3 | 16.2 | 0.0 | 0.1 | 8 | 2.8 |
| perception | perception | 56 | 16.3 | 14.6 | 1.5 | 0.1 | 55 | 14.6 |
| knowledge | targeting | 84 | 39.2 | 37.7 | 1.4 | 0.0 | 16 | 6.4 |
| knowledge | clumps | 63 | 14.7 | 14.6 | 0.1 | 0.0 | 3 | 0.8 |
| firing positions | firing positions | 28 | 8.4 | 8.4 | 0.0 | 0.0 | 3 | 0.3 |
| behaviours | behaviours | 415 | 106.8 | 106.8 | 0.0 | 0.0 | 0 | 0.0 |
| behaviours | action behaviours | 46 | 10.5 | 10.5 | 0.0 | 0.0 | 0 | 0.0 |
| behaviours | joint behaviours | 22 | 3.2 | 3.2 | 0.0 | 0.0 | 0 | 0.0 |
| aim, fire | look and aim | 55 | 29.4 | 29.4 | 0.0 | 0.0 | 0 | 0.0 |
| aim, fire | fire | 29 | 15.6 | 14.9 | 0.8 | 0.0 | 0 | 0.0 |
| dialogue | dialogue | 47 | 19.7 | 19.0 | 0.7 | 0.0 | 0 | 0.0 |
| movement | movement | 55 | 34.5 | 34.2 | 0.3 | 0.1 | 0 | 0.0 |
| path | path refs | 22 | 3.2 | 3.2 | 0.0 | 0.0 | 0 | 0.0 |
| path | path build | 33 | 12.0 | 12.0 | 0.0 | 0.0 | 0 | 0.0 |
| path | path search | 27 | 16.4 | 16.4 | 0.0 | 0.0 | 17 | 11.6 |
| command scripts | command scripts | 24 | 8.5 | 8.5 | 0.0 | 0.0 | 0 | 0.0 |
| command scripts | script commands | 52 | 7.8 | 7.4 | 0.0 | 0.4 | 0 | 0.0 |
| command scripts | recorded animation | 27 | 7.3 | 6.7 | 0.5 | 0.1 | 2 | 0.0 |
| squads, orders | squads | 72 | 20.4 | 20.4 | 0.0 | 0.0 | 0 | 0.0 |
| squads, orders | orders | 58 | 15.4 | 12.4 | 0.0 | 3.0 | 1 | 0.2 |

Three more ports (`0x249c20`, `0x249d60`, `0x249ed0`, 0.35 KB) sit outside
the windows. Five functions in the windows are Rust through other crates'
hooks and have no `sim-ai` port: `0x1c7450`, `0x1fb510`, `0x1fddd0`,
`0x20b660`, `0x2963f0`.

### Which stores each subsystem's functions touch

Functions with an access whose base is the store's global.

| Store | Actor update | Swarms, flocks | Perception | Knowledge | Firing positions | Behaviours | Aim, fire | Dialogue | Movement | Path | Command scripts | Squads, orders | Outside the AI |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `AiGlobals` | 35 | 9 | 2 | 10 | 0 | 14 | 0 | 4 | 0 | 0 | 1 | 37 | 9 |
| `Actor` | 85 | 15 | 35 | 63 | 8 | 380 | 70 | 12 | 26 | 8 | 28 | 42 | 11 |
| `Prop` | 10 | 1 | 15 | 37 | 0 | 9 | 2 | 0 | 1 | 0 | 3 | 3 | 0 |
| `PropRef` | 11 | 4 | 32 | 40 | 1 | 128 | 11 | 2 | 2 | 1 | 4 | 5 | 0 |
| `Track` | 10 | 0 | 16 | 16 | 0 | 38 | 1 | 0 | 1 | 0 | 0 | 0 | 0 |
| `Clump` | 10 | 0 | 1 | 33 | 0 | 22 | 0 | 3 | 0 | 0 | 2 | 4 | 0 |
| `Joint` | 4 | 0 | 0 | 0 | 0 | 47 | 0 | 1 | 0 | 0 | 1 | 0 | 0 |
| `FiringSet` | 3 | 0 | 0 | 2 | 11 | 1 | 1 | 0 | 0 | 0 | 0 | 0 | 0 |
| `Squad` | 6 | 1 | 3 | 5 | 0 | 5 | 1 | 1 | 0 | 0 | 2 | 55 | 0 |
| `SquadGroup` | 1 | 1 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 19 | 0 |
| `Swarm` | 4 | 23 | 0 | 4 | 0 | 5 | 1 | 0 | 0 | 0 | 1 | 4 | 0 |
| `Flock` | 2 | 17 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 2 |
| `CommandScript` | 2 | 0 | 3 | 1 | 0 | 1 | 1 | 1 | 0 | 0 | 44 | 1 | 44 |

### The seam of each candidate boundary

"In" is owned functions that code left retail calls; "out" is retail
functions the owned code calls.

| Owned set | Fn | KB | To write KB (fn) | In: from retail AI | In: from outside | In sites | Table roots owned | Out: retail AI | Out: outside (lifted) | Out sites |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| actor update | 151 | 36.7 | 19.6 (101) | 81 | 35 | 495 | 13 | 106 | 82 (63) | 329 |
| + perception, knowledge, firing positions, path | 464 | 146.9 | 95.9 (320) | 183 | 37 | 979 | 47 | 105 | 130 (107) | 615 |
| + swarms, flocks | 558 | 182.4 | 123.0 (391) | 190 | 48 | 992 | 56 | 88 | 154 (125) | 731 |
| + movement, aim, fire (no swarms) | 603 | 226.4 | 175.3 (458) | 181 | 50 | 903 | 54 | 89 | 166 (138) | 849 |
| all but command scripts, dialogue, squads | 1,180 | 382.4 | 322.9 (1,012) | 89 | 69 | 263 | 421 | 63 | 204 (167) | 1,275 |
| all | 1,460 | 461.5 | 398.4 (1,273) | 0 | 180 | 263 | 441 | 0 | 268 (220) | 1,306 |

For the second row: 542 of the 979 inbound sites are in the behaviours, 173
in aim and fire, 65 in movement, 60 in squads and orders. Of its 214 inbound
functions (53.0 KB) 94 are 128 bytes or shorter and 60 are written.

### Written ports nothing reaches

58 functions in the windows (21.1 KB) and the 3 outside them. Their retail
callers:

| Port | Retail callers |
|---|---|
| `1c8d20` `1c9290` | fire |
| `1c9500` `1c95d0` `1c9c80` | outside the AI |
| `1c9a00` | orders |
| `1df5d0` | squads, actors, outside |
| `25a130` | command scripts |
| `25aa10` | actors |
| `25aba0` `25d420` `25d670` `25da00` | behaviours |
| `25ac00` `25c440` `25c9d0` `25cb60` `25cca0` `25d610` | targeting |
| `25bba0` `25bf10` `25d970` | fire |
| `25bc20` `25bcb0` `25bcf0` `263ed0` `249c20` `249d60` | recorded animation (and outside for `249d60`) |
| `25c3e0` | clumps |
| `26dbd0` `26def0` | behaviours, actors, squads, firing positions |
| `25dd20` `25dd30` `1c7790` | no direct caller |
| the 17 of `path/` | `2c41b0` and `2c2060` are called by `270930`, which is not written |

The rest (`1c7fa0`, `1c8940`, `1c89b0`, `1dfae0`, `25ace0`, `264260`,
`28d930`, `28fb50`, `292130`, `249ed0`) have only written callers; the name
match missed the call or the caller is itself unreached.

`x::ai` binds four written functions to the lifted callee: `25c050`,
`25c170`, `25d770`, `26b230`.
