# The editor's agent API: sweeps

Status: Partly built. One kind (`held-weapons`) at one tier (`draft`); the game tier and the other kinds are design.
Code: `crates/apps/studio/src/api/sweep.rs` (`KINDS`, the runner), `crates/apps/studio/src/api/sweep/held_weapons.rs`, the holding pose in `crates/apps/studio/src/app/in_hands/hold.rs`. Tests: `crates/apps/studio/src/api/sweep/tests.rs`, `app::in_hands::hold::tests`.
Switch: none.

`check.sweep` runs one content check over many items and gives back a
picture or a named failure for each, with a contact sheet of them all:
"every weapon in this biped's hands", in one call. Each picture is the one
a single call of the kind's method draws (`model.render`), so a sweep
shows nothing a single call would not. The index is [agent-api.md](agent-api.md).

## How it works

```
check.sweep {kind, subject, over?, tier, views?, out?, workers?, size?, map?, pogo?}
   |  the kind's items(): checks the subject, lists the items
   v
 job {id}  -- each turn of Studio's loop: `workers` items --.
   |        -- check.sweep.result {wait_ms}: until done ----+
   v                                                         |
 kind's draw(item, view) -> model.render ... -> PNG | failure
   |
   v  last item in
 sheet.png (one cell per item and view; a failure is a red cell with its name)
```

- **The runner** (`api/sweep.rs`) is on Studio's own thread: Studio draws
  with its one renderer. A sweep draws `workers` items (1 to 16, default 1)
  each turn of the window's loop between frames, or of `h2studio
  --serve`'s loop (`Api::settle_waits`), and as many as fit while a
  `check.sweep.result` call waits. More workers finish sooner and slow the
  window more. While a sweep has items left the window draws at full rate
  (`Api::sweeping`, the redraw reason `sweep`).
- **A kind** is a row of `KINDS`: its subject, what it goes over by
  default, its views, its failure names, and two functions: `items` (check
  the subject, list the items; an error refuses the call and no job
  starts) and `draw` (one item in one view, through the API's own
  methods). A later kind (seats, effects, screens, HUD states, levels) is
  one row and its two functions.
- **Pictures** go to `out` (a directory), default the cache directory's
  `studio/sweep/<kind>-<subject>-<seconds>-<id>/`, never into a Git
  checkout (`REFUSED` before anything is drawn). Each is
  `<index>_<item>_<view>.png`; the contact sheet is `sheet.png` beside
  them, written when the last item is in.
- **Failures** are named. A method's refusal gives its `data.reason`
  (`model.render`'s names); with none, the runner names the code:
  `no_gpu` (no renderer here), `invalid`, `failed`. An item fails when any
  of its views does; the row carries the first failure and the pictures of
  the views that drew.

## Methods

| Method | Params | Answer |
|---|---|---|
| `check.sweep` | `kind`, `subject`, `tier` (`draft`), `over?`, `views?` (the kind's; default its `default_views`), `out?`, `workers?`, `size?` (`[w, h]`, default `[320, 240]`), `map?`, `pogo?` (as `model.*` takes them) | `{id, total, dir}` |
| `check.sweep.result` | `id`, `wait_ms?` (0 to 600000, default 0: answer at once) | `{id, kind, subject, done, total, drawn, ok, failed, views, dir, rows, sheet, sheet_error?, took_ms}` |
| `check.sweep.kinds` | none | `{tiers, runner_failures, kinds: [{kind, summary, subject, over, views, default_views, failures}]}` |

A row is `{item, tag, ok, images: [{view, path}], notes, failure?, why?}`:
`item` the tag's name, `tag` its `0x...` id, `notes` the method's notes
(the clip a pose used). `sheet` is null until the sweep is done.
An unknown kind, tier or view, a bad `over` or `workers`, and a subject
that does not resolve or is the wrong group are `INVALID_PARAMS`; an
unknown `id` is `REFUSED`. Sweeps last for the Studio session.

## Kinds

| Kind | Subject | Over (default) | Views | Failures |
|---|---|---|---|---|
| `held-weapons` | a `bipd` | `weap`: every weapon `model.list` lists; or another object group, or a list of tags | `hold` (default), `rest` | `not_a_weapon`, `model_fails`, `biped_fails`, `hand_marker_missing`, `no_animation_graph`, `no_animation_for_weapon_class`, `pose_fails` |

### `held-weapons`

Each weapon drawn by `model.render {view: "third_person", biped: subject,
pose: view}` ([agent-api-models.md](agent-api-models.md#model)):

- `hold`: the biped at frame 0 of its graph's idle for the weapon, the
  weapon at the posed right-hand marker (`unit right_hand_node`). The
  idle is the one the game asks for when a unit takes a weapon
  (`h1_objects::arsenal::WEAPON_CLASS`: `0x000cd6a0` to `0x0010fcd0`
  to `0x001cc3f0`, action `idle`): mode `combat`, the weapon's class
  (`weap +0x288`) and type (`weap +0x28c`, `any` when null), each tried
  exact and then `any` (`0x2963f0`). None found is
  `no_animation_for_weapon_class`, and `why` names the label asked for
  (`combat:missile:rl:idle`) and the classes the graph has idles for; a
  unit in the game could not take that weapon either. The row's notes
  name the action used and say when it was found through `any`. An
  action in an inherited graph is followed when that graph's nodes are
  the biped graph's by name and order; otherwise `pose_fails`.
- `rest`: the biped unanimated, the weapon at the marker's rest frame.

A tag that is not a `weap` is `not_a_weapon` before anything is drawn.

## On the disc

The multiplayer Master Chief with every weapon of a map, held
(`source.maps` lists the maps; a subject that names several bipeds is
refused with the candidates):

```
h2 studio check.sweep '{"kind":"held-weapons","subject":"masterchief_mp","tier":"draft","map":"coagulation","workers":4}'
h2 studio check.sweep.result '{"id":1,"wait_ms":600000}'
```

`over: ["battle_rifle", "smg"]` narrows it; `views: ["hold", "rest"]`
adds the unposed picture beside each.

## Tests

`api/sweep/tests.rs` builds an invented kit with the Halo 1 converter's
writers (no game data): a two-bone biped with a `right_hand` marker and
`combat:rifle` and `combat:pistol` idles, the same biped naming no hand
marker, and four weapons (rifle `rifle`/`smg`, pistol `pistol`, launcher
`missile`/`rl`, one with no model). It checks: four weapons give four
rows in `model.list`'s order; the weapon with no model is `model_fails`;
the launcher is `no_animation_for_weapon_class` with
`combat:missile:rl:idle` in `why`; the rifle's type falls back to `any`
and the pistol finds its own idle, and their pictures differ; the biped
with no hand marker fails every row in both views and still gets a
sheet; a `bipd` swept is `not_a_weapon`; pictures land under the cache
directory by default and a Git checkout is refused; bad requests are
refused before a job starts; the loop draws `workers` items a turn.
Pictures are checked where there is a GPU; elsewhere the drawable rows
fail `no_gpu` and every other failure is still checked.
`app::in_hands::hold::tests` checks the lookup order on its own.
