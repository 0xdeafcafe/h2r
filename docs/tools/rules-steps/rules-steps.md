# Reading a game type's handler as steps

Status: Built.
Code: `crates/tools/rules-steps/src/lib.rs`, `crates/tools/rules-steps/src/steps.rs` (`heads`, `read`, `put`, `gaps`), `crates/tools/rules-steps/src/says.rs` (the sentences), `crates/tools/rules-steps/src/tokens.rs`.
Tests: `crates/tools/rules-steps/src/steps_tests.rs` and the modules above.
Switch: none.

The crate reads one handler or function of a `.rules` script for Studio's
**Events** view ([game-types.md](../../apps/studio/design/game-types.md#events)).
It holds no state and knows nothing of the level. An edit is a range of the
text and what goes there.

## How it works

`read(text, byte)` finds the `on` or the `fn` that `byte` is in and turns each
statement of it into a `Step`. A step is a sentence of words and places, and a
place (`Slot`) is the range of one value in the text, so `put` leaves the rest
as it was written. It reads tokens, not a parsed script, so a handler has steps
while another part of the script does not build.

| Step | From |
|---|---|
| When | the handler's event and its parameters |
| If, Else | `if`, `else`, with the question in words where it has them |
| For each | `for each` |
| Set | `name = value` and its kin |
| Do | a call, by its sentence in `says.rs` or by its name |

A place that holds `<name>` is a gap to fill. `gaps` lists them, and a script
with one does not compile.

## Interfaces

| Function | Answers |
|---|---|
| `heads` | Every handler and function that has steps, with its range |
| `read` | The steps at a byte, or why there are none |
| `Block::at` | The step a byte is in |
| `Block::add`, `Block::remove`, `put` | The edit that adds, takes out or fills one |

## Rules and limits

- A function that is one expression has no steps, and `read` says so.
- A handler whose bracket is not closed has none until it is.
- A value with no simple form is one place of kind `Code`, changed in the text.
