# New picture: one entry for making a picture

Status: Built, in the desktop window and in the browser, which has no maker of pictures. Code: `crates/apps/studio/src/ui/screens/picture/start.rs` (`NewPicture`), `src/app/own_picture.rs`, `src/app/new_asset.rs`, `src/app/new_asset/form.rs`, `src/api/new_asset.rs`. Tests: `ui::screens::picture`, `app::own_picture`, `src/api/tests/new_asset_tests.rs`. Switch: none.

```mermaid
flowchart LR
  E[New > Picture > Continue] --> K[name, use, size, package]
  K --> P[Paint it]
  K --> G[Start from one in the game: its size and use]
  K --> F[Bring one in: a file]
  K --> M[Have one made: words]
  F --> Q[Preview] --> R[Keep and open] --> D
  P & G & M --> D[(the package's own picture, open to paint)]
  M --> V[Make: four to choose from]
```

| Kind | Size | Background | Tag folder |
|---|---|---|---|
| `texture` | 512 x 512 | opaque, tiles | `textures\` |
| `icon` | 256 x 256 | clear | `ui\icons\` |
| `decal` | 512 x 512 | clear | `decals\` |
| `sprite` | 256 x 256 | clear | `effects\sprites\` |

New picture makes textures for models. For the mesh, use [Build it with AI](../../tools/mesh-recipe/recipe.md) on the Model step or bring in a model with `import.model`. The `not_made` entry in `asset.kinds` points to both routes.

## The page

The `new-asset` [tool page](frame.md#tool-pages) opens with the Library on the left
and Properties on the right. Wrap becomes available once the picture opens.

| Part | Does |
|---|---|
| Paint it | an empty picture of the size, open on [Picture](design/picture.md) |
| Start from one in the game | the size and the use of a picture you pick. None of its pixels go into the package |
| Bring one in | Choose or drop a file to preview it at its own size. Inspect colour and alpha, then use **Keep and open** (K) to write the checked name and destination. **Back** leaves the preview without saving |
| Have one made | what it is, in words, and an art brief. The picture opens at **Make**, with the words in it |
| Name, Used as, Kept in | the tag's name and folder, what it is for (texture, icon, decal, sprite) and a local package or a new one. What is wrong with one stands under it, and the ways are off until it is put right |
| Picture | its size, and what it is kept as: its kind, its smaller copies and the most it takes |
| Made for you | what `asset.new` made and nobody has kept: a press keeps it and opens it |

`asset.new.open` shows the page with **Have one made** and its fields filled;
`asset.new.close` closes it, and a picture being made goes on.

## How it works

| Step | Code |
|---|---|
| Ask | `App::new_asset_start`: the kind's preface, then the user's words, as an ordinary image job (`app::image_gen`) made to a size with no slot and no reference. `brief` (a `reference.brief` sha256) opens the prompt and goes in the provenance, as for `image.generate` |
| Check Codex first | When the source is Codex, a missing or signed-out CLI is refused with the fix before a job starts ([codex-link.md](codex-link.md)) |
| Preview | `App::new_asset_report`: state, the fitted PNG's path and size, or why it failed and what to do. The page lists it under **Made for you** |
| Check | `check_target`: the tag path, the package, an item that adds the tag and a source file already there, writing nothing. `asset.new.result` reports it as `conflict` |
| Keep | `App::new_asset_keep`: `import.bitmap` of the fitted picture into a local package (`<folder>\<name>` unless `tag`), then `<name>.provenance.json` beside the item's source: prompt, prompt as sent and as revised, generator, brief |

The name is the first four words of the prompt (lowercase, `_`), or the one given. The package is the one given, else the edit target; `asset.new.keep` without `package` keeps into that package, else the edit target as it is then.

**Saves to** in New tag (`src/ui/destination.rs`) starts with the draft’s
local package or the active edit target. Choose a package in the drop-down
or search a long list. If the chosen package disappears, Studio asks for a
destination again and keeps the draft.

**New package…** inside the drop-down offers an unused name. **Make**
creates an empty package and selects it for this draft. The workspace edit
target stays unchanged. **Create tag** writes the tag in a separate step.

## Rules

| Rule | Detail |
|---|---|
| References | Have one made takes words and an art brief. **New picture from references...** opens [Make](asset-makers.md#the-make-page). Agents never send disc pictures by themselves. A person who picks one in Studio can send it by pressing Make. |
| Owner's Keep | `asset.new.keep` is `scope::OWNER_ONLY`. The assistant makes and previews; the owner keeps |
| Storage | As `import.bitmap` writes: compressed with its mips, or whole at one size for an icon ([picture.md](design/picture.md#how-it-is-kept)). A new tag is a Shape change: a game takes it by a build and a load |
| One at a time | One image job runs at a time; a second `asset.new` while one runs is refused until it finishes |
| Other sources | With `H2_IMAGEGEN=fake` or `openai` the same page and methods run on that source; the Codex checks are skipped |

## New tag

Every entry point opens one New tag flow (`App::open_new_tag`,
`src/app/assets/creation.rs`; the dialog is `src/ui/new_tag.rs`):

| Entry point | Scope | Prefill |
|---|---|---|
| File > New > New tag... or New > Tag | All levels | the page in front, with any draft kept while switching kinds |
| Library, **New tag** | All levels, or the open map | the selected tag's folder and type, else the type a `bipd:` search names |
| Viewport **More > New level tag…** and its key | the open map | the page in front |
| UI screens **New screen tag…** | Main menu | the page in front |
| HUD **New HUD tag…** | the HUD's map | the page in front |
| `shell.dialog {id:"new-tag"}` | All levels | the page in front |
| Tag header **More > New tag…** | the link's own scope: All levels for a tag that reaches every map, the map for a level's tag (`frame::Scope`), never the loaded map's alone | the link's folder and type (`ui/frame/tag_header.rs`) |

**Applies to** is a choice when another scope is valid: a data tag's
dialog offers All levels, the map it opened on and the loaded map
(`NewTagScope::choices`). A screen or HUD tag's scope is fixed. The check
runs again on the chosen scope before **Create tag**.

The page in front gives the context (`App::new_tag_context`): the folder
and type of the tag it shows, and its package (a package item's own, the
open package document's, else the edit target). A type the scope does not
offer falls back to the scope's start (`ligh`, `wgit`, `nhdt`); a folder
outside the scope's own (`ui\screens\`, `ui\hud\`) does too; a package that
is not local leaves the destination to the edit target.

The path field takes the keyboard with its caret after a prefilled folder
(`NewTagDraft::caret_end`), so the first key starts the name. Without a folder,
Studio selects a suggested path for the tag type. The footer explains a
disabled **Create tag**. Inline validation starts on leaving the field or
trying to submit. `new_tag_path` names each mistake, including no name after the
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
and **Create tag** stays off until an input changes. **Create tag** repeats
a failed disk or package check. If that attempt
fails, the dialog keeps the inputs and offers **Retry**. **Cancel** leaves
the tag unwritten.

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
