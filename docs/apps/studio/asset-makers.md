# Asset makers: make one like this, make with code

Status: Built (the capability table; pictures and WAV sounds; a windowed run is not verified). Code: `crates/apps/studio/src/asset_maker/`, `src/app/asset_maker.rs`, `src/api/asset_maker.rs`, `src/ui/asset_maker.rs`. Tests: in-source and `src/api/tests/asset_maker_tests.rs`. Switch: `H2_MAKE_GO`.

New in-game assets in the style of existing ones, by two routes. A picture from words alone, with no existing asset to match, is [New picture](new-asset.md). Both run for Halo 1, Halo 2 and Halo 3 assets of the open map.

```mermaid
flowchart LR
  A[bitmap image] -->|measure| T[traits: size, format, mips, palette, stroke, alpha]
  T --> B[brief: cards for Halo 2, traits alone for other games]
  B -->|words only| G[default image source]
  G --> S[sheet: original beside candidates at game size]
  S -->|owner Keep| P[(package bitmap item + provenance)]
  C[Chat] -->|writes| X[generators/name.go]
  X -->|go build| B[binary]
  B -->|sandbox, --describe| Q[sliders]
  B -->|sandbox, run| O[out.png / out.wav]
  O -->|owner Keep| P2[(package item + its recipe folder)]
```

## What each kind is made with (`make.kinds`)

The Make window opens on this table, and `make.kinds` answers it
(`App::make_capabilities`, `src/app/asset_maker.rs`). Each kind has a
Classic maker (by hand or from a file) and an AI maker (a generator from
words). The bitmap leads: both of its makers are built.

