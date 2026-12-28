# The hand on every control

Status: Built, waiting for its first run: no table is kept yet.
Code: `crates/apps/studio/src/headless/hits/mod.rs` (`Hand`, `every_control_of`), `crates/tools/heard/src/lib.rs`, `crates/tools/heard-macro/src/lib.rs`. Tests: `headless/hits/pages.rs`, one a page, and `headless/hits/keys.rs`, the menus and their keys.
Switch: `H2_UI_HITS=write` keeps the tables a run makes, listed in [switches.md](../../runtime/switches.md).

A feature of ick is proved in two halves that name the same call. The edit
crates prove what the call does. These tests prove that a press, a word typed,
a drag, a pick, a menu item or a key makes that very call, with the right
values, once.

## How it works

| Step | What happens |
| --- | --- |
| Build | `Headless::blind` builds real frames for a wgpu device that draws nothing, so no graphics card is needed. A page opens on an invented level, tag or package |
| List | Guilty Spark's list of the screen (`App::spark`, what `spark.look` answers) is every part that has a tip, with its reason where it is off |
| Act | Each part is pressed, typed in if it takes the keyboard, dragged, picked from if it opens a list, and pressed with the right button. The page is built again whenever something came of the last one |
| Hear | `heard` writes down what was asked for, less what the page asks for every frame by itself |
| Keep | The page's table is `headless/hits/tables/<page>.txt`, in words |

What is heard, in one line each:

| In the table | From |
| --- | --- |
| `action Save` | `App::dispatch`. Not carried out |
| `api game.preview {...}` | `Api::call`. Not carried out |
| `game PlayHere` | `Play::request` and `App::pairing`'s list. Not carried out |
| `pools_do: ops=[...]` | A method of `App` or `DeskMut`, the outermost only, in the forty `impl` blocks that have `heard_macro::heard`. Carried out, since the page needs its answer |
| `says "..."`, `writes FILE: ...` | The log and the page's own folder, read by the test before and after. Only where nothing above was heard |
| `shows in PANE` | The picture of that pane is another. Only where nothing else came of it |

The attribute is there in the test build alone (`#[cfg_attr(test, ...)]`), on the
blocks whose edits the interface asks for most. Put it on one more block when a
table says `writes` or `shows` where a value should be read, not on every block.

## Nothing leaves the test

Every control is pressed, so `alone` in `hits/mod.rs` shuts the machine out
first. Home and cache folders are the page's own. `host_shell::keep_apart` leaves
files, links, notices, the vault and the clipboard alone. On a Mac the process
may start no program, and the test stops if it still can.

## The rule for every part

- One that is on sends something or changes what is shown.
- One that is off does neither, and says why.
- Nothing is sent twice by one press, and nothing panics.
- A command's key sends what its menu item sends.

`EXCEPT` in `hits/mod.rs` and `APART` in `hits/keys.rs` list what may break it,
each with its reason. An entry of `EXCEPT` that is no longer needed fails.

## A new page, or a changed one

Add a line to `pages!` in `hits/pages.rs`: its name, its title, what is open in
it, how to come to it, and the page beside it whose parts it shares. A dialog and
a tag's own page are lines there too. Run it with
`H2_UI_HITS=write` and read the table before committing it: the right call, the
right thing, the right unit. A field is given 30, so degrees sent as radians
read 0.5235988.

A test that finds another table prints the whole of the new one.

## Limits

- A method outside the forty blocks has no name and no values in the table: its
  words in the log, the lines it wrote or the pane it changed stand for it. If
  it sends twice, that is not seen.
- Of parts that say the same in the same pane, three are pressed, and eight of
  one list are picked. The table says how many more there are.
- A part with no tip is not found. The kit's own audit asks for the tips.
- A change made straight to a field of the state, by no method, reads
  `shows in <pane>`.
