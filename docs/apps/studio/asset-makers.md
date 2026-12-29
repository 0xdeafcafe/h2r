# Asset makers: make one like this, make with code

Status: Built (the capability table; pictures and WAV sounds; a windowed run is not verified). Code: `crates/apps/studio/src/asset_maker/`, `src/app/asset_maker.rs`, `src/api/asset_maker.rs`, `src/ui/screens/maker/`. Tests: in-source, `src/ui/screens/maker/tests.rs` and `src/api/tests/asset_maker_tests.rs`. Switch: `H2_MAKE_GO`.

Make starts pictures, sounds, voice lines, models, levels, tags and game types. It also generates pictures and material maps from references, or runs a script that makes a picture or sound.

```mermaid
flowchart LR
  A[bitmap image] -->|measure| T[traits: size, format, mips, palette, stroke, alpha]
  T --> B[brief: cards for Halo 2, traits alone for other games]
  B -->|words only| G[default image source]
  G --> S[sheet: original beside candidates at game size]
  S -->|owner Keep| P[(package bitmap item + provenance)]
  C[The assistant] -->|writes| X[generators/name.go]
  X -->|go build| B[binary]
  B -->|sandbox, --describe| Q[sliders]
  B -->|sandbox, run| O[out.png / out.wav]
  O -->|owner Keep| P2[(package item + its recipe folder)]
```

## What each kind is made with (`make.kinds`)