| Kind | Classic | AI maker |
|---|---|---|
| Bitmap | Import a PNG (`import.bitmap`), or Make with code (`make.code.*`) | Make one like this (`make.like`), or [New picture](new-asset.md) (`asset.new`) |
| Sound | Import a WAV (`import.sound`), or Make with code (a WAV script) | None: `ai.generate`'s `sfx` kind has no provider. A dialogue line is New line's (`voice.newline.*`) |
| Model | Import a model source (`import.model`: a `model.yaml` and its PNG atlas) | None: `ai.generate`'s `model` kind has no provider |
| Shader | New tag (`shad`), then the shader editor (`shader.set`) | None |
| Material | Block-out materials by role (`blockout.set`) | Material look from the key concept (`concept.generate`, then `look.*`: [concepts.md](concepts.md#material-look)) |
| Effect | New tag (`effe`), then its fields | None |

Each cell's prerequisites are checked when the table is drawn or asked:

| Prerequisite | Checked by | Cells |
|---|---|---|
| A local package to keep into | `App::local_packages` | Bitmap, Sound, Model, Shader, Effect |
| The image source ready | Codex installed and signed in (`codex_link::Status::ready`); any other source counts as ready | Bitmap AI, Material AI |
| The macOS sandbox and the `go` tool | `code::sandbox_available`; for Make with code only, so Import runs without it | Bitmap and Sound Classic |
| An image open in the Image editor | the window's `like`; for Make one like this only, as New picture needs none | Bitmap AI |
| A block-out map open | `blockout.doc()` | Material |
| An accepted key concept | `concepts/chosen.yaml` beside the block-out; for the look only | Material AI |
| New tag offers the group | `assets::new_tag_offers` | Shader, Effect Classic |

A cell's `state` is `ready`, `needs` (with `missing`) or `none` (with why).
`make.kinds` asks Codex for its sign-in when the last answer is a minute
old. The window never blocks on it: as Make opens, and while the last
answer is a minute old, it starts the same read on a thread
(`CodexLink::refresh_if_stale`) and draws from the cache. Where an AI
maker needs Codex and it is not ready, the panel says which:

| Codex | The panel shows | Way on |
|---|---|---|
| No answer yet, or a read running (`CodexLink::checking`) | Checking the Codex sign-in | waits |
| Signed out | Codex is signed out | **Sign in** (`codex login`), **Check again** |
| Signing in | Finish signing in, in your browser | **Check again** |
| Not installed, or the check failed (`Status::problem`) | the failure and its fix | **Check again** (`CodexLink::refresh`) |

**Choice, then preview, then Keep.** Nothing generates until a maker is
chosen and asked: the window shows only the table until a cell is picked
(`App::make_choose`, which refuses a `none` cell), and the chosen maker
runs on its own button (**Make three like it**, **Run**). Keep writes only
what was previewed: `make.like.keep` refuses a set until
`make.like.result` has built its sheet of the original beside the
candidates, and `make.code.keep` takes only a finished run's output with
the exact values shown. Shader and Effect open New tag on their group
([new-asset.md](new-asset.md#new-tag)).

**Image source.** Codex is the default (`imagegen::source_with`).
`H2_IMAGEGEN` picks another (`fake`, `openai`, `claude`); with it unset,
an OpenAI key in the Keychain picks OpenAI. Each AI cell names the source
in use. No AI maker takes a retail picture: a briefed job carries words
and measured numbers only (below).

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
| Show | `make.like.result` builds `sheet.png`: original, then each candidate, at `scale` times game size over a checkerboard. Its `sheet_state` is `pending` until every candidate has finished, then `ready`, or `failed` with `sheet_error`. A failed sheet is not built again until **Retry preview** (`App::make_like_retry_sheet`). |
| Keep | `make.like.keep` (owner's), refused until `make.like.result` has built the sheet: `import.bitmap` of the candidate, plus `<name>.provenance.json` naming the traits, the source and cards (`brief <sha> (index <rev>): cards ...` or `no card: <why>`), the prompt and the generator. |

The original's pixels never reach a generator: the job has no reference, the brief is words and numbers, and the original's PNG and the sheet live under `<data>/reference/make/<set>/`, where a briefed job refuses any file (`ai.disc_upload`). The sheet is for the owner's eyes.

Keep writes what `import.bitmap` writes: one linear ARGB8888 image, no mips. The original's format and mips are in the provenance; a DXT or mipped result is not produced.

## Make with code (`make.code.*`)

The Chat (Rush) writes a Go program (one file); Studio builds it and runs it.

| Method | Does |
|---|---|
| `make.code.ask` | Builds the request: contract, script path (`<package>/generators/<name>.go` with `pack`), the traits and style source of `like`. `send` also pushes it into the Chat session (`rush session send`). The window's button does. |
| `make.code.params` | `gen --describe` in the sandbox: `{output: png\|wav, params: [{name, label, type, min, max, default, options}]}`. Each param is a slider (`float`, `int`), a checkbox (`bool`), a choice or a colour. |
| `make.code.run` | `gen --out DIR --params FILE` with `values` over the defaults, checked against each param. A job; `make.code.result` has the preview (`out.png` or `out.wav`), the log, the error kind. |
| `make.code.keep` | Owner's. Imports the output as a bitmap or sound item, and puts the script (`<name>.go`), `<name>.params.json` and `<name>.generator.json` (script SHA-256, params, output) in the asset's own recipe folder (below). Refused when the script changed since the run: run it again. |

**The recipe folder.** Each kept asset's recipe is
`<package>/generators/<source file without extension>/`
(`app::asset_maker::recipe_dir`): `generators/bitmaps/rust/` for
`bitmaps/rust.png`. A package never has two items with one source file
(`new_asset::package_room`), so two assets kept from one script under
different tags never share files. A folder already there (a recipe left
by a removed item) is refused unless `replace` is given; the window shows
the folder before Keep and asks for **Replace that recipe**.
`keep_staged` writes the recipe to a staging folder beside it, runs the
import, and only then moves the staging folder into place: a refused or
failed import leaves the old folder and its files as they were.

Contract: one Go file (`package main`, standard library only: no cgo, no modules, no network), same params give the same bytes, output `out.png` (RGBA) or `out.wav` (16-bit PCM). Any other extension is refused. Rust or WGSL generators are not run.

**The build.** `code::build` runs `go build -trimpath` (cgo off, `GO111MODULE=off`, `GOPROXY=off`, `GOTOOLCHAIN=local`, environment cleared) on the file into `<out>/.tmp/gen` before the sandbox: compiling runs none of the generator's code. The compiled packages are shared in `<caches>/asset-maker/go-build`, so only the first build compiles the standard library (180 seconds allowed). A compile error is `failed` with the compiler's output as the log; no `go` is `no_toolchain`.

**The sandbox.** `code::run_script` starts the built binary under `/usr/bin/sandbox-exec` with a profile (`code::profile`): everything readable, `file-write*` denied except the run's output directory and `/dev/null`, `network*` denied. The environment is cleared (`HOME` and `TMPDIR` are inside the output directory), 60 seconds, 64 MiB output. Without `sandbox-exec` (not macOS) nothing runs: `sandbox_unavailable`, no unsandboxed fallback.

**Re-run on edit.** The Make window calls `App::make_code_tick` each frame: when the newest run's script file changed it runs again with the values that still fit. A drag updates the draft until release. Changes made during a run collect into one next run. Keep requires output matching the draft, the name the run was given and the script as it ran (`make.code.result`'s `script_current`): the window hides Keep and says which changed.

The window clears parameter overrides when the script path changes.
History holds up to 16 runs. Each running script keeps its directory
until it finishes. With all slots running, a new request returns `busy`.

## The window

| Part | Does |
|---|---|
| What each kind is made with | the table above; a row is a choice, a `none` row is off with why in its tooltip, and a route with an unmet need says **not ready** before it is chosen (its tooltip lists each need). It folds away once a maker is chosen |
| The chosen maker | what it still needs, the image source it uses, then its panel, which ends in a control that does the work or opens where it is done: Bitmap by AI maker, **Make three like it**; Bitmap or Sound by Classic, **Import PNG…** or **Import WAV…** (`App::make_import`, into the window's package and tag), then Make with code; Model by Classic, **Choose model source…**; Material by Classic, **Open block-out materials** (block-out on, a brush picked so its bench shows Material by face role); Material by AI maker, **Open concepts** (the Review panel on the newest concept board); Shader or Effect by Classic, **New shader tag** or **New effect tag**. The methods a route runs are under **Technical help**, folded |
| Make one like this | the image open in the Image editor, optional words, three candidates |
| Make with code | the script's name and path, **Ask the Chat to write it** and **Run**; both are off until the name and path will do |
| From the Image editor | its **Make one like this** and **Make with code** buttons open the window with Bitmap by AI maker or Bitmap by Classic chosen (`App::make_choose`, `ui/image_gen.rs`), skipping the table |
| Destination | Choose a local package or create one [inline](new-asset.md#the-window), then enter a tag path. Both routes share this destination. Only **Keep** writes the asset. |
| Candidates | the newest set made like the image the window is on (`App::make_like_latest`), never another image's; the comparison sheet pending, **Open comparison** once ready, or its failure with **Retry preview**; then **Keep** on each finished candidate, off until the sheet is ready. The window's Keep refuses a set made like another image (`App::make_like_keep_for`) |
| Script output | the newest run of the script in the field (`App::make_code_latest`) and the kind it makes. Keep is offered only to the maker of that kind: a WAV script under Bitmap says to choose Sound (`App::make_code_keep_as` refuses the mismatch) |
| Keep | what it writes (tag and source file, and for a script its recipe folder) or why it cannot (`check_target`, [new-asset.md](new-asset.md#how-it-works)). Choosing another maker clears the draft values and the last line (`App::make_choose`) |

## Who may Keep

`make.like.keep` and `make.code.keep` are in `scope::OWNER_ONLY`: the Chat's socket refuses them. The Chat stages candidates and runs, reports the sheet and the run's output, and stops.

## Evidence

| Check | Source |
|---|---|
| **Test**. Traits of a bar, an opaque picture. | `asset_maker::traits::tests` |
| **Test**. Params, ranges, profile, WAV info; a sandboxed script writes only its output; failures say why. | `asset_maker::code::tests` |
| **Test**. No reference and no pixels sent; sheet size; reference-data path; Halo 3 takes no card; Keep and provenance; busy and bad params; ask carries the contract; script run, edit seen, a stale run refused, Keep into the asset's own recipe folder, a second asset beside it, a leftover recipe refused until replaced. | `api/tests/asset_maker_tests.rs` |
| **Test**. Each asset has its own recipe folder; the recipe and the import are kept together or not at all. | `app::asset_maker::tests` |
| **Test**. Every kind has both routes, the bitmap first; only built makers are ready; a partial need does not block. | `app::asset_maker::tests` |
| **Test**. `make.kinds` states, sources and refusals, and it makes nothing; no maker chosen, none refused; Keep waits for the preview; a failed sheet waits for Retry preview; the window keeps only the set made like its image, and a Sound maker no bitmap; a Classic maker imports its file. | `api/tests/asset_maker_tests.rs` |

## Not verified

The Make window painting and clicks in a windowed Studio, a real Codex run, and the Chat answering a sent request. The window shows paths and an Open button for the sheet, not the picture inline.

## Related

[Generating images](agent-api/agent-api-media.md#generating-images), [Asset makers (API)](agent-api/agent-api-media.md#asset-makers), [Visual bible](visual-bible.md), [Studio Chat](studio-chat.md).
