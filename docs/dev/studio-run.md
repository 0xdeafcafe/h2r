# One long run of ick and the game

Status: Built. The game side (`g` lines) has not been run yet.
Code: `scripts/studio-run/main.go` (`main`). Tests: `scripts/studio-run/steps_test.go`, `scripts/studio-run/copies_test.go`.
Switch: none.

`scripts/studio-run` starts one isolated ick and at most one game, does every
step of a folder of steps files over one kept connection each, and leaves one
page that shows what held. Nobody waits on a step. The person's own ick and
data folder are never touched: the runner makes its own folder and stops only
the processes it started.

```sh
go -C scripts/studio-run run . --studio H2STUDIO --disc ISO --steps DIR --out DIR \
  --book ROWS.jsonl --design DRAWINGS [--game H2 --image IMAGE]
go -C scripts/studio-run run . --dry --steps DIR    # check the files, start nothing
```

## How it works

```mermaid
flowchart TD
  F[steps files, by name] --> P[parse and check]
  P --> I[start ick with a new data folder]
  I --> S[next step]
  S -->|c| C[call ick]
  S -->|g| G[start the game once, call it]
  C --> W[set, want, pic, see]
  G --> W
  W -->|held| S
  W -->|a want failed, refused, too slow| R[write it down, reset, next feature]
  W -->|the program ended| A[write the log's end, start it again, next feature]
  R --> S
  A --> S
  W --> J[result.jsonl, result.html]
```

| Part | File | What it does |
|---|---|---|
| Steps | `steps.go`, `want.go` | reads the files, finds values in answers, judges a `want` |
| Connection | `conn.go` | one socket, JSON-RPC lines, a limit for each call |
| Programs | `program.go` | starts and stops ick and the game, each in a process group of its own |
| Tags | `copies.go` | takes, mends and keeps the copies of the `--tags` folder |
| Run | `run.go` | the order, resets, what a feature needs, crashes, pictures |
| Page | `page.go`, `page.html`, `pictures.go` | totals, failures first, each picture beside its drawing, marks |
| Made-up files | `madeup.go`, `made-up/` | what a step opens that only a game would leave |
| Check | `catalogue.go`, `book.go` | the methods and params read from the source, the features from the book |

A call refused because a level is still being read is asked again inside its own
limit. After a level is opened one small frame is drawn, since the level comes
to the front with it. A picture waits up to 6 seconds until ick says all of it
is drawn. What was not ready, and what ick itself finds cut off or overlapping,
stands under the picture.

## The steps file

One thing a line, `#` starts a remark. Files run in the order of their names.

| Line | Meaning |
|---|---|
| `area NAME` | the book's area, once at the top |
| `feature N WORDS` | what the next steps prove |
| `also N M` | the same steps prove these too |
| `needs N` | stands on feature N: not run if that failed, its calls done again after a reset |
| `optional` | the feature runs only with `--all` |
| `c METHOD PARAMS`, `g METHOD PARAMS` | a call to ick, to the game |
| `limit SECONDS` | for the next call (15 without it). A call refused because something is still being read or made ("ask again in a little") is asked again until then |
| `until SECONDS` | the same for a call that starts nothing and is to be asked until its wants hold, as `make.code.result` |
| `set NAME PATH`, `set NAME = VALUE` | keep a value, used as `$NAME` |
| `want PATH OP VALUE` | `==` `!=` `>=` `<=` `>` `<` `~` (near) `has` `hasnt`; the path alone means there and not empty |
| `want refused WORDS` | the call must be refused, in these words |
| `want file PATH`, `want nofile PATH` | a file is there and not empty, or is not there |
| `pic NAME like DRAWING` | a picture, and the drawing it goes beside |
| `see WORDS` | what a person looks for in it, never a pass by itself |
| `left "WHY"` | a step no program can do |
| `structure KEY` | cut one structure of the disc into the pack in ick's data folder, by `h2 structures pack --only KEY` (the `h2` beside `--studio`, else `--game`); `limit` stands before it as before a call |
| `reset`, `reset all` | nothing open and nothing unsaved, and the disc read from again; `all` turns the packages of earlier areas off |
| `restart` | stop the program and start it with the same data. The lines before the first `feature` are done again but for `map.new`, so what was saved in the level is there |

Paths are `.a.b`, `[0]`, `[-1]`, `[key=value]`, `[key~words]`, `.#` (how many)
and `.` (the whole answer). `$O`, `$DATA`, `$DISC`, `$H2_DISC`, `$AREA` and
`$GAME` (the game's socket) are always there. The lines before the first
`feature` are done again after every reset, with `map.new` putting its level in
the place of the first one. When one of them does not work then, each failure
after it says so: it may be of a level that is not there.

A feature that ends with ick's "Unsaved changes" question still open failed,
whatever its calls answered: the question lies over every picture after it.

`$O` starts with five made-up files: `skill/SKILL.md`, a skill for the
assistant that places rocks; `frames.csv`, a table of 60 frames, one
of them a hitch; `dolly.jma`, a camera's movement of 46 frames; `gen.go`, a
program that draws a badge for Make's From code; and `any.png`. A data
folder the runner makes has two made-up recordings of the game, `1` and `2`,
the second with slower physics. They are in `scripts/studio-run/made-up` and
compiled in, except `any.png`, which the runner draws (`madeup.go`). It writes
two more into that folder for Captures (`match.go`): `films/made-up.h2film`, two
minutes on Lockout with nothing in them to replay, and `screenshots/made-up.png`,
a picture that says it was taken on Coagulation.

`$O/any.ttf` is Selawik, a font under the SIL Open Font License, for steps that
make a game font from a font file. Its licence is beside it in `made-up/`.

## Interfaces

| Flag | Meaning |
|---|---|
| `--only AREA,...`, `--from N` | some files; the results of the others in `--out` are kept |
| `--all` | the optional features too |
| `--go-on` | no reset and no skipping after a failure, for writing steps |
| `--answers` | every whole answer to `answers.jsonl` |
| `--data DIR`, `--tags DIR` | a data folder to use, a tags tree to copy into it (see below) |
| `--imports DIR` | a data folder Halo 3 levels were imported to: its `lightmaps` and `materials` are copied beside the tags, which their light, pictures and water are not in |
| `--game-args WORDS` | more words for `h2 serve` |
| `--repo DIR` | the source `--dry` reads the methods from |
| `--ick-game`, `--outside` | allow the calls held back below; with `--ick-game` a `g` line is asked of the newest game ick started, and no other is started |

With `--tags` and no `--data`, the run's copy of the tags is kept in
`TAGS.copies` when it ends, up to 6 of them. The next run takes one, compares
it with the folder and copies again only what differs. Deleting a copy instead
sends macOS an event for each of its files, which keeps `fseventsd` at a whole
core. The kept copies can be deleted whenever no run is starting.

`--out` holds `result.jsonl` (a line a step, as it goes), `result.html` (written
every minute and at the end), `pics/`, `drawings/` and `ick.log`. Marks made on
the page stay in the browser and save as a file.

## Rules and limits

- ick and the game share the one data folder, so the game sees the packages.
- Calls that start a game from ick are held back without `--ick-game`. Calls
  that reach an account, a model, a share or a device are held back without
  `--outside` (`guard.go`).
- After 25 crashes the run stops.
- A method the running ick lacks is "not run", never a failure.
- `TMPDIR` has to be short enough for a socket path of 100 letters.

## Not verified

- `g` lines, `$GAME` and the shared folder against a real game.
