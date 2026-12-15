# Halo 1 scripts: level data and dialogue

Level data the scripts name, script-engine storage and scripted dialogue, split from [scripts.md](scripts.md).

## Level data the scripts name

Script atoms of these types index scenario blocks, so the converter writes
Halo 1's blocks into Halo 2's in Halo 1's order and each atom keeps its index.
`h1_campaign::scripts::level` reads and writes them; `scripts::seats` builds the
seat-mapping table. Offsets come from the surveys in
`crates/games/h1-campaign/tests/scripts/survey.rs` (for every script atom of a
type, the block whose element at the atom's index holds the atom's token as its name).

| Data | Halo 1 `scnr` (stride, name) | Halo 2 `scnr` (stride, name) | Atom value (Halo 2) |
|---|---|---|---|
| cutscene flags | `0x4e4` (`0x5c`, `+4`); position `+0x24`, facing `+0x30` | `0x1e0` (`0x38`, `+4`); same fields | index |
| camera points | `0x4f0` (`0x68`, `+4`); position `+0x28`, orientation `+0x34` | `0x1e8` (`0x40`, `+4`); same fields | index |
| titles | `0x4fc` (`0x60`, `+4`) | `0x1f0` (`0x24`, string ID `+0`) | index |
| device groups | `0x288` (`0x34`, `+0`); initial value `+0x20`, flags `+0x24` | `0xa0` (`0x28`, `+0`); same fields | datum `(0xe564 + i) << 16 \| i` |
| recorded animations | `0x36c` (`0x40`, `+0`); stream data reference `+0x2c` | `0x110` (`0x34`, `+0`); same | index |
| seat mappings | seat text in the script | `0x228` (8: unit `vehi` datum, seat mask) | `count << 16 \| first` |

Evidence: Halo 1 a30 (every token at its index); Halo 2 01b, 03a, 05a. Two of
03a's six camera points put the position at `+0x24`; the two its scripts use
(`e8_prediction`, `e1_prediction`) have it at `+0x28`, the layout written here.

**Titles.** Halo 1 stores the displayed-text index at title `+0x30` in its
scenario help list (`scnr +0x584`); the script token names the title record.

The Halo 2 record uses the localized string ID at that index from the `unic` at `scnr
+0x200`. Bounds, justification and both colours come from the Halo 1 title; the
three durations convert from 30 Hz ticks to seconds. The chapter font is 9 on 01b,
03a, 05a.

**Seats.** A unit's seats block is `vehi +0x1c8`, `0xb0` each, label string ID at
`+4` (V: every `vehi` on 05a). A mapping element is a unit definition and a mask
of its seats; retail matches a seat when its label starts with the script text
(05a: `pelican_p` is the pelican's bits 1 to 10, `pelican_p_l01` to
`pelican_p_r05`). Halo 1 names roles on Halo 1 vehicles (`driver`, `gunner`,
`passenger`, `p-riderlf`) and the level drives Halo 2's, so
`seats::h2_label_matches` maps roles to Halo 2's suffixes:

| Halo 1 role | Halo 2 suffix |
|---|---|
| driver | `_d` |
| gunner | `_g` |
| passenger | `_p` |
| rider/passenger with a side | `_p_l...` / `_p_r...` |
| Pelican rider text anywhere in Halo 1's label | `rider` selects all ten passengers for loading and unloading. `riderLM` selects only `pelican_p_l04` through the [marker mapping](../objects/models.md#animation-names). |
| cargo | `_lc` |
| boarding (`_b_`) | never |
| other text | retail's prefix rule |

One run of elements per text, over every `vehi` in the converted set.

