# Asset makers: make one like this, make with code

Status: Built (pictures and WAV sounds; a windowed run is not verified). Code: `crates/apps/studio/src/asset_maker/`, `src/app/asset_maker.rs`, `src/api/asset_maker.rs`, `src/ui/asset_maker.rs`. Tests: in-source and `src/api/tests/asset_maker_tests.rs`. Switch: `H2_MAKE_GO`.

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
  O -->|owner Keep| P2[(package item + script + params)]
```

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
| Show | `make.like.result` builds `sheet.png`: original, then each candidate, at `scale` times game size over a checkerboard. |
| Keep | `make.like.keep` (owner's): `import.bitmap` of the candidate, plus `<name>.provenance.json` naming the traits, the source and cards (`brief <sha> (index <rev>): cards ...` or `no card: <why>`), the prompt and the generator. |

The original's pixels never reach a generator: the job has no reference, the brief is words and numbers, and the original's PNG and the sheet live under `<data>/reference/make/<set>/`, where a briefed job refuses any file (`ai.disc_upload`). The sheet is for the owner's eyes.

Keep writes what `import.bitmap` writes: one linear ARGB8888 image, no mips. The original's format and mips are in the provenance; a DXT or mipped result is not produced.

## Make with code (`make.code.*`)

The Chat (Rush) writes a Go program (one file); Studio builds it and runs it.

| Method | Does |
|---|---|
| `make.code.ask` | Builds the request: contract, script path (`<package>/generators/<name>.go` with `pack`), the traits and style source of `like`. `send` also pushes it into the Chat session (`rush session send`). The window's button does. |
| `make.code.params` | `gen --describe` in the sandbox: `{output: png\|wav, params: [{name, label, type, min, max, default, options}]}`. Each param is a slider (`float`, `int`), a checkbox (`bool`), a choice or a colour. |
| `make.code.run` | `gen --out DIR --params FILE` with `values` over the defaults, checked against each param. A job; `make.code.result` has the preview (`out.png` or `out.wav`), the log, the error kind. |
| `make.code.keep` | Owner's. Copies the script to `<package>/generators/<name>.go`, writes `<name>.params.json` and `<name>.generator.json` (script SHA-256, params, output), and imports the output as a bitmap or sound item. |

Contract: one Go file (`package main`, standard library only: no cgo, no modules, no network), same params give the same bytes, output `out.png` (RGBA) or `out.wav` (16-bit PCM). Any other extension is refused. Rust or WGSL generators are not run.

**The build.** `code::build` runs `go build -trimpath` (cgo off, `GO111MODULE=off`, `GOPROXY=off`, `GOTOOLCHAIN=local`, environment cleared) on the file into `<out>/.tmp/gen` before the sandbox: compiling runs none of the generator's code. The compiled packages are shared in `<caches>/asset-maker/go-build`, so only the first build compiles the standard library (180 seconds allowed). A compile error is `failed` with the compiler's output as the log; no `go` is `no_toolchain`.

**The sandbox.** `code::run_script` starts the built binary under `/usr/bin/sandbox-exec` with a profile (`code::profile`): everything readable, `file-write*` denied except the run's output directory and `/dev/null`, `network*` denied. The environment is cleared (`HOME` and `TMPDIR` are inside the output directory), 60 seconds, 64 MiB output. Without `sandbox-exec` (not macOS) nothing runs: `sandbox_unavailable`, no unsandboxed fallback.

**Re-run on edit.** The Make window calls `App::make_code_tick` each frame: when the newest run's script file changed it runs again with the values that still fit. A drag updates the draft until release. Changes made during a run collect into one next run. Keep requires output matching the draft.

The window clears parameter overrides when the script path changes.
History holds up to 16 runs. Each running script keeps its directory
until it finishes. With all slots running, a new request returns `busy`.

## The window

| Part | Does |
|---|---|
| Make one like this | the image open in the Image editor, optional words, three candidates |
| Make with code | the script's name and path, **Ask the Chat to write it** and **Run**; both are off until the name and path will do |
| Destination | Choose a local package or create one [inline](new-asset.md#the-window), then enter a tag path. Both routes share this destination. Only **Keep** writes the asset. |
| Candidates, Script output | what Keep writes (tag and source file) or why it cannot (`check_target`, [new-asset.md](new-asset.md#how-it-works)), then **Keep** |

## Who may Keep

`make.like.keep` and `make.code.keep` are in `scope::OWNER_ONLY`: the Chat's socket refuses them. The Chat stages candidates and runs, reports the sheet and the run's output, and stops.

## Evidence

| Check | Source |
|---|---|
| **Test**. Traits of a bar, an opaque picture. | `asset_maker::traits::tests` |
| **Test**. Params, ranges, profile, WAV info; a sandboxed script writes only its output; failures say why. | `asset_maker::code::tests` |
| **Test**. No reference and no pixels sent; sheet size; reference-data path; Halo 3 takes no card; Keep and provenance; busy and bad params; ask carries the contract; script run, edit seen, Keep. | `api/tests/asset_maker_tests.rs` |

## Not verified

The Make window painting and clicks in a windowed Studio, a real Codex run, and the Chat answering a sent request. The window shows paths and an Open button for the sheet, not the picture inline.

## Related

[Generating images](agent-api/agent-api-media.md#generating-images), [Asset makers (API)](agent-api/agent-api-media.md#asset-makers), [Visual bible](visual-bible.md), [Studio Chat](studio-chat.md).
