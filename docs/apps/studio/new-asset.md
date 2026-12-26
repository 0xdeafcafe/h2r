# New picture: one entry for making a picture

Status: Built (headless and API; the page's painting in a windowed Studio is not verified). Code: `crates/apps/studio/src/app/new_asset.rs`, `src/api/new_asset.rs`, `src/ui/new_asset.rs`. Tests: `src/api/tests/new_asset_tests.rs`. Switch: none.

```mermaid
flowchart LR
  E[File > New picture..., command pane] --> K[pick a kind]
  K --> P[say what it shows]
  P --> Z[size, art brief, package]
  Z -->|Make picture| G[image job at the size, Codex by default]
  G --> V[preview: a texture tiled 2 x 2]
  V -->|owner Keep| I[(package bitmap item + provenance)]
  V -->|Try again, words edited| P
```

| Kind | Size | Background | Tag folder |
|---|---|---|---|
| `texture` | 512 x 512 | opaque, tiles | `textures\` |
| `icon` | 256 x 256 | clear | `ui\icons\` |
| `decal` | 512 x 512 | clear | `decals\` |
| `sprite` | 256 x 256 | clear | `effects\sprites\` |

A model is not made here: Codex draws pictures, not meshes. `asset.kinds` says so under `not_made`; a model's skin is a texture, and its mesh is the Modeling tool's.

## The page

Choose **Codex** for image generation or **Claude · vector** for a drawing
from text. Claude Code reads the prompt on stdin in print mode with tools
disabled. Studio validates the SVG shapes and renders them locally at the
chosen dimensions (`imagegen/claude.rs`). Edits and reference pictures
require a provider that accepts images.

The choice applies to this picture. It leaves other image jobs and the
Live account alone. Each result retains the provider that made it.

| Part | Does |
|---|---|
| What to make | Texture, Icon, Decal or Sprite, with a line on what it is for |
| What it shows | the words, and an optional name (made from the first words) |
| Size | Small (half), Normal (the kind's size) or Large (double), each side 64 to 2048; the pixels are written under it |
| Art brief | none, or one `reference.brief` cut (a searchable picker of the briefs on this machine and the checked-in ones); it opens the prompt and its stamp goes in the provenance |
| Destination | choose a local package or create one inline. With no package selected, you can still generate and preview a picture. **Keep** requires a destination. |
| Output | under the package, the tag and source file Keep writes, checked before the picture is made: a package that adds the tag already, or holds a file of that name, turns Make picture off with the reason |
| Make picture | starts the image job and shows the provider and elapsed seconds |
| The picture | a texture is shown twice over each way, so a seam shows; **Keep**, **Try again** (a new picture from the words as edited) and **Open the picture**. A failure is said in words with its fix. Keep takes the name in the name field, so a name in use is changed there without drawing again. Once kept: the tag, the package, that a build and a load show it, and **Show the package folder** |

The tool is a page of the strip (`new-asset`, [frame.md](frame.md#tool-pages)); on a narrow window the fields and the preview shrink. `asset.new.open` shows it (with fields filled), `asset.new.close` closes it; a picture being made goes on.

## How it works

| Step | Code |
|---|---|
| Ask | `App::new_asset_start`: the kind's preface, then the user's words, as an ordinary image job (`app::image_gen`) made to a size with no slot and no reference. `brief` (a `reference.brief` sha256) opens the prompt and goes in the provenance, as for `image.generate` |
| Check Codex first | When the source is Codex, a missing or signed-out CLI is refused with the fix before a job starts ([codex-link.md](codex-link.md)) |
| Preview | `App::new_asset_report`: state, the fitted PNG's path and size, or why it failed and what to do. The page draws the picture |
| Check | `check_target`: the tag path, the package, an item that adds the tag and a source file already there, writing nothing. `asset.new.result` reports it as `conflict` |
| Keep | `App::new_asset_keep`: `import.bitmap` of the fitted picture into a local package (`<folder>\<name>` unless `tag`), then `<name>.provenance.json` beside the item's source: prompt, prompt as sent and as revised, generator, brief |

The name is the first four words of the prompt (lowercase, `_`), or the one given. The package is the one given, else the edit target; `asset.new.keep` without `package` keeps into that package, else the edit target as it is then.

The **Destination** panel in New picture, New tag and Make
(`src/ui/new_asset/destination.rs`) starts with the draft’s local package
or the active edit target. Otherwise, choose a package from the list.
Long lists have a search field. If the chosen package disappears, Studio
asks for a destination again and keeps the draft.

**New package** reveals the name field. It opens automatically when there
are no local packages. **Create package** creates an empty package and
selects it for this draft. The workspace edit target stays unchanged.
**Make picture** and **Try again** need a selected package before they
can start a generation. **Keep** or **Create tag** writes the asset in a
separate step.

## Rules

| Rule | Detail |
|---|---|
| No retail pictures | No reference goes with the job; nothing of the disc reaches the generator. A picture meant to look like Halo 2 takes a brief first (the page's Art brief field) ([art bible skill](../../../.claude/skills/h2-art-bible/SKILL.md)) |
| Owner's Keep | `asset.new.keep` is `scope::OWNER_ONLY`. The Chat makes and previews; the owner keeps |
| Storage | One linear ARGB8888 image, no mips, as `import.bitmap` writes. A new tag is a Shape change: a game takes it by a build and a load |
| One at a time | One image job runs at a time; a second `asset.new` while one runs is refused until it finishes |
| Other sources | With `H2_IMAGEGEN=fake` or `openai` the same page and methods run on that source; the Codex checks are skipped |

## New tag

Every entry point opens one New tag flow (`App::open_new_tag`,
`src/app/assets/creation.rs`; the dialog is `src/ui/new_tag.rs`):

| Entry point | Scope | Prefill |
|---|---|---|
| tag library **New tag…** | All scenarios, or the open map | the selected tag's folder and type, else the type a `bipd:` search names |
| Viewport **More > New scenario tag…** and its key | the open map | the page in front |
| UI Screens **New screen tag…** | Main menu | the page in front |
| HUD **New HUD tag…** | the HUD's map | the page in front |
| `shell.dialog {id:"new-tag"}` | All scenarios | the page in front |
| Tag header **More > New tag…** | the link's own scope: All scenarios for a tag that reaches every map, the map for a level's tag (`frame::Scope`), never the loaded map's alone | the link's folder and type (`ui/frame/tag_header.rs`) |

**Applies to** is a choice when another scope is valid: a data tag's
dialog offers All scenarios, the map it opened on and the loaded map
(`NewTagScope::choices`). A screen or HUD tag's scope is fixed. The check
runs again on the chosen scope before **Create tag**.

The page in front gives the context (`App::new_tag_context`): the folder
and type of the tag it shows, and its package (a package item's own, the
open package document's, else the edit target). A type the scope does not
offer falls back to the scope's start (`ligh`, `wgit`, `nhdt`); a folder
outside the scope's own (`ui\screens\`, `ui\hud\`) does too; a package that
is not local leaves the destination to the edit target.

The path field takes the keyboard with its caret after a prefilled folder
(`NewTagDraft::caret_end`), so the first key starts the name. Until the
path has a name the dialog says what is missing; a complete one is shown as
the tag it creates. `new_tag_path` names each mistake: no name after the
folder, a `..` or `.` part ("Use a relative tag path without “..”"), a
leading `\`, an empty folder, a part starting with a dot or ending with a
dot or space, or a character a file name cannot hold. A diagnosis with an
example gives one of the chosen type (`example_tag_path`:
`ui\screens\new_screen`, `ui\hud\new_hud`, else `my_tags\new_<type>`).

`App::new_tag_ready` checks, as the inputs change and again on **Create
tag**: a local package is chosen, the scope offers the type, then
`App::new_tag_check`'s path, open maps, tag repository and package. A tag
whose data is its imported payload (`bitm`, `snd!`, `ugh!`, `mode`, `hlmt`,
`coll`, `phmo`, `jmad`) is refused by name: import it or make it with an
[asset maker](asset-makers.md). New tag never writes one blank. A refusal
of the inputs keeps the dialog open with the reason and the draft intact,
and **Create tag** stays off until an input changes. A failure of the disk
or the package (`CopyRefusal::Failed`, from the check or the write) is
shown apart from it: the inputs stay, and **Retry** checks again and
writes. **Cancel** writes nothing.

**Create tag** (`App::submit_new_tag`) writes the defaults into the
package and opens the item through `App::go`, as any link to it opens it.
A camera track (`trak`) starts from `globals\default_unit_camera_track`,
its pitch turned to rise ([camera-tracks.md](camera-tracks.md)); without
it, the empty defaults, and the log says so. A tag written that then does
not open stays in its package, and the dialog stays open on it
(`NewTagMade::written`): the tag, its package and source file, why it did
not open, and **Open again**, **Reveal in package** and **Close**.

## Methods

[agent-api-media.md](agent-api/agent-api-media.md#codex-and-new-picture) lists `asset.kinds`, `asset.new`, `asset.new.result`, `asset.new.keep`, `asset.new.open` and `asset.new.close`. The methods keep the `asset.new*` names; what they make is pictures. The page and the methods call the same `App::new_asset_*`. The menu item is `shell.menu {item:"new-asset"}` (labelled New picture...).

## Not verified

The page painted in a windowed Studio, and a real Codex making each kind. Whether 256 and 512 pixels suit every use: a kind's size is a default, `size` overrides it.
