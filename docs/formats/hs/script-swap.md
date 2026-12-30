# Swapping a script in a running level

Status: Built. Tested on made levels, not in a running game.
Code: `crates/formats/hs/src/swap.rs` (`plan`), `crates/formats/hs/src/vm/swap.rs` (the threads), `crates/extensions/agent/src/hot/script_swap.rs` (`hs.swap`).
Switch: none.

A changed level script goes into the running level at a tick boundary, without
loading the level. `hs.swap`
([agent-api-input.md](../../extensions/agent/agent-api-input.md#hsswap)) is the
one way in, and Studio's
[Scripts page](../../apps/studio/design/scripts.md#while-the-level-runs) sends it.

```text
 source --plan--> new tables + what changed
                    |
 VmState (saved) --settle the threads--> VmState
                    |
 write the tables in guest memory, attach the syntax array, restore the VM
                    |
 any step fails: the tables, the array and the VM as they were
```

`hs_runtime::restore` builds the VM from the tables in guest memory and reads
its state from the bytes, so the engine has no part of its own in a swap.

## The tables

The scenario tag's header names each table by `(count, address)`.

| Header | Table | A swap |
|---|---|---|
| `+0x238` | syntax nodes, 20 bytes | adds the new text's nodes in free slots, or grows the table |
| `+0x1b0` | string data | adds the new text's strings at the end |
| `+0x1b8` | scripts, 40 bytes | points the script's root at its new nodes, or adds a script |
| `+0x1c0` | globals, 40 bytes | changes a first value; the running value stays |

The old text's nodes stay where they are, since a thread, a call or a
checkpoint may be inside them. The nodes of earlier swaps are not used again:
a level that is loaded again has them all free.

A table that outgrows its place moves to the edit arena
(`hot_tags::arena`), with room for more, and the header names the new place. A
level load writes each string node's data word as an address (`0x2a0a28`), so
moved strings have every string node's word written again. While the arena
holds a table, the machine snapshot is refused until the level changes.

## The threads

| The changed script | `start_again` (the default) | `finish` |
|---|---|---|
| Is running, or sleeps in a `sleep` | Starts at the top of the new text | Ends its old text; the new one runs the next time |
| Is dormant and has not been woken | Runs the new text when it is woken | the same |
| Has run to its end | Stays ended, unless `run_finished` | the same |
| Has no thread (a static one) | The next call runs the new text | the same |
| Is as the level has it | Goes on, unless `run_finished`: then it starts at its top | Goes on, unless `run_finished` and it has ended |
| Is new | Starts, or waits to be woken if it is dormant | the same |

Every other thread goes on. One that is inside a call of a changed static
script finishes that call in the old text, and the answer names it (`inside`).

## What is refused

Nothing changes when a swap is refused, and the answer says why. The level can
be loaded again with the script instead.

| Refused | Because |
|---|---|
| A new global, or one whose type changed | The running values are laid out by the level's list |
| A script whose kind or return type changed | Its threads and callers read it as it was |
| More nodes or string bytes than the format holds | The level's limit |
| No room in the edit arena, or no thread left for a new script | |
| A script in the middle of a call to the game | Only for that tick: ask again |

Tests: `crates/formats/hs/src/swap_tests.rs` runs a made level of two scripts,
one of which waits, before and after a swap;
`crates/extensions/agent/src/hot/script_swap_tests.rs` does it through the
method, with the refusals and the way back.
