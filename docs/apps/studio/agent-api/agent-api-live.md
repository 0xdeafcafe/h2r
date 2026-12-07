# Live edits in one call (`tune.*`)

Status: Built.
Code: `crates/apps/studio/src/api/tune.rs`, `crates/apps/studio/src/api/tune/plan.rs`; the game's half is `render.settled` in `crates/extensions/game-render/src/render_agent.rs`. Tests: `crates/apps/studio/src/api/tune/tests.rs` (an invented game), `plan.rs`'s own.

An agent edits typed tag fields in the paired game and sees them there in
one call: `tune.apply` plans each edit, sends one `edit.batch`, takes the
refresh each field needs up to the limit it is given, and waits until the
game has drawn past the write. `tune.keep` turns what the game holds into
edit-file lines; `tune.drop` takes it back out. The game owns `edit.*`
and `live.*` (Xbox Live), so these are `tune.*`. The index is
[agent-api.md](agent-api.md); pairing is
[agent-api-pairing.md](agent-api-pairing.md).

```
agent ──tune.apply──> Studio ──edit.map──────────────> game   epoch, session
                             ──edit.get (each edit)──>        group, name, value (was)
                             ──edit.batch {was}──────>        one journal entry
                             ──world.object.respawn──>        rung 2 only
                             ──render.settled (poll)─>        until drawn past the write
```

## Rungs

Each edit's field is found in the tag definitions (`tags::defs`) by the
game's path syntax, embedded structs looked through. Its `applies=`, else
the nearest one declared above it, gives the effect
([live-mirror.md](../../live-mirror/live-mirror.md), "How an edit
applies"); the effect and the group give the rung.

| Rung | Means | Edits |
|---|---|---|
| 0 | in place: the game reads the field where it lies | `now` and `next_use` fields of groups with no host copy (`ligh`, `effe`, `jpt!`) |
| 1 | the write's `TagWrite` notice decodes a host copy again ([realtime-edits.md](../realtime-edits.md), "Tag-write notices") | `now` and `next_use` fields of `shad stem spas vrtx mode bitm jmad nhdt matg bipd eqip proj vehi weap`; every field of `sbsp` and `ltmp`, which the loaded BSP's native world rebuilds from (`now`) |
| 2 | respawn: the tag's objects are made again (`world.object.respawn {definition}`) | `next_spawn` fields, and `coll` and `phmo` fields with no recorded timing. Only object tags respawn; an `hlmt`, `coll` or `phmo` field shows on the next creation |
| 5 | map reload, from a build holding the edit | `not_known` fields |

Refused whatever the refresh, as a row: a raw-resource field (`raw`,
`rawsize`, a BSP descriptor; Studio's geometry and texture tools send
those as raw edits), a block or data reference (its layout is not a
value), a struct, and a path the definitions or the game do not have.

## Methods

| Method | Params | Result |
|---|---|---|
| `tune.plan` | `{edits: [{tag, group?, path, value, was?}]}` | `{epoch, rows, rung}`; writes nothing |
| `tune.apply` | `{edits, refresh?: auto\|none\|reload, wait?: true, label?, file?, project?}` | `{id, epoch, rows, rung_taken, settled, settled_tick, pending, took_ms, refused, why?, game?}` |
| `tune.keep` | `{id? \| all: true, file, project?}` | `{rows, file, kept}` |
| `tune.drop` | `{id?}` | `{reverted, dropped, respawned}` |

`tag` is a datum or a name and `path` a field path, as `edit.get` takes
them ([agent-api-edit.md](../../../extensions/agent/agent-api-edit.md)).
`value` is typed as `edit.set` takes it. `was`, when given, is the value
the agent expects the game to hold; otherwise the value `edit.get` read
is sent as the batch's `was`.

A row is `{tag, group, name, path, value, was?, holds?, effect, rung,
why, state, file_path?, respawn?}`. `file_path` is the path as an edit
file names it (`object.default_variant` for a scenery's
`default_variant`); `respawn` is `{respawned, skipped}`.

| `state` | Means |
|---|---|
| `planned` | `tune.plan`'s row |
| `applied` | written, and at the rung it needs |
| `written` | written, below the rung it needs; `why` says what shows it |
| `refused` | not written; `why` says why |
| `mismatch` | the game holds another value than `was` (`holds`); nothing of the batch was written |

### `refresh`

| `refresh` | Does |
|---|---|
| `none` | the batch alone: rungs 0 and 1 happen by themselves; `next_spawn` rows are `written` |
| `auto` (default) | the batch, then `world.object.respawn {definition}` once per object tag with a `next_spawn` row. `not_known` rows are `written`; `reload` rows are `refused` |
| `reload` | needs `project`. Each planned row becomes a set line of local edit file `file` (default `tune`, as `edits.set`), then the project is built and loaded as `project.play` does. The game's memory takes no write, since the reload would drop it. `game` is `maps.load`'s answer |

Nothing goes past `refresh`. A `MISMATCH` or another refusal of the batch
comes back as rows with `id: null`; the game's journal is untouched. A
session that takes no edits (`edit.map`'s `session.writes`) refuses
every row with its reason.

### Waiting

With `wait` (the default), `tune.apply` polls the game's
`render.settled {since_tick}` every 20 ms, from the batch's tick or the
last respawn's, for up to 10 s ([agent-api-edit.md](../../../extensions/agent/agent-api-edit.md#settled)).
`settled_tick` is the tick it settled at; `pending` names the native
consumers still holding a refresh when it gives up. A paused game, or one
that does not list `render.settled`, is not waited on, and `why` says so.

### Keep and drop

`tune.keep` reads the game's journal (`edit.changes`) and writes each
field of entry `id`, or of every entry with `all`, that the game still
holds, as a set line of `<data>/workspace/edits/<file>.yaml`
(`workspace::edits::set_line`, as `edits.set` does; `project` records the
tag's hash as the entry's `was`). A package's project takes the file when
it lists it ([agent-api-workspace.md](agent-api-workspace.md), "Projects
and edit files"). A field with no tag name, a raw path, a field the game
no longer holds or one made on another map is a `skipped` row with `why`.

`tune.drop` calls `edit.revert {id?}` and respawns again the object tags
`tune.apply` respawned for those entries, so their objects take the old
values.

```sh
h2 studio tune.plan '{"edits":[{"tag":"objects\\weapons\\rifle\\battle_rifle\\battle_rifle","path":"bounding_radius","value":0.3}]}'
h2 studio tune.apply '{"edits":[{"tag":"objects\\weapons\\rifle\\battle_rifle\\battle_rifle","path":"bounding_radius","value":0.3}],"refresh":"auto"}'
h2 studio tune.keep '{"id":1,"file":"tuning"}'
h2 studio tune.drop '{"id":1}'
```
