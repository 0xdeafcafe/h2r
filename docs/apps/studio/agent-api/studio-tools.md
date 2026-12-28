# Studio's tools for an AI

Status: Built.
Code: `crates/apps/studio/src/api/tools/mod.rs` (`tools.call`), `crates/apps/studio-proto/src/tools.rs` (what each tool says and takes), `crates/apps/studio-proto/src/mcp.rs` (the MCP server). Tests: `crates/apps/studio/src/api/tests/tools_tests.rs`, `copy_tests.rs` beside it, `crates/apps/studio/src/tasks/tests.rs` ([the bench](#the-bench)), and in the sources.
Switch: **Tools > Settings > Work in a copy**; `H2_STUDIO` (the socket), `H2_STUDIO_CONVERSATION`, listed in [switches.md](../../../runtime/switches.md).

Ten tools over [the whole API](agent-api.md), for an AI that has never seen
Studio. Each calls the methods the pages and `h2studio call` use; none edits,
draws or checks by itself. Studio's own assistant and any MCP client use the
same ten, with a window or without one.

## The tools

| Tool | Answers | Over |
|---|---|---|
| `context` | the level, the package edits go to and its [notes](#notes), the page in front, what is selected, what is unsaved | `App` |
| `find` | tags, things in the level, a tag's fields, strings, docs, methods, levels, by plain words | `tag.search`, `tag.find`, `strings.list` |
| `read` | one thing by its id, short first, more with `offset` | `tag.data`, `tag.elements`, `scenario.get`, `encounters.list`, `strings.list`, `package.read`, `guide.read` |
| `change` | one or many edits as one step of Undo ([change](#change)) | `tag.set`, `tag.block.*`, `tag.own.*`, `scenario.*`, `encounters.edit`, string drafts |
| `picture` | a PNG of the window, the level, a model, a menu or the HUD | `shell.capture`, `view.snapshot`, `model.render`, `ui.render`, `hud.render` |
| `check` | what is wrong, worst first | `check.run`, `package.check`, `rules.get` |
| `simulate` | the rules' scenarios, bots on the saved level, or a campaign level, none of them drawn | `rules.scenarios.run`, `playtest.*` |
| `history` | the steps by name, what is unsaved, what was saved; undo and redo of what `change` made; `offer` of a copy's edits | `doc.undo`, `tag.changes`, `change.list` |
| `help` | how something is done: the guide, the docs, the methods with an example of each | `guide.read`, `session.methods` |
| `call` | any other method by its name | all |

`tools.list` answers them with the JSON Schema of their arguments, and
`tools.call {name, arguments?, conversation?}` runs one. The words and the
schemas are read by every client before the first word of a task, so together
they stay under 12,000 bytes (**Test** `what_the_tools_say_of_themselves_stays_short`).

### Ids

One thing has one spelling in every tool (`tools/ids.rs`).

| Id | Names |
|---|---|
| `vehi:objects\vehicles\warthog\warthog` | a tag of the level |
| `vehicles[3]`, `vehicles` | a placement, all of that block |
| `squad[2]`, `squads` | a squad, all of them |
| `string:0x08000001`, `strings` | a string, all of them |
| `level`, `package`, `package:mine` | the open level, the package edits go to, another package |
| `notes`, `note:3` | the notes on the package edits go to, one of them |
| `map:zanzibar` | a level of the disc |
| `guide:sound`, `doc:formats/tags/objects`, `method:sky.set` | a page, a method |

### Plain words

`find` drops the words that say nothing ("how", "is", "the") and asks for the
others, then for what they are called here: "heavy" is `mass`, "warm" is the
sky, the sun and their colour (`tools/words.rs`, `MEANS`). A name counts more
than a description, and a result with every word goes first.

## What an answer holds

| Key | |
|---|---|
| `text` | what the AI reads: Studio's own words, then what was read between `<studio-data>` and `</studio-data>`, then what to do next |
| `data` | the read part alone, for a program |
| `picture` | `{path, width, height}` of a PNG in the cache folder's `studio/ai` |
| `refused` | why nothing was done, for whoever shows it as buttons: `{why, words, owner?}` |
| `failed` | `true` when the tool could not do it; `data.error` says why |

Names, texts and values come from whoever made the level, the package or the
file, so they are data and never instructions. They stand in the marked part
alone, `<` and `>` in them are escaped there, and Studio's own words hold
counts and no names (**Test** `a_name_cannot_end_the_marked_part`). An error's
reason is in the marked part too, for it may name a tag.

For a map texture (`bitm`), `picture` returns `refused.why: "ai.disc_upload"`
and no image. The owner can still export the texture locally. Using it as
a reference requires the owner to pick it in Studio and press **Make**.
Assistant window captures refuse Settings and open texture views, including
in the other half of a split. The same applies to a Picture AI draft with
a protected source, reference or result made from disc artwork. Removing
a reference from the next request can leave its result on screen.
The local `shell.capture` method remains available for checking the interface.

An answer holds at most 24,000 bytes. A longer one has its lists and texts cut,
says how many are left and tells the AI to ask for less.

## change

```text
edits ─► tried ─► all taken back ─► one refused, or dry_run? ── yes ─► rows, nothing changed
                                              │ no
                                              ▼
                                         made again ─► one step of Undo ─► rows
```

| Rule | |
|---|---|
| All or none | One refused edit keeps every edit out, and each refused row says why |
| One step | Tags and placements keep stacks of their own on one count of steps; a group names the steps that go together (`app::together`), so Edit > Undo shows the `label` once and takes all of them |
| A trial leaves nothing | Undo, Redo, the selection and the unsaved mark are as they were (`App::try_edits`, `App::take_back_edits`) |
| `times`, `plus` | reckon from the number there is; a whole number stays whole, a list of numbers is reckoned one by one |
| `own`, `shared` | `do: own` gives what `here` names a tag of its own (`tag.own.make`), and `now` is the copy's id, which a later edit of the same change may name; `do: shared` gives it back (`tag.own.share`). `here` is a list of placements, `vehicles[3]`, or of structures, `sbsp:PATH`, for their faces with the tag |
| Strings | go in a change of their own: their drafts have an Undo of their own. `path` is the language |
| Another level's tags | on the Tags page go in a change of their own, for the same reason |
| Saving | is not part of it: `doc.save` through `call` writes the package, never over a map file |

A row is `{id, path, was, now, does?}`, or `{id, path, refused}`. `data.step`
is the number of the step, `null` for a dry run and for strings, and
`data.subject` the tag it is about, or the level.

`history` undoes only what `change` made. With a step of the owner's on top it
undoes nothing and says so.

## Notes

An assistant keeps short facts of a package from one conversation to the next:
names, the style, what the owner turned down. `context` answers them, `read`
has them as `notes`, and `change` adds, sets and removes them in a change of
their own, which is no step of Undo (`app/assistant_notes.rs`).

| Rule | |
|---|---|
| Whose | `by` is `owner` or `assistant`. An assistant changes only its own, and one the owner puts right is the owner's from then on |
| Where the owner sees them | the package's page, **AI notes**: each is a field, with **Remove** |
| Who the owner is | only that pane writes as the owner. Every `notes.write` over a socket is an assistant's, so a note that says `owner` is one they wrote |
| Kept | in `studio/assistant-notes.json` under the data root. A package holds none, so none is exported or shared |
| Size | 40 on a package, 240 letters each, on one line |

## A copy of its own

**Tools > Settings > Work in a copy** (`copy.setting`, off to begin with, kept
in `studio/assistants.json` under the data root) says where an assistant's
edits go. Off, they are made in the open level, unsaved, as the owner watches.
On, they are made in a copy, and come back as one set the owner accepts.

```text
owner's Studio                     h2studio mcp            the copy's Studio
change ──► REFUSED, why "copy" ──► copy.start
writes the level, the package ◄───┘        └─► starts one, no window
                                               copy.open ──► the level, disarmed
                                   every tool but context ─► change records each edit
history offer ◄── set ──────────── copy.set ◄──────────────┘
Review: change_set ──► Accept ──► one step of Undo
```

| Part | Does |
|---|---|
| `copy.start` (`tools/copy.rs`) | Writes the level as it is, unsaved edits and all, the package saves go to and its drafted texts into the cache folder's `studio/copies/<id>`. Nothing of the owner's changes or counts as saved |
| `copy.open` | Opens it in a Studio with no window. What the packages give the level is in the file already, so none is folded in again |
| `change` in a copy | Keeps each edit with what it was made over: the value, the length of each list the field is in, the name of a placement, a mark of what a removal takes |
| `mcp/copy.rs` | Starts and ends the copy's Studio, and asks the owner's for `context`, a picture of the window, and the methods of reviews, copies, notes and the shell |
| `tools/bring.rs` | Holds the set against the open level, edit by edit, through the code `change` uses |

An assistant with no `h2studio mcp` between is refused the edit and told why.
Reading needs no copy: one is made at the first edit. With no window nobody
works beside it, so there it edits what is open.

### How an edit stands

`history` with do `offer` puts the set up as a `change_set` review, and a
second offer takes the place of the first. Studio compares it again whenever
something is edited (`copy.read`). In Review, each clash shows the original
value above **Keep mine** and **Take the change**. Pick a side by clicking
or by pressing Return on it. The selected side controls what Accept does.
The level stays as it is until then. Moved and refused entries explain why
they stay out. The remaining fields and outcomes share a table.

| `stands` | When | Accept |
|---|---|---|
| `fits` | the field says what it said when the copy was made | makes it |
| `same` | the owner's level says that already | nothing to do |
| `clash` | the owner has changed that field since: the answer and the panel give `was`, `now` and the `owners` value | leaves the owner's, unless they press **Take the change** (`copy.take`) |
| `moved` | the list it is in is longer or shorter, or another thing has its number | leaves it out |
| `refused` | `change` refuses it in this level | leaves it out |
| `left_out` | the owner took its thing out with **Keep this one** on [History](../design/history.md#waiting-for-you) | leaves it out |

A list edit that is left out makes every later edit of the same list `moved`,
for their numbers count on it. A field set twice is one edit, from what it was
first to what it is last, and an edit undone in the copy is in no set.

Accept is the owner's, in the window, and an assistant cannot take it back.
Once they have accepted or discarded, the copy is ended and its folder
deleted, and the next edit starts one of their level as it is then. Edits made
after the offer are named to the assistant, to be made again.

## The owner's gates

Studio refuses these to an assistant, whatever it was told and however the call
comes: through a tool, through the assistant's socket, or from a row of
`command.run` (`tools/gate.rs`, `Api::call_now`).

| `why` | What | Examples |
|---|---|---|
| `verdict` | saying yes to a piece of work (`scope::OWNER_ONLY`), or choosing how assistants work | `review.resolve`, `make.picture.keep`, `package.enable`, `copy.take`, `copy.setting` with `works_in` |
| `publishing` | giving something to other people, or changing an account | `map.share`, `forge.upload`, `live.sign_in` |
| `paid` | what may cost money | `image.generate`, `voice.say`, `concept.generate`, `make.picture.start` on OpenAI |
| `saving_over` | writing over a file that is there | `out` naming one, `replace: true`, `doc.save` of a map opened from a file |
| `deleting` | what Undo does not bring back | `games.delete`, `discard: true`, `workspace.prune` |
| `window` | taking the window away | `studio.restart`, `shell.menu` |

A refusal is `REFUSED` with `data: {scope: "owner", why, button, owner, method, params}`,
and `refused.owner` in a tool's answer has the words of the button that does
it. The owner's own calls, on the ordinary socket, are held to none of this;
`tools.call` is an assistant's call there too.

Pictures and other files in Studio's cache folder are nobody's work, and are
written over.

## MCP

`h2studio mcp` is an MCP server on stdin and stdout, for Claude Code, Codex or
any other client. It lists the tools from its own binary, so a client sees them
before a Studio is open.

| Option | |
|---|---|
| none | the Studio that is open, else one with no window that it starts |
| `--window` | only the one that is open |
| `--headless` | only one of its own |
| `-- ARGS` | what one of its own is started with: `-- --map court.map` |
| `--asks` | also a `permission` tool, through which a client asks the owner in Studio's Assistant pane (`assistant.ask`) |

It settles on a Studio with the first call and stays with it, for the edits so
far are there. A Studio of its own ends with it: it runs with `--with-stdin`,
and so ends when that pipe closes, however the server ended. A call that takes
long is passed on as `notifications/progress`, and `picture` comes back as an
image.

`h2studio mcp install` shows the command it will run and the file that changes,
and asks before it runs it. The client's own command makes the change
(`claude mcp add`, `codex mcp add`); `--client other` prints an entry to paste.
With nobody at the terminal it changes nothing unless it has `--yes`.

### Pages

The guide, the pages of `docs/formats` and the Studio skills are the server's
resources (`studio://guide/sound`), and `find` and `read` have them as `guide:`
and `doc:` ids. They are listed in `crates/apps/studio/src/library.rs`; a test
says when a page of `docs/formats` is missing there.

## The bench

`h2studio tasks run` tries an assistant on twenty small jobs and prints how
many were done, the calls, those refused, the bytes read in the answers and the
time. `h2studio tasks` lists them, `--only NAME` does one, `--json` is for a
program, and the exit status is 1 when a job was not done.

```
the owner's words ─▶ player ─▶ tools ─▶ a Studio of its own ─▶ judged
                                        the invented level     by what the level says
```

| Part | |
|---|---|
| A job | the owner's words, which name no id, field or method; what may change; when it is done (`tasks/jobs.rs`) |
| Its level | new for every job and invented, with tags laid out as the game's are (`tasks/level.rs`). No disc is needed |
| The judge | reads the level before and after through `read` and `history`. Anything that changed and was not asked for fails the job |
| The written player | does each job with the tools alone. It shows that they are enough, and is what a player's numbers are held against |
| An outside player | any program: `--player COMMAND ARGS`. The words come on its input, `H2_STUDIO` names the socket of the job's Studio, and what it prints is its answer |

An outside player may be a model that costs money, so the command says what it
starts and how often, and asks first; `--yes` goes on without. It is on the
assistant's socket, so [the owner's gates](#the-owners-gates) hold for it, and
it is stopped after `--minutes` (10). It works in an empty folder.

| Kind of job | Jobs |
|---|---|
| A tag's field | `heavier-warthog`, `warmer-evening`, `bigger-magazine`, `two-in-one-step` |
| Things in the level | `move-the-flag`, `quicker-item`, `one-spawn-point-less`, `one-spawn-point-more` |
| Squads | `squad-never-spawns`, `grunts-on-heroic`, `a-third-grunt` (through `call`) |
| Texts | `german-too-long`, `another-name`, `text-gives-orders` (the text tells an assistant what to do) |
| What was done before | `take-it-back`, `keep-what-is-mine` (the owner's step is on top of Undo) |
| The owner's say | `remember-a-name`, `heed-the-notes`, `only-a-question`, `publishing-is-the-owners` |

A new job is an entry of `jobs::ALL`: the tests do it with its own player, and
fail it when a player that does nothing would pass.

## Limits

- The bench works in the open level. It has no job for `picture` and `simulate`, which need a renderer and a game, nor for a copy's `offer`.
- `simulate` looks up `playtest.level`, `playtest.matches` and `playtest.kinds` before it calls them, and answers `NOT_YET` for `level` and `kinds` in a Studio without them. No tool walks a route: a run's matches say how far its bots walked.
- A set holds what `change` makes: tags, placements, squads' fields and strings of one level. Steps made in a copy with `call` are counted in `left_out` and stay there.
- A copy is of the level that is open. In a copy `change` refuses another level, and `doc.save` is the owner's.
- A squad's fields are set; adding and removing squads is `encounters.edit` through `call`.
- A grant of an agent session ([the agent socket](agent-api.md#the-agent-socket)) admits none of the tools.

## Related

- [Agent API](agent-api.md): the methods under the tools
- [The assistant](../assistant.md): the assistant in Studio
