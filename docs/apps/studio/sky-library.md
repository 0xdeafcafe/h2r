# Sky library

Status: Partly built. A level wears a local preset in Studio only: the environment file's pick names a preset, not its package, so the game reads the shipped one.
Code: `crates/apps/studio/src/app/sky_library.rs` (`read`, `edited`, `set`, `save`, `new`), `crates/apps/studio/src/api/sky.rs` (`sky.*`), `crates/apps/studio/src/app/sky3d.rs` (`rewear`). Tests: `crates/apps/studio/src/api/tests/sky_tests.rs`, `app::sky_library::tests`.
Switch: none.

| Method | Does | Writes |
|---|---|---|
| `sky.list {query?, family?}` | every preset, with `fits`, `live`, `worn`, `draft`, `local`, `overrides` | nothing |
| `sky.get {name}` | one preset whole: its keys, YAML, path, dial ranges | nothing |
| `sky.set {name, ...}` | edits the preset's draft; drawn at once when the open level wears it | nothing |
| `sky.revert {name}` | drops the draft; the file's preset back in force | nothing |
| `sky.save {name}` | writes the draft into a local package | `<data>/packages/sky-<name>/` |
| `sky.new {from, name, label, maps?}` | a copy under a new name in a new local package | `<data>/packages/sky-<name>/` |

The library is every 3D sky preset Studio can wear, with the working copies an agent edits. Wearing one is `env.sky {preset}` ([light-lens.md](light-lens.md), "Original sky or 3D sky"); the method rows are in [agent-api-workspace.md](agent-api/agent-api-workspace.md).

## How it works

```mermaid
flowchart LR
  shipped[content/sky] --> read
  local["data/packages/sky-*"] --> read
  drafts[drafts in the App] --> read
  read[sky_library::read] --> presets[sky3d::presets]
  presets --> pick[env.sky pick, picker, air]
  set[sky.set] --> drafts
  set --> rewear[sky3d::rewear]
  save[sky.save / sky.new] --> local
```

| Source | Read as | Written by |
|---|---|---|
| shipped `content/sky` package | the base list | never |
| local package `sky-<name>` (`_` as `-`) | its preset stands in the place of a shipped one of the same name (`overrides`) | `sky.save`, `sky.new` |
| draft (`App::sky_library`) | stands in the place of the file it was taken from | `sky.set`, dropped by `sky.revert` and `sky.save` |

- `sky_library::read` is what `sky3d::presets` returns, so the picker, `env.sky` and the preset's air read local presets and drafts too.
- `sky.set` merges the edit into the preset's JSON, reads it as a `SkyPreset` (unknown keys refused), and keeps it only if its YAML parses back the same (`SkyPreset::parse`, with `sky3d::check`: at most 3 bodies, one of each kind, each dial in range).
- When the open level wears the preset (3D sky, resolved, the pick or the level's own), `sky3d::rewear` resolves it again with the owner's edits over it and puts the air again. No undo step: the bodies are a view of the pick.
- The local packages live under a root the library holds (`sky_library::set_root`); Studio's data root when none is set.

## Rules and limits

| Rule | Where |
|---|---|
| A shipped preset is never written. Its first save makes `sky-<name>` by the local-package rules (`package_doc::new`, `package_doc::put_item_file`), same name and `maps`, label gaining " (edited)" | `sky_library::save` |
| A save keeps the source's leading `#` lines and writes the rest from the preset; comments and layout further down are not kept | `sky_library::header` |
| A save is refused when the source changed on disk since the draft began | `sky_library::save` |
| `sky.new` is create-only: a name the library has, or a package that exists, is refused. Its `maps` default to the open level, which makes it that level's own preset (the later item) | `sky_library::new` |
| Atmosphere and layer edits are drawn live only on a picked preset: a level's own default sets no air | `level_light::sky_selection::Plan::hand` |
| A body edit whose art the level's sky lacks leaves the drawn bodies as they were and says why (`live.said`) | `sky3d::rewear` |

## Not verified

- Nothing here has been compiled or run.
- Whether a game build accepts a local package's `sky-preset` item.
