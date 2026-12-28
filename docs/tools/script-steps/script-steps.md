# Reading a level script as steps

Status: Built.
Code: `crates/tools/script-steps/src/lib.rs`, `crates/tools/script-steps/src/steps.rs` (`read`, `put`, `gaps`), `crates/tools/script-steps/src/phrase.rs`, `crates/tools/script-steps/src/wait.rs`, `crates/tools/script-steps/src/place.rs`, `crates/tools/script-steps/src/uses.rs`, `crates/tools/script-steps/src/says.rs`.
Tests: `crates/tools/script-steps/src/steps_tests.rs` and the modules above.
Switch: none.

The crate reads the text of one HaloScript definition for Studio's Scripts page
([scripts.md](../../apps/studio/design/scripts.md)). It holds no state and knows
nothing of the level: names stay words, and an edit is a range of the text and
what goes there.

## How it works

`read` parses the text with `hs::ide::syntax` and turns each statement of the
script's body into a `Step`. A step is a sentence of words and slots, and a slot
is the range of one value in the text, so changing it with `put` leaves the rest
of the text as it was written. A statement with no sentence of its own is a step
whose slot is its code.

Consecutive calls that only load models early are one `Row::Early`. A slot that
holds `<name>` is a gap to fill, which `gaps` lists.

## Interfaces

| Function | Answers |
|---|---|
| `read`, `Script::add`, `Script::remove`, `put` | The steps, and the edits that change them |
| `waits_for` | What the wait at a byte is for: `3 or fewer of e1_red` |
| `token_at`, `token_place`, `moved`, `passed` | The place the game gives as an atom of a script, in a text and in a later text, and the lines before it |
| `calls`, `answer_words` | The calls whose answers a line can show, and an answer in words |
| `find`, `places`, `example`, `call_at` | Uses of a name across texts, and the call at a byte |
| `does` | What a usual call does, in a few words. None for the rest |

## Rules and limits

- `moved` gives nothing when the call was typed over, so a line is never marked
  from a text the game does not run.
- An argument that is itself a call matches any value in `calls`: the game's
  answer names the value, not the call.