The toolbar's New arrow and the Library's New menu share the **File > New**
choices. The main New button and Cmd+N open the [New dialog](editor-scenario.md#new-maps). `make.kinds`
answers the same as a table (`App::make_capabilities`,
`src/app/asset_maker.rs`): each kind has a Classic maker (by hand or from a
file) and an AI maker (a generator from words). The bitmap leads: both of its
makers are built.

| File > New | Does |
|---|---|
| New picture... | Picture in New. Continue opens [New picture](new-asset.md) |
| New picture from references... | Opens [Make](#the-make-page) with no picture picked |
| New picture like another... | [The Make page](#the-make-page), on **Like another** |
| New picture or sound from code... | the Make page, on **From code** |
| New material | An empty [Material](design/material.md) |
| New sound... | Sound in New. Make opens an empty [mix](design/sound.md) |
| New sound from a file..., New model from a file... | a file dialog, then `App::make_import` into the package saves go to, under the file's name |
| New effect..., New tag... | [New tag](new-asset.md#new-tag), on `effe` or on what is picked |

**Tools > Materials** needs an open level. **Block-out materials** shows the
picked brush's materials by face role. **Material look from a concept** opens
History on the newest concept board.

| Kind | Classic | AI maker |
|---|---|---|
| Bitmap | Import a PNG (`import.bitmap`), or Make with code (`make.code.*`) | Make with references (`make.picture.*`), Make one like this (`make.like`) or [New picture](new-asset.md) (`asset.new`) |
| Sound | Import a WAV (`import.sound`), or Make with code (a WAV script) | None: `ai.generate`'s `sfx` kind has no provider. A dialogue line is New line's (`voice.newline.*`) |
| Model | Import a model source (`import.model`: a `model.yaml` and its PNG atlas) | None: `ai.generate`'s `model` kind has no provider |
| Shader | New tag (`shad`), then the shader editor (`shader.set`) | None |
| Material | Block-out materials by role (`blockout.set`) | Make matching maps (`make.picture.*`) or [material look](concepts.md#material-look) from a key concept |
| Effect | New tag (`effe`), then its fields | None |

Each cell's prerequisites are checked when it is asked:

| Prerequisite | Checked by | Cells |
|---|---|---|
| A local package to keep into | `App::local_packages` | Bitmap, Sound, Model, Shader, Effect |
| The image source ready | Codex installed and signed in (`codex_link::Status::ready`); any other source counts as ready | Bitmap AI, Material AI |
| The sandbox (macOS and Windows have one) and the `go` tool | `code::sandbox_available`; for Make with code only, so Import runs without it | Bitmap and Sound Classic |
| A picture of the level that was opened | `App::maker_like`; for Make one like this only, as New picture needs none | Bitmap AI |
| A block-out map open | `blockout.doc()` | Material |
| An accepted key concept | `concepts/chosen.yaml` beside the block-out; for the look only | Material AI |
| New tag offers the group | `assets::new_tag_offers` | Shader, Effect Classic |

A cell's `state` is `ready`, `needs` (with `missing`) or `none` (with why).
`make.kinds` asks Codex for its sign-in when the last answer is a minute
old. The Make page never blocks on it: while the last answer is a minute old
it starts the same read on a thread (`CodexLink::refresh_if_stale`) and draws
from the cache. While Codex makes the pictures and is not ready, **Make three**
is off with why, and the page says it over the pictures:

| Codex | The page shows | Way on |
|---|---|---|
| No answer yet, or a read running (`CodexLink::checking`) | Checking the Codex sign-in | waits |
| Signed out | Codex is signed out | **Sign in** (`codex login`), **Check again** |
| Signing in | Finish signing in, in your browser | **Check again** |
| Not installed, or the check failed (`Status::problem`) | the failure and its fix | **Check again** (`CodexLink::refresh`) |

**Ask, then preview, then Keep.** A row of File > New generates nothing: a
maker runs on its own button (**Make three**, **Run it**). Keep writes only
what was previewed: `make.like.keep` refuses a set until
`make.like.result` has built its sheet of the original beside the
candidates, and `make.code.keep` takes only a finished run's output with
the exact values shown.

**Image source.** Codex is the default (`imagegen::source_with`).
`H2_IMAGEGEN` picks another source (`fake`, `openai`, `claude`). Make
shows the source, the plan or key it comes out of, the request count and the estimated cost if available.
The browser explains when a source requires the desktop app.

## Traits

`asset_maker::traits::measure` reads the source dimensions, pixel format,
mip levels and alpha. The generator receives a description of the
measured features. Keep records the source and result in the package.

## Make one like this (`make.like`)

| Step | What happens |
|---|---|
| Measure | `asset_maker::traits::measure` reads the image's exported PNG: size, format, mips, share transparent, up to five palette colours, median stroke width, coverage. |
| Brief | Halo 2: `reference.brief` for an image, approved cards only (`api::reference::image_brief`). Another game: no card unless `cards` names some, because the bible's cards are Halo 2's; the set's `source` says `traits` and why. A cut that fails is said in `source.note`, never silent. |
| Prompt | The brief's text (if any), the style-source line, the traits as sentences, then the caller's `notes` (`asset_maker::like_prompt`). |
| Generate | `n` (1 to 4, default 3) `image.generate`-style jobs at the original's size with **no references** and the brief stamp in their provenance. The source is the image source in use (Codex by default, `H2_IMAGEGEN`). |
| Show | `make.like.result` builds `sheet.png`: original, then each candidate, at `scale` times game size over a checkerboard. Its `sheet_state` is `pending` until every candidate has finished, then `ready`, or `failed` with `sheet_error`. A failed sheet is not built again until **Compare again** (`App::make_like_retry_sheet`). |
| Keep | `make.like.keep` (owner's), refused until `make.like.result` has built the sheet: `import.bitmap` of the candidate, plus `<name>.provenance.json` naming the traits, the source and cards (`brief <sha> (index <rev>): cards ...` or `no card: <why>`), the prompt and the generator. |

`make.like` is the words-and-measurements route. Its comparison sheet
stays in Studio. To send a selected picture as well, choose it in the
Make page and press **Make** in the window.

Keep writes what `import.bitmap` writes: a picture kept the usual way ([picture.md](design/picture.md#how-it-is-kept)), compressed with its mips where its size allows, bumps as the game keeps them. The original's format and mips are in the provenance; `pixels.keep` gives the new one others.

## Make with code (`make.code.*`)

The assistant (Rush) writes a Go program (one file); Studio builds it and runs it.

| Method | Does |
|---|---|
| `make.code.ask` | Builds the request: contract, script path (`<package>/generators/<name>.go` with `pack`), the traits and style source of `like`. `send` also sends it to the assistant. The page's **Have the assistant write it** puts the same request to Chat. |
| `make.code.params` | `gen --describe` in the sandbox: `{output: png\|wav, params: [{name, label, type, min, max, default, options}]}`. Each param is a slider (`float`, `int`), a checkbox (`bool`), a choice or a colour. |
| `make.code.run` | `gen --out DIR --params FILE` with `values` over the defaults, checked against each param. A job; `make.code.result` has the preview (`out.png` or `out.wav`), the log, the error kind. |
| `make.code.keep` | Owner's. Imports the output as a bitmap or sound item, and puts the script (`<name>.go`), `<name>.params.json` and `<name>.generator.json` (script SHA-256, params, output) in the asset's own recipe folder (below). Refused when the script changed since the run: run it again. |

**The recipe folder.** Each kept asset's recipe is
`<package>/generators/<source file without extension>/`
(`app::asset_maker::recipe_dir`): `generators/bitmaps/rust/` for
`bitmaps/rust.png`. A package never has two items with one source file
(`new_asset::package_room`), so two assets kept from one script under
different tags never share files. A folder already there (a recipe left
by a removed item) is refused unless `replace` is given; the page shows
the folder before Keep and asks for **Replace that recipe**.
`keep_staged` writes the recipe to a staging folder beside it, runs the
import, and only then moves the staging folder into place: a refused or
failed import leaves the old folder and its files as they were.

Contract: one Go file (`package main`, standard library only: no cgo, no modules, no network), same params give the same bytes, output `out.png` (RGBA) or `out.wav` (16-bit PCM). Any other extension is refused. Rust or WGSL generators are not run.

**The build.** `code::build` runs `go build -trimpath` (cgo off, `GO111MODULE=off`, `GOPROXY=off`, `GOTOOLCHAIN=local`, environment cleared) on the file into `<out>/.tmp/gen` before the sandbox: compiling runs none of the generator's code. The compiled packages are shared in `<caches>/asset-maker/go-build`, so only the first build compiles the standard library (180 seconds allowed). A compile error is `failed` with the compiler's output as the log; no `go` is `no_toolchain`.

**The sandbox.** `code::run_script` starts the built binary under `/usr/bin/sandbox-exec` with a profile (`code::profile`): everything readable, `file-write*` denied except the run's output directory and `/dev/null`, `network*` denied. The environment is cleared (`HOME` and `TMPDIR` are inside the output directory), 60 seconds, 64 MiB output. On Windows it runs in an AppContainer with no capability, inside a job (`asset_maker/app_container.rs`): it reads Windows and the installed programs, none of the user's files, writes to a low-integrity folder made for the run, has no network, starts no program, and holds 2 GiB at most. The launcher passes `LOCALAPPDATA` so Windows can find the AppContainer profile and redirect it for the child. Its `out.png` or `out.wav` is copied from the run folder to the output directory, and the folder goes. Elsewhere, and where a step of the sandbox fails, nothing runs: `sandbox_unavailable` or `failed`, no unsandboxed fallback.

**Re-run on edit.** Studio calls `App::make_code_tick` each frame: when the newest run's script file changed it runs again with the values that still fit. A drag updates the draft until release. Changes made during a run collect into one next run. Keep requires output matching the draft, the name the run was given and the script as it ran (`make.code.result`'s `script_current`): Keep is off and says which changed.

The page clears parameter overrides when the script path changes.
The list of runs holds up to 16 runs. Each running script keeps its directory
until it finishes. With all slots running, a new request returns `busy`.

## The Make page

Search the left pane by kind or input. A selection shows how to begin.
Sound takes tracks, PCM WAV or code. A voice line needs a voice and text.
A model needs its model.yaml and PNG atlas. A level starts with a starter
or a mesh, a tag with a type, path and package, and a game type with a
blank script or a starter. Recent returns to an open document.

For a picture, **From a file** shows the file before it writes anything.
Choose or drop a picture. Zoom, fit and switch between Colour and Alpha.
Properties shows the source file, size, format and transparency, and checks the name, use and destination. **Keep and open** checks
again, writes the previewed pixels and opens Picture. A marked file from
the disc is refused. For an existing local destination, the shelf title
shows **Pictures in** followed by the package name. Each thumbnail shows
the picture's name, use and size.
Open a picture there or use its size and type for a blank. **Open package**
at the right of the shelf leaves the draft in Make. **Blank** goes to [New picture](new-asset.md),
where a game picture can supply dimensions without supplying its pixels.
Browser Studio has the same file preview in New picture.

**New picture from references...** opens Picture AI in Make without a pick. On a
picture or material, **Make a new one based on this...** sets the
source and **Update this one...** also sets the destination. The same
commands appear in the Library and command pane.

### Picture AI

The **Start** menu keeps the other ways to begin beside the preview.
Describe the change in the single prompt under **What do you want?**. Choose the program just below **Make**. Drop pictures on the
reference strip, paste them or use **Drop pictures here, or pick** to choose a file, an open picture
or a Library tag. Open a square to choose **Style**, **Shape**, **Colours**
or **Words and measurements only**. The menu also undoes reference changes.

Picking a disc picture in the window and pressing **Make** sends that
picture to the selected program. There is no confirmation dialog. A
reference supplied by a command, file drop through the API or another
`make.picture.*` call needs the person's own pick before Make can send
protected pixels. An agent can request measurements. An attempt to send
protected pixels over the API returns `ai.disc_upload`. Local upscale
packs cannot be references. Claude uses words and measurements only.

For a picture worn by a model in the open level, drag to turn it and
click to outline a part. The arrow beside **Changes** lists the parts.
Escape clears the selection. The mask follows connected pieces on the
texture. Mirrored faces that share pixels change together. **Flat picture**
shows the same selection without the model. Pictures with no model, atlas
rectangles and package-only pictures use this view.

**Make** or Cmd+Enter starts one background job. **Stop** is on the
picture. You can edit the next request or go elsewhere while it runs.
A dot on the tab marks finished pictures. Studio asks for a two-by-two
sheet, fits each quarter to the target and applies any part mask locally.
The strip along the bottom shows **Before** and the alternatives on the same model when
one is available. Left and Right change the selection. Hold Space to see
the original. **More like this** adds the chosen result to the next
request. Only **Make again** starts another job.

**Keep** or K writes the selected result as one change in History.
For a new picture the arrow above Make reveals the name and destination.
**This level only** limits the change to the open level. New level resources
appear on its next build and load. A material uses one coordinated set
of maps in place of alternatives. Repeating slots use matching edges.
Pictures keep the original format, usage and mip count supplied by the
slot. The preview leaves the open Picture document and its camera alone.

`ui/screens/maker/references.rs` draws the request. Its `picker` and
`stage` modules draw the references and preview. `app/bitmap_preview/maker.rs`
reads the model and mask. `app/asset_maker/picture_references.rs` owns the
job and its results.

The receipt beside a kept picture records the references, generator,
and when and to which account disc pictures were sent. The picture's
details and the package's sharing check say when the package contains
art made from a Halo picture. The note does not stop sharing.

### Like another and From code

**From words** and **References** open the same Picture AI draft in Make, with
the prompt or reference picker focused. **Like another**
and **From code** show their own controls in Properties.

| Part | Like another | From code |
|---|---|---|
| Middle | the game's own picture and the three made like it (`App::make_like_latest`, never another image's). Under each, how long it has taken with **Stop**, or why it failed with **Try again**. With no picture picked, **Pick a picture** | what the newest run of the script drew (`App::make_code_latest`), or its sound with **Hear it**, or why it made nothing |
| Bar | **Make three**, **Open the comparison**, **Compare again** (on when the comparison failed) | **Run it**, **Open what it made**, **Have the assistant write it** |
| Properties | **Like** (the picture that was last worked on, until another is picked or dropped on it), **What it shows** | **Name**, **What it makes**, **Script**, and a control for each value the script takes |
| Kept in, Tag | the package saves go to and a tag beside the original's, until others are given | the same package, and `bitmaps\<name>` or `sound\<name>` |
| Keep it | off with why until the picked one is made and compared; then what it adds | off with why until the run matches what is shown; then what it adds, its recipe folder, and **Replace that recipe** where one is there |

Keep refuses a set made like another image (`App::make_like_keep_for`), and a script's sound as a picture (`App::make_code_keep_as`). Changing the maker clears the tag and the last answer (`App::make_show`).

| Key | Does |
|---|---|
| Up, Down, Return | Pick a kind in the search results |
| 1, 2, 3 | Return to a Picture AI draft or Like another, open From code, preview a file |
| Cmd+Enter | Makes the three, or runs the script |
| Left, Right | Picks one of the three |
| K | Keeps the selected result or saves and opens the file preview |
| O | Opens the comparison, or what the script made |
| R | Compares again, or has the assistant write the script |

## Who may Keep

`make.like.keep` and `make.code.keep` are in `scope::OWNER_ONLY`: the assistant's socket refuses them. The assistant stages candidates and runs, reports the sheet and the run's output, and stops.

## Evidence

| Check | Source |
|---|---|
| **Test**. Traits of a bar, an opaque picture. | `asset_maker::traits::tests` |
| **Test**. Params, ranges, profile, WAV info; a sandboxed script writes only its output; failures say why. | `asset_maker::code::tests` |
| **Test**. No reference and no pixels sent; sheet size; reference-data path; Halo 3 takes no card; Keep and provenance; busy and bad params; ask carries the contract; script run, edit seen, a stale run refused, Keep into the asset's own recipe folder, a second asset beside it, a leftover recipe refused until replaced. | `api/tests/asset_maker_tests.rs` |
| **Test**. Each asset has its own recipe folder; the recipe and the import are kept together or not at all. | `app::asset_maker::tests` |
| **Test**. Every kind has both routes, the bitmap first; only built makers are ready; a partial need does not block. | `app::asset_maker::tests` |
| **Test**. `make.kinds` states, sources and refusals, and it makes nothing; New opens the page on its maker and makes nothing; Keep waits for the preview; a failed sheet waits for Compare again; the page keeps only the set made like its image, and no picture as a sound; a kind made from a file is imported. | `api/tests/asset_maker_tests.rs` |
| **Test**. The page's keys; three made, one picked and kept with the keys; a script needs a name and a place; the Library's New lists every row of File > New. | `ui/screens/maker/tests.rs` |

## Not verified

The Make page painting and clicks in a windowed Studio, a real Codex run, and the assistant answering a sent request. The comparison opens in its own app; the page shows the pictures themselves.

## Related

[Generating images](agent-api/agent-api-media.md#generating-images), [Asset makers (API)](agent-api/agent-api-media.md#asset-makers), [Visual bible](visual-bible.md), [The assistant](assistant.md).
