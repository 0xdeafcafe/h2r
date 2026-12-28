# Command pane

Status: Built.
Code: `crates/apps/studio/src/ui/palette.rs` (`PaletteUi`), `crates/apps/studio/src/api/command.rs` and `crates/tools/command-search/src/lib.rs` (`Index`).
Tests: `crates/tools/command-search/src/tests.rs`, `crates/apps/studio/src/api/tests/command_tests.rs` and `crates/apps/studio/src/headless/frame_shots.rs`.
Switch: none.

| Start with | What appears |
|---|---|
| Empty field | What was used last, then the commands the page in front is likeliest to want, then the rest |
| Words | One ranked list across kinds, including guide titles and the open tag's fields |
| `#` | Tags, with optional `group:` and `in:` filters |
| `@` | Objects placed in the open level |
| `:` or `=` | Fields of the open tag or just their values |
| `>` | Commands, panels, settings and registered API actions |
| `/` | Settings |
| `?` | Shortcut help |

The [kit](component-kit.md#command-pane) marks the first result.
Return runs the marked row. For any non-empty query the last row is
[Ask the assistant](assistant.md#the-command-pane). When nothing matches,
the pane says **Nothing found** above that row.

## With no words

`app/commands/useful.rs` has a list of commands for every page, best first:
Play, Place and Ground on a level, Open a level and New on Home. One that is
off, or was used lately and so is above, is left out. The list is part of the
snapshot taken on opening, so it costs no search. `>` alone has the same order.

## Matching

| Order | Example |
|---|---|
| Whole name | `lamp` in `lamp` |
| Start of name | `lamp` in `lampshade` |
| Start of a word | `lamp` in `deskLamp` |
| Contiguous letters | `lamp` in `clamp` |
| Consecutive initials | `hll` in `hinge_light_long` |
| Alias | A tag's path, a menu group or a field value |

Every word must match. Capital changes and punctuation separate words.
`command_search::Index` keeps lower-case spellings and initials, and
uses the rarest single-letter or adjacent byte pair list to narrow the search.
Among equally strong matches, recent use comes first, then the open
context, shorter names and the kind. A vehicle beats its model on a tie.

Only a miss across all eligible kinds allows a single correction in
one word of at least five letters. The word can lack one letter, have
one wrong letter or swap two adjacent letters. `hello` cannot match
`hinge_light_long` by scattered letters.

## How it works

| Stage | Owner |
|---|---|
| Open | `PaletteUi::draw` shows the field immediately and requests rows on the following frame |
| Capture | `app/commands/bar.rs` takes owned snapshots. Source, workspace, package and level revisions determine which inputs change |
| Index | `api/command.rs` keeps a worker for the API instance. It builds and reuses the library, placements and field indices. Menu availability and history refresh on opening |
| Type | Dropping a pending request cancels its reply. The list keeps its previous rows until the latest reply arrives. A pending Return applies to that reply |
| Paint | `ui/kit/find.rs` visits only visible rows. `ui/palette/wells.rs` reserves space only for an available picture |
| Run | [`command.run`](agent-api/agent-api.md#command-pane) resolves the id again against the live selection and permissions |

The pane requests up to 200 rows. The [socket](agent-api/agent-api.md#command-pane)
can also search inside a tag or list what uses it. A search of an unavailable
index reports why. A level that cannot be read leaves a warning with the results.

## Not verified

`hundred_thousand_names` measures ranking on generated names. It excludes
cold library reads, snapshots, drawing and the time to open a result.
