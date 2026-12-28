# What a running game says is wrong, in plain words

Status: Built.
Code: `crates/tools/game-errors/src/lib.rs` (`Said`, `Report`), `crates/tools/game-errors/src/log.rs` (`heard`, `tag_ids`), `crates/tools/game-errors/src/script.rs` (`stopped`), `crates/tools/game-errors/src/reports.rs` (`Reports`).
Tests: in each of those modules.
Switch: none.

The crate turns a line of the game's log or a script the game stopped into a
sentence for whoever makes the level, and keeps the same complaint as one line
with a count. It reads words only and knows no level: a tag is the id the game
gave, and a position is what the caller found. Studio's side is
[game-text.md](../../apps/studio/game-text.md).

## A line of the log

`heard(target, level, message)` answers nothing below a warning. Each line a
level can cause has words of its own, by the part of the game it came from:

| Kind | Said by | Example |
|---|---|---|
| Script | `hs builtin gap` lines | `is a function this game cannot run yet` |
| People | `sim-ai:` lines | `is not a character this level loads` |
| Model | `native_objects`, `native_first_person`, `object new` lines | what the model lacks |
| Picture | `decal setup`, `decal emit` lines | `names a picture that is not in the level` |
| Effect | `native_particles`, `native_lights`, `native_decorators`, damage lines | what the effect lacks |
| Structure | `native_world` lines | what the structure lacks |
| Room | `pools`, `anim_cache`, a full aim list | `ran out of room for effects: 256 is the most` |
| Program | every other line | the game's own words, up to the first `; ` |

`Kind::of_level` is false for Program alone: nothing in the level puts that
right.

## A script the game stopped

`stopped(Stop)` takes one row of
[`hs.faults`](../../extensions/agent/agent-api-input.md#hsfaults): the script,
the function it was in, its atom and line, and the words of `hs::vm::VmError`.
An error with no words of ours keeps the game's.

## The list

`Reports` joins what has the same kind, subject, words and place, keeps the
order things were first said in, and drops the oldest past 512. `lines` gives
the newest for a picture: whole for 12 seconds after a complaint was last
heard, then faint, then gone at 20. The one under the pointer stays.

The game logs most complaints once, however often they happen (`log_once` in
`logging`), so a count is how often a line was read.
