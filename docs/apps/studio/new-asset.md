# New asset: one entry for making a picture asset

Status: Built (headless and API; the window's painting in a windowed Studio is not verified). Code: `crates/apps/studio/src/app/new_asset.rs`, `src/api/new_asset.rs`, `src/ui/new_asset.rs`. Tests: `src/api/tests/new_asset_tests.rs`. Switch: none.

```mermaid
flowchart LR
  E[File > New asset..., command bar, Account > Codex] --> K[pick a kind]
  K --> P[say what it shows]
  P -->|Make it| G[image job at the kind's size, Codex by default]
  G --> V[preview]
  V -->|owner Keep| I[(package bitmap item + provenance)]
  V -->|change the words| P
```

| Kind | Size | Background | Tag folder |
|---|---|---|---|
| `texture` | 512 x 512 | opaque, tiles | `textures\` |
| `icon` | 256 x 256 | clear | `ui\icons\` |
| `decal` | 512 x 512 | clear | `decals\` |
| `sprite` | 256 x 256 | clear | `effects\sprites\` |

A model is not made here: Codex draws pictures, not meshes. `asset.kinds` says so under `not_made`; a model's skin is a texture, and its mesh is the Modeling tool's.

## How it works

| Step | Code |
|---|---|
| Ask | `App::new_asset_start`: the kind's preface, then the user's words, as an ordinary image job (`app::image_gen`) made to a size with no slot and no reference. `brief` (a `reference.brief` sha256) opens the prompt and goes in the provenance, as for `image.generate` |
| Check Codex first | When the source is Codex, a missing or signed-out CLI is refused with the fix before a job starts ([codex-link.md](codex-link.md)) |
| Preview | `App::new_asset_report`: state, the fitted PNG's path and size, or why it failed and what to do. The window draws the picture |
| Keep | `App::new_asset_keep`: `import.bitmap` of the fitted picture into a local package (`<folder>\<name>` unless `tag`), then `<name>.provenance.json` beside the item's source: prompt, prompt as sent and as revised, generator, brief |

The name is the first four words of the prompt (lowercase, `_`), or the one given. The package is the one given, else the edit target; the window offers the local packages and has a default.

## Rules

| Rule | Detail |
|---|---|
| No retail pictures | No reference goes with the job; nothing of the disc reaches the generator. An asset meant to look like Halo 2 takes a brief first ([art bible skill](../../../.claude/skills/h2-art-bible/SKILL.md)) |
| Owner's Keep | `asset.new.keep` is `scope::OWNER_ONLY`. The Chat makes and previews; the owner keeps |
| Storage | One linear ARGB8888 image, no mips, as `import.bitmap` writes. A new tag is a Shape change: a game takes it by a build and a load |
| One at a time | One image job runs at a time; a second `asset.new` while one runs is refused until it finishes |
| Other sources | With `H2_IMAGEGEN=fake` or `openai` the same window and methods run on that source; the Codex checks are skipped |

## Methods

[agent-api-media.md](agent-api/agent-api-media.md#codex-and-new-asset) lists `asset.kinds`, `asset.new`, `asset.new.result` and `asset.new.keep`. The window and the methods call the same `App::new_asset_*`. The menu item is `shell.menu {item:"new-asset"}`.

## Not verified

The window painted in a windowed Studio, and a real Codex making each kind. Whether 256 and 512 pixels suit every use: a kind's size is a default, `size` overrides it.