**Navpoints** take Halo 2's `default` (0); Halo 1's types (`default_red`, ...)
aren't mapped. **Tags** (looping sounds, effects, damage, animation graphs)
resolve by Halo 1 tag name among the converted tags of the Halo 2 group; the
campaign installs every source `lsnd` before compilation and keeps it by name
through the final build ([sounds.md](../assets/sounds.md#campaign-loops-and-cache-slots-built)).

**AI hooks.** Most `ai` hooks left were squads the AI conversion dropped for
having no starting locations. Retail Halo 2 keeps such squads (06b: 28 of 170;
`squad_flag_bits` survey), so `h1_campaign::ai` keeps them with no locations,
actors or order, and `h1-campaign` keeps only those the scripts name.

Each referenced platoon becomes a child squad group of its encounter; a placement or
actor list receives the encoded group index. Migration into a platoon uses the
compatible destination squads chosen by `h1_campaign::ai::control`, including
empty ones. On a30 the first dropship places and loads the same landing platoon
of Grunts and Elites.

**a30 mission flow.** All 139 script definitions and 108 globals keep their
indices. 

Each scenario-global reference takes its source type from its
declaration; on disc a30 has references with opcode 0 and set targets with
opcode 0xffff. The initial placement helper runs before the startup body and
places only `mid_cliff_1`.

The converted-map disc test checks the opening
cutscene, both chapter titles, checkpoint waits, the eleven mission wakes and all
three extraction branches (each calls `game_time` three times; two participate in
waits). Clock and danger gates come from the unit/miscellaneous builtin family;
recording, vehicle and HUD operations use theirs. Mission flow adds no builtin
slots. 

In `cutscene_intro`, a30 requests convolution with operands `(1, 1, 3.0,
0.0, 7.0)`; the compiler emits the same checkpointed parameters and
simulation-clock timestamp as on other levels, and the renderer reduces the
radius from three to zero over 210 ticks. The driving hints in `objective_cave`
use `display_scenario_help` from the HUD text family.

## Script-engine storage

**Script storage.** Retail sizes the script stores once, whatever the map: at
`0x208ff0` 320 script threads (stride `0x418`) and 3,072 global cells (stride 8)
in game state, the first 1,053 cells engine globals; at `0x20a700` a syntax
header with an occupancy bitmap for `0x9000` slots in one `0x124c`-byte
system-heap block (`push 124Ch`, `push 9000h`). A converted level is past two of
them. a30's AI registries alone need 1,896 cells and its 59 conversations add
worker state. Halo 1 holds up to 19,001 nodes a scenario (a10 uses 18,735 slots,
17,516 live); Halo 2 compiles them about one to one, but generated command
scripts, AI controls and conversations roughly double a10: 36,845 nodes without
AI controls or conversations, 41,229 for the whole level (both before the shared
initializer roots below).

The VM runs it under limits the level's script data sizes at load
(`hs::vm::VmLimits::for_scenario`: node count, globals count, a thread per
scheduled script and one free), with retail's numbers for a retail map
([hs_vm.md](../../../formats/hs/hs_vm.md#limits)). Its threads, cells and nodes
are Rust. The guest's arrays stay as the view the readers outside the VM use
(guest evaluators, store hooks, this runtime's AI and conversation hooks), and
the load sizes them first:

| Store | Sized by | What a converted level gets |
|---|---|---|
| threads, global cells | `engine::hs_pool::prepare`, from `hs_runtime::initialize` before the threads are cleared | for an oversized global table the values occupy the tail of the thread allocation and their bitmap uses the original global allocation; both headers stay at their original addresses; external values, salts and occupancy survive. The remaining bytes hold the most whole thread records and their bitmap, which is the level's thread limit |
| syntax nodes | `engine::hs_syntax::prepare`, the `hs-runtime` feature's hook before `0x20a750` | above `0x9000` slots the header's bitmap pointer (`+0x48`) moves to an `0x2000`-byte bitmap in the feature arena; a retail-sized scenario gets the original back |

Nodes aren't copied: at each map load `0x20a750` passes `scnr+0x238`'s count and
address to `0x16b6b0`, which makes the count the capacity and sets or clears one
bitmap bit per slot; on retail's block alone a larger scenario would overrun it.
Retail's capacity already exceeds `0x7fff`, so the interpreter reads node indices
as unsigned 16-bit. The limit (`scripts::compile::MAX_NODES`, `hs::MAX_NODES`) is
`0xffff` slots, the datum's own width; slot `0xffff` is excluded because its salt
(`0x8000 | slot`) would make its datum `0xffffffff` (none). The syntax header and
bitmap come from the default heap (`*0x468758`), not game state, so checkpoints
neither save nor restore them; the arena is guest RAM in machine snapshots. The
thread and cell arrays are game state, and a revert rebuilds the VM from its own
`hs` record.

The converter refuses a level by the rule the load refuses it with
(`engine::hs_pool::limits`, `VmLimits::admit_need`): every scheduled script and
one free thread fit the thread records left beside its globals, and the nodes fit
`0xffff`. A level the load cannot hold is refused by name and runs with its
scripts off (`hs_runtime::guest_limits`).

Generated globals with the same literal initial value share one root node
(command-list actor banks, conversation state). A root has no sibling, and each
global keeps its own value cell.

## Scripted dialogue

`compile_with_conversations` lowers `ai_conversation`, `ai_conversation_stop`,
`ai_conversation_status`, `ai_conversation_line` and `ai_conversation_advance`
against the decoded scenario block ([ai.md](../ai/ai.md)). Generated static calls
start, stop or advance a continuous worker per scene; status and line calls read
its globals. All campaign dialogue operands are literal scenario indices, checked
against their original names. Script and global indices stay stable.

| Halo 1 evaluator | Behaviour |
|---|---|
| start (`0x000f2fb0`) | returns whether the request was accepted |
| status (`0x00142770`, `0x00142809`) | 0 idle, 1 trying, 2 assembling, 3 playing, 4 waiting for advance, 5 failed to start, 6 complete, 7 aborted. The generated script exposes the scale and reports 2 once a cast is ready and through any wait for the first speaker to assemble |
| line (`0x00142710`) | starts at -1 while pending, counts from zero, returns 999 when idle or terminal |

Pauses and advance stay asynchronous; a stop followed by a new start can't resume
the cancelled request.

| Builtin | Maps to |
|---|---|
| `ai_dialogue_triggers` | `ai_dialogue_enable`: Halo 1's evaluator (`0x000f0880`) writes the boolean to its AI globals at `+0x10`; Halo 2's named evaluator (281, `0x002a4dc0`) writes the counterpart at `+0x20` (spontaneous AI speech) |
| `unit_set_emotion` | Halo 2's unnamed `(unit, short) -> void` 218. Halo 1 writes the selector at `0x000f15a5`; Halo 2's evaluator `0x002a3b70` forwards it to `0x0010e9f0`, the setter `unit_set_emotional_state` uses. The numeric argument, including reset -1, is preserved |

Tests: synthetic tests check generated roots, speaker references and sound
datums; ignored disc tests check every campaign scene against Halo 2's catalogue
and exercise playback, hold, advance, stop/restart and simultaneous voices sharing
one tag on the Rust HS scheduler; `boot` unit tests cover the native call ABI and
cast rules. Run `cargo xtask test -p boot -p h1-campaign` (the `conversation`
filter), and with `H1_ISO=disc/halo1.iso H2_DISC=disc/halo2.iso` the ignored
`conversations_disc` test in `crates/games/h1-campaign/tests/scripts/`.

## What's left

| Item | State | Where |
|---|---|---|
| Navpoint types | all `default`; Halo 1's coloured types unmapped | `scripts::level` |
| Script dialogue playback in game | disc and scheduler tests only | `conversations_disc` |
