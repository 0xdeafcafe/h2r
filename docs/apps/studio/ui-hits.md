# The hand on every control

Status: Built.
Code: `crates/apps/studio/src/headless/hits/mod.rs` (`Hand`, `every_control_of`), `crates/tools/heard/src/lib.rs`, `crates/tools/heard-macro/src/lib.rs`. Tests: `headless/hits/pages.rs`, one a page or a few for a long one, and `headless/hits/keys.rs`, the menus and their keys.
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
| Act | Each part is pressed, typed in if it takes the keyboard, dragged, picked from if it opens a list, and pressed with the right button. A drag is tried right, left, down and up until something comes of it, since a splitter at the end of its way moves only back. The page is built again whenever something came of the last one, a dialog that was opened is put away, and every section is folded or open as a new window has it. A part that is half hidden is brought into sight first. After its list has scrolled it is known by its ImGui id: the number in `back-2` counts the rows that are drawn |
| Wait | Before the look and after the press, frames are drawn until nothing is read or written on a thread (`read_out`): a read that `app/being_read.rs` counts, and the bookmarks' file. A field waits before its Enter too |
| Hear | `heard` writes down what was asked for, less what the page asks for by itself: the methods called in every frame with no hand on it, and those a block names in `heard(looks(...))` because they only read |
| Keep | The page's table is `headless/hits/tables/<page>.txt`, in words. A page in parts keeps one for each: `strings-1.txt`, `strings-2.txt` |

What is heard, in one line each:

| In the table | From |
| --- | --- |
| `action Save` | `App::dispatch`. Not carried out |
| `api game.preview {...}` | `Api::call`. Not carried out |
| `game PlayHere` | `Play::request` and `App::pairing`'s list. Not carried out |
| `pools_do: ops=[...]` | A method of `App` or `DeskMut`, the outermost only, in the forty `impl` blocks that have `heard_macro::heard`. Carried out, since the page needs its answer |
| `outside: open https://...`, `outside: copy "..."` | A link, a file picker, the file manager or the clipboard was asked for. Turned away |
| `fit` | `kit::touch::acted`: the press was acted on, and may leave the page as it was (Fit on a picture that fits). Called where the press is acted on, never where the part is drawn |
| `show_pane sculpt` | `kit::touch::acted_on`: the same, and what it was done to. One press may bring two panes, and only the name tells them from one brought twice |
| `says "..."`, `writes FILE: ...` | The log and the page's own folder, read by the test before and after. Only where nothing above was heard |
| `shows in PANE` | The picture of that pane is another, or its parts moved where its picture never rests (a sky that drifts). Only where nothing else came of it |

The attribute is there in the test build alone (`#[cfg_attr(test, ...)]`), on the
blocks whose edits the interface asks for most. Put it on one more block when a
table says `writes` or `shows` where a value should be read, not on every block.

## The same table every time

What the clock, the machine or the process says is not in a table.

| What | What is written |
| --- | --- |
| The folder of the page | `<room>` |
| A time of the last hour, in seconds or thousandths since 1970 | `<now>` |
| A long line of a file | Its first 160 letters, cut after the two above |
| A file while it is written (`.name.PID.N.tmp`) | Nothing |
| What ick itself takes, in the Profiler | The same reading each time (`Play::profiler_beside`) |

## Nothing leaves the test

Every control is pressed, so `alone` in `hits/mod.rs` shuts the machine out
first. Home and cache folders are the page's own. `host_shell::keep_apart` leaves
files, links, notices, the vault and the clipboard alone. On a Mac the process
may start no program, and the test stops if it still can.

## The rule for every part

- One that is on sends something or changes what is shown, unless its tip says
  it is not there to be pressed ([below](#parts-that-may-rest)).
- One that is off does neither, and says why. The fault says what was sent, or which pane changed.
- Nothing is sent twice by one press, and nothing panics.
- A command's key sends what its menu item sends.

`EXCEPT` in `hits/mod.rs` and `APART` in `hits/keys.rs` list what may break it,
each with its reason. An entry of `EXCEPT` that is no longer needed fails.

## Parts that may rest

What a part is for is told by the kit part that draws it (`tips::Part`), so a
page needs no list of names.

| Part | What it is | Marked by |
| --- | --- | --- |
| `Acts` | Everything else: a press that does nothing is a fault | |
| `Names` | The name beside a field or a switch. The field answers | `Tip::names` |
| `Says` | A value, a state, a mark, a row that is read, or a key of the Keys page with no command | `Tip::only_says`, `Row::says`, `Row::holds_nothing`, a tip on plain words |
| `Taken` | The choice, tab or tool that is already taken | `Tip::taken`, `Tool::one_of`, `Button::one_of` |

A part that rests may still act, and what it does is in the table.
`Row::says` drops the row's answer, so a row marked with it cannot hide a press
the page meant to hear.

## A new page, or a changed one

Add a line to `pages!` in `hits/pages.rs`: its name, its title, what is open in
it, how to come to it, and the page beside it whose parts it shares. A dialog and
a tag's own page are lines there too. Run it with
`H2_UI_HITS=write` and read the table before committing it: the right call, the
right thing, the right unit. A field is given 30, so degrees sent as radians
read 0.5235988.

A page that takes more than about two minutes goes in `split_pages!`, with a
name for each of its parts. Which part a control is in follows from its id
alone, so a new control moves no other.

## Keeping the tables

| Where it ran | How |
| --- | --- |
| Here | `H2_UI_HITS=write` writes them beside the tests |
| On GitHub | A table that is not the one kept is written whole into `ui-hits` in the run's pictures (`H2_STUDIO_SHOT_DIR`). One run of the `branch` suite hands them all back in its `shots-*` files |

```sh
gh run download RUN -p 'shots-*' -D DIR
mkdir -p crates/apps/studio/src/headless/hits/tables
find DIR -path '*/ui-hits/*.txt' -exec cp {} crates/apps/studio/src/headless/hits/tables/ \;
```

With no `H2_STUDIO_SHOT_DIR` the test prints the whole of the new table.

## Limits

- A method outside the forty blocks has no name and no values in the table: its
  words in the log, the lines it wrote or the pane it changed stand for it. If
  it sends twice, that is not seen.
- Of parts that say the same in the same pane, three are pressed, and eight of
  one list are picked. The table says how many more there are.
- A part marked as one that rests, or a press told by `acted`, is not found dead:
  read the table for it.
- A part with no tip is not found. The kit's own audit asks for the tips.
- A change made straight to a field of the state, by no method, reads
  `shows in <pane>`.
