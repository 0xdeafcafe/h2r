# The editor's agent API: images, checks and voices

Status: Built. Code: `crates/apps/studio/src/api`, `crates/apps/studio-proto/src`. Tests: in-source unit tests.
Switch: `H2_STUDIO` (the socket path).

Image generation, reviews, content checks, the announcer and voice methods. The index is [agent-api.md](agent-api.md).

## Generating images

`image.generate` makes a picture for an image of a bitmap from a prompt
and reference pictures, and the `image.*` calls after it put the
picture into the image through the Textures tool's own edits
(`crates/apps/studio/src/api/image_gen.rs`, `src/app/image_gen.rs`,
`src/imagegen.rs`). **Make** on the Picture screen does the same
([picture.md](../design/picture.md)). A generation
takes a minute or more, so it runs as a job: `image.generate` answers at
once with `{id, state: "running", generator, slot}` (`slot` is
`{bitmap, image}` or null) and `image.result {id?}`
reads the job (the newest without `id`).

Studio runs one request at a time. A variation request can start several
jobs together. The last sixteen jobs are kept.

`image.generate`'s params:

- `prompt`: what the picture is.
- `references`: a list of PNG paths picked by the user. Disc pictures,
  including marked copies and `{bitmap, image?}` references from the
  disc map, and pictures of unknown origin return `ai.disc_upload`.
  The [Make page](#pictures-from-references) can measure those references
  for an API call. Its **Make** button is the person's way to send them.
- `bitmap` and `image` (default 0): the slot, named as `bitmap.*` names
  a bitmap. The picture is fitted to the slot, at the size it is painted
  at: its document's where that is another than the map's. `image: "new"` (which
  needs `bitmap`) first adds an image to the bitmap (`bitmap.image.add`),
  shaped like image `like` (default 0) or made at `size`, and makes it
  the slot; the answer's `slot` names it. Without a slot, `size
  [w, h]` fits it to that size as 32-bit RGBA; with neither, it is kept
  as it came. An ordinary slot's dimensions and format can fit a generated
  picture without sending the slot's pixels. A slot and a size together
  are `INVALID_PARAMS` (a `new`
  slot is the one case that takes both).
- `alpha`: where the slot's alpha comes from.
  - `image`: the picture's own alpha.
  - `luma`: the picture's brightness (Rec. 601), so white on black
    becomes a cut-out.
  - `key`: each pixel's colour distance from the background colour, the
    median of the border pixels. A distance of `KEY_CLEAR` (12, in 8-bit
    RGB) or less is transparent, `KEY_OPAQUE` (48) or more is opaque, and
    the alpha ramps between. The colours are kept.
  - `opaque`: fully opaque.
  - `auto` (the default): `image`, except that an opaque picture going
    into an `A8` or `AY8` image takes `luma`. A picture whose alpha is
    noise (Codex's RGBA PNGs can have clean colours and mid-alpha
    everywhere) is asked for on a plain background and fitted with `key`
    or `luma`, or re-fitted with `image.refit`.

  `luma` and `key` ignore the source alpha. The result's `fitted.alpha`
  names the mode used (never `auto`).
- `out`: a path to copy the fitted PNG to.
- `from`: the job this one regenerates, with the same or a tweaked
  prompt. The result and the provenance name it.
- `brief`: the `sha256` of a `reference.brief` ([Reference cards](#reference-cards)).
  Its text opens the prompt and `provenance.json` records `brief`
  (`sha256`, `index_revision`). A reference file under
  `<data>/reference` is disc art. A protected reference returns
  `REFUSED` with `ai.disc_upload` in the message and `data.error`,
  including without a brief.
- `review`: `{title, note?}`. The picture is queued as a review item for
  the owner and the answer adds `review`, the item's id
  ([Reviews](#reviews)). No `image.apply` or `image.accept` follows: the
  owner's Accept writes it.

The job gives the source the prompt with the slot's needs added
(`imagegen::compose_prompt`): its size, a transparent background when the
format keeps alpha, and how the references are meant (match their style,
palette, line weight and framing, not their subject). It keeps the
source's picture as `generated.png`, then fits it (`imagegen::fit`).

The picture is resampled with the Textures tool's filter: stretched when
the aspects are within a tenth, else centred on transparent pixels. Then
each pixel is rounded to what the slot's format stores and its decoder
gives back. The uncompressed formats round as `assets::encode` stores
them and `gfx::convert` reads them. The DXT formats encode each 4 by 4
block with `assets::encode::encode_block` and decode it with `gfx::dxt`.

A slot of bumps (`slot.bumps`), whose pixels are directions, is asked for
as a height map, white standing out and black sinking in, and the fitted
picture is the directions those heights make
(`bitmap_edit::bumps_of`). `image.edit` of one is given its directions
and gives directions, each made one long again. `alpha` says nothing there.

The fitted picture, `fitted.png`, is what the game shows. A slot of a
format that is not a picture (`P8`, float, or bumps kept as numbers with
the game's list of them not open) is `REFUSED`, and so is
a cube map or a volume. A slot with a `bitmap.reshape` asked for is
fitted to the reshape's format.

`image.result` gives `state` (`running`, `done` or `failed`),
`generator`, `elapsed_ms`, `prompt`, `references` (each with its `path`
and `origin`, `file` or `map` with its `bitmap` and `image`), `slot`,
`size`, `dir` (the job's directory, in the cache's `studio/imagegen/`),
`from`, and `applied`, `accepted` (the files written, or null) and
`discarded`. A done job adds `raw {path, width, height}`, `fitted {path,
width, height, format, alpha}`, `revised_prompt` and `out`. A failed one
adds `why`, the source's message, and `error`:

| `error` | Meaning |
|---|---|
| `missing` | the generator is not installed (`codex` not on `PATH`); `why` says how to install it and sign in |
| `unauthenticated` | Codex is not signed in; `why` says to run `codex login` and sign in with ChatGPT |
| `quota` | the ChatGPT account's allowance is used up; `why` has Codex's message, with when it renews |
| `no_image` | the run finished without a picture |
| `failed` | anything else, with the generator's message |

Then:

- `image.apply {id}` writes the fitted picture into its slot as one undo
  step, after keeping the slot's pixels
  as `original.png` in the job's directory. A picture with layers of its
  own (`App::picture_replace`) has it as a layer `Made`, and the others
  are hidden, not lost. The picture then shows
  wherever the image is used: the picture's page, `bitmap.pixels`, the
  UI Screens tool's pictures and `ui.render` (the disc's picture of the
  bitmap, `UiScreens::show_image`), and a paired game through the
  Textures tool's live sync ([realtime-edits.md](../realtime-edits.md)).
  `game.preview {what: "ui"}` captures the menu with it. A job without a
  slot, or one that failed, is `REFUSED`.
- `image.accept {id, save?}` keeps it, applying it first if it is not in
  its slot. The picture stays as the bitmap's edit and saves with the
  map (`doc.save {doc: "bitmaps"}`), like any texture edit. It writes `provenance.json` in
  the job's directory and logs a line naming the bitmap, the generator,
  the references and the prompt. With `save` (a directory) it copies
  `<bitmap>-<image>.png` (the generator's picture),
  `<bitmap>-<image>.fitted.png` and `<bitmap>-<image>.provenance.json`
  there. A job made to a `size` has no slot: accepting it keeps the art
  and its provenance (`image-<id>.png`, `image-<id>.fitted.png`,
  `image-<id>.provenance.json` under `save`) for an image made later,
  and changes no bitmap.
- `image.discard {id}` takes it out: the import's undo step while it is
  still the newest step of that bitmap, else the original pixels
  imported back.
- `image.stop {id}` ends a job that is still generating, and the
  generator's own process with it: its state is `failed` with the error
  kind `stopped`. `stopped` is false for a job that had ended.
- `image.refit {id, alpha}` fits the job's kept `generated.png` again
  with another `alpha` (`auto`, `image`, `luma`, `key` or `opaque`) and
  rewrites `fitted.png` (and `out`). A job queued for review keeps the
  same candidate path, so the Review item shows the new fit. A job in its
  slot gets the new fit as an undo step of its own: its import is undone
  first while it is still the bitmap's newest step, so `image.discard`
  takes the slot back to its original pixels either way. A job still
  generating or discarded is `REFUSED`, a failed one too (it has no
  picture), and an unknown `alpha` or job is `INVALID_PARAMS`. The answer
  is `{id, alpha, line}`, `alpha` the mode used.

The provenance names the prompt, the prompt sent, the generator's
rewrite of it, every reference with its origin, the generator (`codex-cli
0.170.0 (ChatGPT image generation)`), the slot, the alpha, the job it
regenerates, and whether it was accepted. Generated art is original
AI-made art and may go in the repository with its provenance; every PNG
there is stored in LFS.

**The source.** `imagegen::ImageSource` makes the picture.
Studio uses Codex unless `H2_IMAGEGEN` names another source
(`imagegen::source_named`). OpenAI runs only when `H2_IMAGEGEN=openai`
or a `concept.*` call passes `source: "openai"`; a key the system keeps never picks it.
Codex signed out is refused with `unauthenticated` and a message naming
`codex login`; nothing falls back to OpenAI. The source, OpenAI model and
quality are configurable in [switches](../../../runtime/switches.md).

- **OpenAI** sends prompt-only requests to the image generations endpoint.
  Edits send the source bitmap, a PNG mask and any references to the image
  edits endpoint. Requests use the owner's API credit.
- **Codex** (`imagegen::codex::CodexCli`) uses ChatGPT's image generation
  on the user's ChatGPT sign-in to the Codex CLI, with no API key. It
  first runs `codex --version` and `codex login status`. Then it runs
  `codex exec --image <ref>... --json --skip-git-repo-check --sandbox
  workspace-write --cd <job dir>` once, with the prompt on stdin (`--image`
  takes many values, so a prompt argument after it would be read as an
  image). The prompt asks Codex to make one image with its image
  generation tool and copy it to `out.png` in the job's directory. The
  picture is `out.png`, else a `saved_path` in the run's events, else
  the newest PNG in `$CODEX_HOME/generated_images/<thread id>/` (Codex
  saves each picture there, the thread id from the `thread.started`
  event), else a PNG path in the last message. Studio reads events in
  memory. It saves neither a transcript nor raw sign-in diagnostics in
  the job. A run may take up to ten minutes. Codex handles its own sign-in.
- **The fake** (`imagegen::fake::FakeSource`) draws a disc on a
  transparent ground, its colour from the prompt. The tests use it, and
  `H2_IMAGEGEN=fake` tries the flow with no generator.

`image.edit` starts a job on a snapshot of the current slot. Supply a mask
as a PNG path (slot dimensions, transparent where the image may change)
or a list of rectangles in slot pixels, measured from the top left.
Studio composites the result through the mask after fitting it to the
slot. The snapshot is generator input and follows the same origin
check as optional references.

`image.variations` takes a bitmap, an optional image index (default 0)
and a count `n` from 1 to 8 (default 1). Its `ids` identify separate
candidates. Read each with `image.result` and accept the one to keep.
Its source image follows the same origin check.

Into an image the map has (here `mp_games2`'s last icon), then into no
slot, at the icons' size, for an image made later, then into an image
the bitmap did not have, added first:

```sh
h2 studio image.generate '{"prompt":"a radar dish","bitmap":"mp_games2","image":10}'
h2 studio image.result '{"id":1}'
h2 studio image.apply '{"id":1}'
h2 studio game.preview '{"what":"ui"}'
h2 studio image.accept '{"id":1,"save":"art/ui-icons"}'
h2 studio doc.save '{"doc":"bitmaps"}'
h2 studio image.generate '{"prompt":"a radar dish","size":[40,40]}'
h2 studio image.accept '{"id":2,"save":"art/ui-icons"}'
h2 studio image.generate '{"prompt":"a radar dish","bitmap":"mp_games2","image":"new"}'
h2 studio image.apply '{"id":3}'
h2 studio doc.save '{"doc":"bitmaps"}'
```

## Model recipes

| Method | Result |
|---|---|
| `asset.model.build {asset, package?, source?}` | Start [Build it with AI](../../../tools/mesh-recipe/recipe.md) for a saved asset by name. The package defaults to the edit target. The source defaults to the picture provider. Choose `codex`, `claude` or `recipe` for a local rebuild from edited YAML. The answer includes the job `id` for `job.log` and `job.stop` |
| `asset.model.state {}` | `idle`, `running`, `stopping`, `stopped`, `failed` or `done`. A job has `step`, `attempt` and `limit`. On success `result` has the model, recipe and colour paths, triangle counts per part, four overlap scores and difference paths, the best attempt, `matched` and the package change id |

## Codex and New picture

`codex.*` ([codex-link.md](../codex-link.md), `src/api/codex.rs`) is Studio's link to the user's Codex account, the default image source. `asset.new` ([new-asset.md](../new-asset.md), `src/api/new_asset.rs`) makes a picture. Pick a kind, say what it shows, preview it and keep it. Studio asks the CLI who is signed in and never reads Codex's credentials.

| Method | Does |
|---|---|
| `codex.status {refresh?}` | `{installed, version, signed_in, ready, account:{kind,label}, model:{chosen,from,suggested}, signing_in, fix, image_source, test}`. `fix` says what to do when Codex cannot draw. A read under a minute old is reused unless `refresh` |
| `codex.model {model?}` | Saves the model in `<data>/studio/codex.json` (over `H2_IMAGEGEN_CODEX_MODEL`); `""` is Codex's default; without `model` it reads. Answers `codex.status` |
| `codex.sign_in {cancel?}` | Owner's. Runs `codex login` (the CLI opens the browser). `codex.missing` when not installed, `codex.busy` when one is open |
| `codex.sign_out {}` | Owner's. Runs `codex logout`. Answers `codex.status` |
| `codex.test {}` | One 64 x 64 picture through the image source in use. Answers `{id}`; `codex.status.test` and `image.result` have the outcome. Refused with `codex.missing` or `codex.signed_out` and the fix before a job |
| `asset.kinds {}` | The kinds (`texture`, `icon`, `decal`, `sprite`) with size, background and tag folder; `not_made` (a model); the image source; whether Codex can draw (`codex`); the local `packages` and the edit `target` |
| `asset.new {kind, prompt, source?, name?, package?, size?, brief?}` | Starts the picture with the configured provider or a one-shot `source` of `codex` or `claude` (text to SVG, rendered locally as PNG). Answers the asset: `{id, state, kind, name, tag, package, source, ...}`. Refused with the Codex fix when Codex is missing or signed out |
| `asset.new.result {id?}` | State; once made `path` and `size`; a failure's `error`, `why` and `fix`; `kept`; `conflict` (why Keep would refuse it in its package) |
| `asset.new.open {kind?, prompt?, name?, package?, scale?, brief?}` | Shows the New picture page with those fields set, to have one made (`scale` small, normal or large: half, as is or double the kind's size; `brief` a `reference.brief` sha256 or null). Answers the fields |
| `asset.new.close {}` | Closes the page; a picture being made goes on |
| `asset.new.keep {id?, package?, tag?}` | Owner's. `import.bitmap` of the picture into the package (default the asset's own, else the edit target) as `<folder>\<name>`, with `<name>.provenance.json` beside it |

### New asset: a vehicle, weapon or skybox

Without `id` each works on the asset in front. [New asset](../new-asset-flow.md) has the steps.

| Method | Does |
|---|---|
| `asset.new {kind, name, package?, from?}` | With `kind` vehicle, weapon or skybox: makes the document in the package (default the edit target), from nothing or from one of the game's (`vehi:path`), and opens it. Answers `asset.state` |
| `asset.documents {}` | The new assets of the local packages (`asset.list` is the Browser's rows), with the `id` of each that is open |
| `asset.open {package, name}` | Opens a saved one on the first step that is missing |
| `asset.state {id?}` | The document, each step's state and faults, what was measured of the model, and `try_off` |
| `asset.set {id?, field, value}` | Sets one field by its path (`concept.words`, `physics.marks.driver.at`), `+` for a new entry, null to take one out |
| `asset.step {id?, step?}` | Shows a step, or the next that is missing |
| `asset.mend {id?, step}` | What the step's Mend buttons do, all of them |
| `asset.save {id?}` | Saves it in its package |
| `asset.like {id?, thing?, path?}` | Adds a picture to go by: a thing of the game, or a file of yours |
| `asset.pictures {id?, count?, like?}` | Owner's, for its cost. Concept pictures, four without `count`, or more `like` one |
| `asset.pick {id?, picture}` | Picks a concept picture |
| `asset.concept.draw {id?}` | Opens the asset's blank canvas in Picture and returns the PNG path it saves |
| `asset.picture.own {id?, path, as?, material?, from_game?}` | Import a concept, sheet or material colours. Set `from_game` for a concept or sheet generated from game references |
| `asset.sheet {id?}` | Owner's, for its cost. The model sheet from the picked concept |
| `asset.scale {id?, from, to, metres}` | The sheet's scale from one known length |
| `asset.model.file {id?, path}` | The model from a glTF or OBJ file |
| `asset.model.shape {id?, turn?, apart?, split?, cut?}` | One change to the model that is there. `cut` is `REFUSED` with nothing changed when the model does not go that low, and says how low it goes |
| `asset.model.build {asset, package?, source?, recipe?}` | Build from a picked concept and a scaled sheet. With `source: "recipe"`, use a local YAML file or the saved recipe. Read `asset.model.state` or stop with `job.stop`. Generated pictures based on game references require a press in the window |
| `asset.view {id?, projection?, comparison?, triangles?, see_through?, missing_only?, concept?, part?}` | Reads or sets the asset tab's view controls. Comparison is `hidden`, `corner` or `beside`. Concept is `main`, the picture the asset is made from, or `sheet`, its four views. Pass `part: null` to clear the spotlight |
| `asset.marks.guess {id?, again?}` | Marks where the parts say they are |
| `asset.marks.copy {id?, from}` | Copy another vehicle's marks and drive settings |
| `asset.damage.file {id?, state, path}` | Import a mesh for a damage state |
| `asset.damage.preview {id?, state}` | Select a damage state to preview, including `new` |
| `asset.attachment.file {id?, step, when, path}` | Import a file for an event on Effects or Sounds |
| `asset.try {id?, at?}` | Puts the vehicle in the open level as one undo step. Repeating it replaces the previous build in place. Use `preview.try` to drive or test damage |

`ai.providers` always lists `codex` (kinds `image`, cloud) with a `state` row equal to `codex.status`; `ai.generate {provider:"codex"}` makes a picture through it, at no dollar cost.

```sh
h2 studio codex.status '{"refresh":true}'
h2 studio codex.model '{"model":"gpt-6.2-astra"}'
h2 studio asset.new '{"kind":"icon","prompt":"a round blue badge"}'
h2 studio asset.new.result
h2 studio asset.new.keep '{"package":"mine"}'
```

## Asset makers

`make.*` ([asset-makers.md](../asset-makers.md), `src/api/asset_maker.rs`) uses the Make page and its jobs.

### Pictures from references

Picture AI opens with a target or an empty draft. A target is
`{kind:"bitmap", bitmap, image?, package?}` or
`{kind:"material", material}`. The bitmap's image defaults to zero. Name its
package when it is a package picture. A run continues when you leave the
page. Calls that omit `id` use the open draft's run.

| Method | Does |
|---|---|
| `make.picture.open {target?, update?, rect?}` | Opens a draft with a pick or an empty draft. `update` prepares to replace the target in place. For a bitmap, `rect: [x,y,w,h]` picks a sprite in the image. |
| `make.picture.draft {notes?, size?, tag?, package?, map_only?, view?, before?, part?}` | Reads or changes the draft. A target fixes its size. Without a target, `size: [w,h]` sets the size in pixels and `size: null` returns to the reference's size. Change size between runs. An empty package uses the edit target. Map only needs an open map. Use `view: "model"` or `view: "flat"`. Set `before: true` to show the original and `false` to return to the selection. A model part has a zero-based index. Pass `part: null` to change the whole picture. |
| `make.picture.reference.add {target?, file?, role?}` | Adds one tag or local file. `role` is `style`, `shape` or `colours` and defaults to `style`. Each reference has `index`, `name`, `role`, `thumbnail`, `protected`, `send_pixels` and `picked`. |
| `make.picture.reference.set {index, role?, send_pixels?, remove?}` | Changes a reference's role or pixel setting, or removes it. Set `send_pixels: false` to use measured words. |
| `make.picture.quote` | Gives the source, account, request count, number of alternatives, size, cost in USD where available, use count for an update and any source limitation. |
| `make.picture.start {words_only?}` | Makes the draft on request after the quote. `words_only: true` uses measurements for protected references. Returns the run `id`. |
| `make.picture.result {id?}` | Returns `state` (`running`, `done`, `failed` or `stopped`), `preview`, `outputs`, `alternatives`, `picked`, `error`, `why` and `kept`. A picture has four alternatives. A material has one set of maps in `outputs` and no alternatives. |
| `make.picture.pick {id?, index}` | Selects a finished alternative in the open draft and returns the updated result. Index zero is the first result after Before. Only the selected picture appears in `outputs`. |
| `make.picture.stop {id?}` | Stops the run and returns its result. A finished picture stays available. |
| `make.picture.more {id?}` | Adds the selected result as a reference and returns the draft. It sends nothing. Editing the words or references for the next run leaves the current result available. |
| `make.picture.keep {id?, accept_used_by?}` | Owner's. Keeps the previewed picture or material and its provenance in the chosen destination. To replace a shared asset, pass the use count shown for the update when asked. |

Studio reads the origin as it adds a reference. Disc pictures, including
marked copies, and pictures of unknown origin are protected. A call to
`make.picture.start` with protected pictures set to send returns
`REFUSED` with `data.error: "ai.disc_upload"`. Set those references to
words or give `words_only: true` to generate through the API. To send a
protected picture whole, the person picks it in Studio and presses **Make**.
The read-only `picked` flag records that personal choice. Opening a target,
adding a reference, choosing **More like this** or enabling `send_pixels`
through the API leaves the affected reference unpicked. Upscaled pictures
stay local. Only the owner can start a paid OpenAI run or keep a result.

```sh
h2 studio make.picture.open '{"target":{"kind":"bitmap","bitmap":"mp_games2","image":3}}'
h2 studio make.picture.reference.add '{"target":{"kind":"bitmap","bitmap":"mp_games2","image":0},"role":"shape"}'
h2 studio make.picture.reference.add '{"target":{"kind":"bitmap","bitmap":"mp_games2","image":1},"role":"colours"}'
h2 studio make.picture.draft '{"notes":"A matchmaking icon with a radar dish","tag":"ui\\icons\\matchmaking","package":"mine"}'
h2 studio make.picture.quote
h2 studio make.picture.start '{"words_only":true}'
h2 studio make.picture.result
```

### Candidate sets and code

`make.like` works with Halo 1, Halo 2 and Halo 3 bitmaps of the open map.
Its answer's `source` says where the style comes from (`cards` for Halo 2's
approved image cards, `traits` for the measured traits alone).

| Method | Does |
|---|---|
| `make.stage {file,kind?,name?,package?}` | Open Make on a file preview. Returns the filename, pixel size, transparency, destination package and either a proposed tag or the reason it cannot be kept. The use is texture, icon, decal or sprite. A marked file is refused. No generation or write. |
| `make.kinds {kind?}` | The capability table: each kind (bitmap, sound, model, shader, material, effect) by its Classic and AI maker, with methods, prerequisites met or missing, `state` (`ready`, `needs`, `none`) and the image source. Makes nothing ([asset-makers.md](../asset-makers.md#what-each-kind-is-made-with-makekinds)). |
| `make.like {bitmap, image?, n?, notes?, game?, cards?}` | Measures the image, cuts the brief, starts `n` candidates with no reference. Answers `{set, source, cite, traits, prompt, jobs}`. |
| `make.like.result {set?, scale?}` | State, candidates, and once all finished `sheet`: the original beside them at game size. `sheet_state` is `pending`, `ready`, `failed` (with `sheet_error`) or `none`. |
| `make.like.keep {set, candidate, package, tag}` | Owner's, once `make.like.result` has built the sheet (REFUSED before). `import.bitmap` plus provenance with the cards cited. |
| `make.code.ask {name, kind?, pack?, script?, like?, notes?, send?}` | The request for a generator script; `send` puts it in the assistant. |
| `make.code.params {script}` | The script's `--describe`: output kind and params (sliders). |
| `make.code.run {script, name?, values?}` | Runs it in the sandbox; answers `{id}`. |
| `make.code.result {id?}` | State, `output`, `log`, `error` (`sandbox_unavailable`, `no_toolchain`, `failed`, `timeout`, `no_output`, `bad_output`). |
| `make.code.keep {id, package, tag, replace?}` | Owner's. The output item, and the script, params and provenance in the asset's own recipe folder (`generators/bitmaps/<name>/`), both or neither. A recipe already there needs `replace`; a script edited since the run is refused. |

```sh
h2 studio make.kinds
h2 studio make.like '{"bitmap":"mp_games2","image":3,"n":3,"notes":"a radar dish"}'
h2 studio make.like.result '{"scale":2}'
h2 studio make.code.ask '{"name":"radar","pack":"mine","like":{"bitmap":"mp_games2","image":3}}'
h2 studio make.code.run '{"script":"content/mine/generators/radar.go","values":{"size":24}}'
h2 studio make.code.result
```

## Reviews

```mermaid
stateDiagram-v2
    [*] --> pending: review.add, image.generate {review}
    pending --> accepted: Accept
    pending --> changes_asked: Comment
    pending --> discarded: Discard
    pending --> pending: Regenerate
    changes_asked --> pending: Regenerate, image.generate {from, review}
    changes_asked --> accepted: Accept
    changes_asked --> discarded: Discard
```

`review.*` is History's list: work an agent leaves for the
owner's verdict (`crates/apps/studio/src/api/review.rs`,
`src/app/review.rs`, `src/ui/review.rs`). History's review buttons and
`review.resolve` run the same command (`App::review_resolve`). What
the owner does is on the guide's page
[Assistant and review](../../../../crates/apps/studio/assets/guide/assistant.md).

| Method | Params | Answers |
|---|---|---|
| `review.add` | `kind`, `title`, `note`, `target`, `image_job?` | `{id, item}` |
| `review.list` | `state?` | `{items, counts, seq, file}`, oldest first |
| `review.get` | `id`, `open?`, `details?` | `open` opens the target and selects the item in History. With `open:true`, set `details:true` for the full proposal or `false` for a comparison where available. Neither gives a verdict. |
| `review.resolve` | `id`, `verdict`, `comment?` | `{id, state, seq, line, item}` |
| `review.wait` | `id` or `any` (with `after?`), `timeout_ms` | `{resolved, item, seq, waited_ms}` |

An item is `{id, kind, title, note, target, state, comment, image_job,
candidate, prompt, created_unix, seq, map}`. `map` is the map that was
open when the item was added, `null` in a list written before it was
kept. `kind` and `target` go together:

A picture for a bitmap slot lives in a map. With no map open, opening,
regenerating or accepting the item opens the map it was queued in (an
older item's: the main menu map, where the interface art lives). The
image an earlier session added for the picture is not in the map until
the picture is accepted: it is added back, empty, for the item to open in.

| `kind` | `target` | Opening it shows |
|---|---|---|
| `image` | `{bitmap, image?}`, named as `bitmap.*` names a bitmap | the image on its own page |
| `screen` | `{screen, state?}` (one of `ui.screens`' screens) or `{retail, sample?}` | the screen in the UI Screens tool, the picture `ui.render` writes |
| `tag` | `{tag}`, `<group>:<path>` | the tag in its editor |
| `reference` | `{card}`, a card id of the art bible; the card must be `proposed` | the card page (`reference:<id>`) in the frame: evidence, measured values, rules |
| `plan_read` | `{draft, digest?}`: a `plan.draft` draft; Studio pins its `map` and `digest` now (a `digest` given must be that one) | block-out mode on the draft's package, with the sketch and the marks in the World's Plan layer |
| `concept_set` | `{concept_set}`, a set of this session ([Concepts](#concepts)) | the board: a row a view, its clay then its paintings, with the owner's Key, Pick, Keep, Drop and Settle |
| `look_proposal` | `{look_proposal}`, a `look.generate` id of this session ([Look](#look)) | the painting beside the before and after previews, the patch, what is kept and repainted, each outline with the owner's Confirm outline |
| `device_key` | `{device_key, path, fingerprint}`: an export or an import of the Android debug key that [`device.signing`](agent-api-workspace.md#devicesigning) checked and put up | what Accept does with the file ([Device builds](agent-api-workspace.md#device-builds)) |
| `change_set` | `{change_set}`, the set of an assistant's copy | clashes first with the original value above **Keep mine** and **Take the change** side by side, then reasons for skipped edits and a table of what Accept does |

`image_job` (kind `image`) makes an `image.generate` job's picture the
item's candidate. `target` may then be null: the job's slot is the
target, and a job made to a `size` has none. The item adds `image_state`
(`running`, `done`, `failed` with `image_why`, or `kept` for a candidate
of an earlier session), `candidate` (the fitted PNG) and `prompt`.
`image.generate {review}` is `review.add` with its own job; with `from`
naming the candidate of an open item, that item takes the new picture and
is `pending` again.

The verdicts:

| `verdict` | A picture with a candidate | A screen, a tag, a picture with none |
|---|---|---|
| `accepted` | the candidate goes into its slot and is kept, as `image.accept` does: one Textures undo step, saved with the map. A candidate of an earlier session is imported from its file | the record |
| `changes_asked` | needs `comment`; the item stays open for a new candidate | needs `comment`; the agent edits and adds its work again |
| `discarded` | the candidate is dropped (`image.discard`); the slot keeps its pixels | the record: the agent takes its own edits out |

A `reference` item's verdict also moves the card's `state` in its file
under `content/reference/` ([visual-bible.md](../visual-bible.md#review-and-approval)):

| `verdict` | The card becomes |
|---|---|
| `accepted` | `approved`; only the owner's verdict in History, an agent's `review.resolve` is `REFUSED` |
| `changes_asked` | `measured`, the comment kept on the item |
| `discarded` | `retired` |

A `concept_set` item's `accepted` is the owner's Accept in the Review
panel: it writes the set into the package ([Concepts](#concepts)). An
agent's `review.resolve` accepting it is `REFUSED`; `changes_asked` and
`discarded` write nothing.

A `look_proposal` item is the owner's alone, like `plan_read`:
`review.resolve` refuses it. Its Accept in History, once every
measured outline is confirmed, writes the look into the package
([Look](#look)); its Discard drops the proposal and writes nothing.

A `device_key` item is the owner's alone in the same way:
`review.add` refuses the kind, and `review.resolve` refuses the item.
Its Accept copies or replaces the key on the file as it was checked; one
that changed since is `REFUSED`, and the agent asks again. Its Discard
moves nothing.

A `change_set` item is the owner's alone too, and `review.add` refuses the
kind: `history` with do `offer` puts one up. Its Accept makes the edits in
the open level as one step of Undo, but for each field the owner has changed
since and did not take ([A copy of its own](studio-tools.md#a-copy-of-its-own)).
Its Discard leaves the level as it is.

An accepted or discarded item takes no other verdict (`REFUSED`). A
candidate still being generated cannot be accepted (`REFUSED`).

A `plan_read` item is the owner's alone: `review.resolve` refuses it
(`REFUSED`), and only the panel's buttons give its verdict. Its Accept
approves the draft's read at the pinned digest, so `plan.generate
{draft}` may run; it is refused when the draft has changed since the
item was added, and any later edit of the draft takes the approval away
([concepts.md](../concepts.md#ownership-and-accept)). The agent reads the
verdict with `review.wait`.

`review.wait` answers when item `id` has a verdict, or with `any` when
one is given after verdict number `after` (`seq` of an earlier answer;
by default the count when the call arrives). `timeout_ms` is at most
600000; `resolved` is false when it passes first. The socket does not
answer a wait in turn: it parks it and answers between frames
(`api::review::Parked`, `Api::settle_waits`), so the window stays live
for the owner. A wait holds its connection; other calls go on another.

The list saves on every change as `review.json`: in the edit target's
package (`<data>/packages/<id>/`, the project), else in
`<data>/workspace/` (`App::review_file`). `file` in `review.list` names
it. A job's id belongs to its session and is not saved; the candidate's
path is.

```sh
h2 studio image.generate '{"prompt":"a radar dish","bitmap":"mp_games2","image":10,"review":{"title":"Radar icon","note":"Check the line weight at menu size"}}'
h2 studio review.add '{"kind":"screen","title":"Lobby rows","note":"Rows on the 8 px grid","target":{"screen":"signin-code","state":"code-wrong"}}'
h2 studio review.wait '{"any":true,"timeout_ms":600000}'
h2 studio review.list '{"state":"changes_asked"}'
```

Tested by `crates/apps/studio/src/api/tests/review_tests.rs`.

## Concepts

`concept.*` paints the block-out as a board of views x candidates: each
view's clay pass goes to Codex (or, when asked for by name, the paid
OpenAI API) as the edit input, and the paintings come back beside it
(`crates/apps/studio/src/api/concepts.rs`, `src/app/concepts.rs`;
[concepts.md](../concepts.md#the-board)). The socket estimates, starts,
reads and cancels. The key, the picks, Keep, Accept and settling money
are the owner's, on the board in History on a `concept_set`
item.

| Method | Params | Answers |
|---|---|---|
| `concept.estimate` | `map?`; `views?` (1 to 6, each `{name}` and one of `top: true`, `overview: true`, `world: true` or `{eye, look \| forward, fov?}`, with `width?`, `height?`) or `view?` (one eye view named `eye`); `candidates?` (per view, 3); `source?` (`codex`, or `openai`), `quality?` (`low`, `medium`, `high`: required for `openai`), `brief?` or `unbriefed: true`, `steering?` `{biome?, mood?, time?}`, `confirm?` | `{estimate, revision, views: [{name, camera, renderer, passes: {clay, id, legend, mask}, prompt, size, cells}], source, accounting, usd, images, candidates, hits, calls, brief, unbriefed, samples, spend?}`. `codex`: `usd` null, `accounting` `chatgpt_allowance`. `openai`: `usd` is the quote, `accounting` `openai_api`, `spend` `{estimate, model, quality, per_image_usd, input_usd_per_call, quote_usd, month: {cap_usd, spent_usd, held_usd}, exceeded, confirmed, pending_reconciliation}` |
| `concept.generate` | `estimate`, `request_id` | `{set, state, cells, resumed}` |
| `concept.result` | `set`, `map?` | `{set, state, from, source, brief, unbriefed, views, candidates, key, picks, chosen?, cells, receipt}` |
| `concept.cancel` | `set` | `{set, cancelled, sent, state}` |
| `concept.settle` | `dispatch`, `outcome` (`charged`, `released`) | always `REFUSED` from the socket; the owner's Settle answers `{dispatch, outcome, provider, usd}` |

With neither `views` nor `view` the board is `top` (straight down,
orthographic, fitted to the block-out's bounds), `overview` (a fitted
three-quarter eye view) and `world` (the World's camera). A cell is named
by its address, `<view>/<sample>`: `top/s1`.

| Refusal | When |
|---|---|
| `REFUSED`, `data.error` `concept.unbriefed` | no `brief` and no `unbriefed: true` |
| `REFUSED` | a brief with a proposed card, or cut from another cards index; a view that sees no structure; a changed block-out or a missing staged pass at generate |
| `REFUSED`, `data.error` `concept.unpriced` | `openai` at a model or quality the price table lacks |
| `REFUSED`, `data.error` `concept.spend_confirm` | an `openai` quote over the 2 USD set threshold or the month's cap (counting what is held), without `confirm`; `data.exceeded` names each limit |
| `REFUSED`, `data.error` `concept.quote_changed` | at generate, an `openai` quote that is no longer the estimate's (a price, or paintings cached since); estimate again |
| `REFUSED`, `data.error` `concept.over_budget` | at generate, the calls' holds with spent and other holds pass the cap and the estimate was not confirmed |
| `REFUSED` | at generate, a request ID whose earlier `openai` call may have been billed (unknown), or was already charged |
| `REFUSED`, `data.error` `concept.confirm` | more than 9 images (views x candidates) without `confirm`; `data` has `images`, `views`, `candidates` |
| `REFUSED`, `data.error` `concept.owner_only` | `concept.settle` from the socket |
| `INVALID_PARAMS` | more than 24 images, more than 6 views, a view name twice or not 1 to 40 of `A-Z a-z 0-9 _ -`, a view with no camera or two, both `views` and `view`, both `brief` and `unbriefed`, an unknown estimate or set, an `outcome` other than `charged` or `released` |

A cell has `view`, `sample` and `cell` (its address), and is `queued`,
`running`, `ready`, `failed` (with `reason` and `error`: `quota`,
`unauthenticated`, ...) or `cancelled`, with `hit`, `sent`, `kept`, `key`,
`pick`, and when ready its `painting`, `sha256` and `adherence`. An
`openai` cell also has `billing` (`charged` with its `usd`, `released`, or
`unknown`) and its `dispatch` ID, `<set>/<view>/<sample>`; the set has
`usd_charged`. `key` is the set's key cell and `picks` each other view's
pick, `{view: cell}`. A set is `running`, `ready`, `partial`, `failed`,
`cancelled` or `accepted`. A set accepted in an earlier session reads back
with `map`: `from` is `package`, each file says `verified`, and `chosen`
says whether `chosen.yaml` names it now.

```sh
h2 studio concept.estimate '{"map":"quarry","views":[{"name":"top","top":true},{"name":"red-base","eye":[0,-12,3],"look":[0,0,1]},{"name":"centre","eye":[8,0,4],"look":[0,0,1]}],"unbriefed":true,"steering":{"mood":"overcast dusk"}}'
h2 studio concept.generate '{"estimate":"<estimate>","request_id":"quarry-1"}'
h2 studio concept.result '{"set":"<set>"}'
h2 studio review.add '{"kind":"concept_set","title":"Quarry concepts","note":"red-base/s2 sets the mood; centre/s1 keeps the ramp","target":{"concept_set":"<set>"}}'
```

Tested by `crates/apps/studio/src/api/tests/concepts_tests.rs`.

## Reference cards

`reference.*` is the visual bible's catalogue ([visual-bible.md](../visual-bible.md)):
the cards under `content/reference/<faction>/<id>.card.json`, read by
`crates/tools/reference-kit`, joined with this machine's measures under
`<data>/reference/<disc digest>/<id>/`. The disc digest is a fingerprint of
the open source (a disc image's length with its first and last mebibyte; a
folder or loose map's names, lengths and headers). Each method that reads
cards takes `dir`, the cards' directory (default the checkout's
`content/reference`). `reference.*` and `geometry.survey` are
`crates/apps/studio/src/api/reference.rs` and its `reference/` folder.

| Method | Kind | Answers |
|---|---|---|
| `reference.list {faction?, kind?, state?, use?}` | read | `cards: [{id, path, kind, faction, state, stale, missing}]`, `index_revision` (SHA-256 over the card files in path order), `index` (the `<data>/reference/index.json` it wrote), `disc`, `unreadable` |
| `reference.read {id}` | read | the `card`, each value with its number joined in, each `rules` line printed (an absent measure prints its key in angle brackets, an estimate prints with `~`), `missing {measures, captures}`, `stale`, `data` |
| `reference.check {id?}` | read | `ok`, `problems [{card, check, text}]`, `skipped` (what this machine could not resolve: a tag of a map that is not open) for `source`, `measured`, `rules`, `bindings`, `evidence`, `repo`, `names`, `stale`; with no `id` also the set's file stems, unique ids and any PNG or `measures.json` under the cards' directory |
| `reference.capture {id, only?}` | act | runs each recipe through `view.snapshot` or `shader.preview` with its `lighting` set and put back, writes `captures/<id>.png` and `receipt.json` (disc, renderer, each capture's params, camera, SHA-256); the card's local-evidence map must be the open map; `NO_GPU` without an adapter; a recipe it cannot run is a `refusal` |
| `reference.sample {path, regions?, palette?, picks?}` | read | colour shares of a PNG, here, no GPU: `palette [{srgb, share, pixels}]` (default 6, at most 16 colours), each region's `mean` and `palette` (`rect [x, y, w, h]`), each pick's `srgb` and `alpha`; fully transparent pixels are left out |
| `geometry.survey {map?, bsp?, box?}` | read | every drawn structure part of the open map summed by shader: `materials [{shader, area, share, triangles}]` largest first (at most 256, `truncated`), `area` in square world units, `bounds`; `bsp` keeps one BSP by its scenario index, `box {min, max}` the triangles whose centroid is in it |
| `reference.measure {id, key, value, unit, source, method, capture?, region?, note?}` | act | writes one row of `measures.json` (a row of the same key replaced): the key must be one of the card's measured or estimated values, `source` the card's, `unit` the page's (`wu`, `share`, `srgb`, `deg`, `count`, `texels_per_wu`), and a measured pixel sample must name an orthographic or neutral-rig capture; `authored` is `INVALID_PARAMS` |
| `reference.brief {for, cards?, articles?, plan?, budget?, allow_proposed?, faction?, index?, freeze?}` | read | a brief (`for`: `plan`, `image`, `material`, `model`): `text`, `bindings`, `params`, `cards`, `articles` (the encyclopedia slugs whose `## Look` rules follow the cards in `text`), `proposed`, `dropped [{id, why}]` (an article that is missing, has no Look section or does not fit is `article:<slug>`), `index_revision`, `sha256`, `path` (`<data>/reference/briefs/<sha256>.brief.json`), `frozen` (`<dir>/briefs/<name>.brief.json` with `freeze`); `REFUSED` when `index` or the plan's `references.index` is not the cards' revision |
| `reference.sources {query?, file?}` | read | rows of `content/reference/sources.md` holding every word of `query`: `sources [{id, section, retro, line, fields}]`, `total` |
| `reference.articles {faction?, kind?, query?}` | read | the encyclopedia's articles (`<dir>/encyclopedia/<faction>/<slug>.md`), faction order then slug: `articles [{slug, title, faction, kind, summary, path}]`, `total`, `unreadable`; `query` needs every word in the slug, title, summary or body |
| `reference.article {slug}` | read | one article: `front {title, faction, kind, summary, see_also, cards, sources}`, `body` (markdown), `links` and `see_also` (each `{slug, title, faction, kind, resolved}`), `backlinks` (articles linking to it in body or `see_also`), `cards [{id, known}]`, `look` (the `## Look` rules as plain lines) |
| `reference.articles.check {}` | read | `ok`, `checked`, `problems [{path, slug, check, message}]`: `broken-link`, `unknown-kind`, `unknown-faction`, `faction-folder`, `slug-file`, `duplicate-slug`, `missing-title`, `missing-summary`, `unknown-card`, `unknown-field`, `missing-look`, `unreadable` |

```sh
h2 studio reference.list '{"faction":"forerunner"}'
h2 studio reference.check '{"id":"forerunner-industrial-intake"}'
h2 studio reference.capture '{"id":"forerunner-industrial-intake","only":["elevation"]}'
h2 studio reference.measure '{"id":"forerunner-industrial-intake","key":"elevation.opening_share","value":0.4,"unit":"share","source":"measured","method":"geometry.survey"}'
h2 studio reference.brief '{"for":"material","cards":["forerunner-metal-ladder"]}'
h2 studio reference.sources '{"query":"forerunner"}'
h2 studio reference.articles '{"faction":"covenant","kind":"aesthetic"}'
h2 studio reference.article '{"slug":"sangheili"}'
h2 studio reference.brief '{"for":"model","cards":[],"articles":["unsc-aesthetic"]}'
```

A brief cuts at most 4 cards and 1,600 characters of text, `approved`
cards only (`allow_proposed` takes `proposed` ones and marks each in the
text), ordered `space`, `assembly`, `material`, `palette` and then by
`use` matches. A card with a measured key not measured here, or whose
text would carry a picture's name, a path or a digest, is dropped with
why. The same cards and measures cut the same bytes
(`reference_kit::brief::cut`). `image.generate` and `ai.generate` take
its `sha256` as `brief`. The agent workflow is the
[art bible skill](../../../../.claude/skills/h2-art-bible/SKILL.md).

Tested by `crates/apps/studio/src/api/tests/reference_tests.rs`,
`crates/tools/reference-kit/src/tests.rs` and
`crates/tools/reference-kit/src/measure_tests.rs`.

## AI jobs

One layer under every generator (`crates/apps/studio/src/ai.rs`,
`src/ai/`; the methods are `src/api/ai.rs`). The image and voice methods
above keep their own jobs and keys until they move onto it.

| Piece | File | What it does |
|---|---|---|
| Provider | `ai/provider.rs` | `Provider`: id, kinds (image, speech, sfx, model, upscale, remesh), privacy (local or cloud), estimate, run. `Ctx` gives a run its directory, the keys, progress and the cancel flag |
| Keys | `ai/keys.rs` | Keychain services `openai` and `fishaudio` (generic credentials of those names in Windows Credential Manager), read when a request is sent. A key prints as `[key]` and is in no error, log or record |
| Policy | `ai/policy.rs`, `asset_maker::references::access` | Disc and unknown pixels are refused with `ai.disc_upload`, and so are the points of a [join](../whole-levels.md#join) without a press of Make in its window. Other disc files and cloned voices are refused under the cloud source's rules. |
| Jobs | `ai/jobs.rs` | `queued`, `running` (progress 0 to 1, a note), `done`, `failed`, `cancelled`. Four cloud jobs or one local job at a time per provider. Cancel removes the partial files |
| Cache | `ai/cache.rs` | `<data root>/ai/cache/<kind>/<key>/`, key = SHA-256 of provider, model, prompt, seed, params and input digests. A hit is done at once and costs nothing. Oldest entries go first past 2 GiB |
| Provenance | `ai/provenance.rs` | Provider, model, prompt and revised prompt, params, seed, inputs with SHA-256 and origin, cost, time, licence, parent, `brief` (`sha256`, `index_revision`). In the cache entry; `ai.accept` writes `<asset>.prov.json` beside the asset |
| Budget | `ai/budget.rs` | Dated price table, `<data root>/ai/ledger.jsonl`, a monthly cap per provider in `budget.json` (default $50), OpenAI's set in Settings > Assistant. Over the cap a job fails with `ai.over_budget` unless `confirm:true`. Concept sets from `source: "openai"` also hold each call in `reservations.jsonl` against the cap before sending ([concepts.md](../concepts.md#spend)) |
| Fake | `ai/providers/fake.rs` | Small deterministic files, gates, failures. All tests use it |

| Method | Params | Result |
|---|---|---|
| `ai.providers` | none | Generators: kinds, privacy, `key_service`, `key_present` (boolean only) |
| `ai.generate` | `kind, provider, prompt, model?, params?, inputs? [{path, origin?, media?}], seed?, parent?, voice_clone?, brief?, confirm?` | `{id, state, cached}` |
| `ai.estimate` | as `ai.generate`, without `confirm` | `{usd, seconds, cached}` |
| `ai.jobs`, `ai.job {id}` | | State, progress, cost, outputs, provenance, error |
| `ai.cancel {id}` | | `{id, cancelling, state}` |
| `ai.accept {id, dest, output?}` | | `{id, asset, provenance}` |
| `ai.budget`, `ai.budget.set {provider, cap_usd}` | | Spent today and this month per provider, caps |
| `ai.provenance {id?, asset?}` | | The record of a job or of an accepted asset |

An input's `origin` is `generated`, `user` (the default) or `disc`; its
`media` is `pixels` (the default), `audio` or `other`. `brief` is the
`sha256` of a `reference.brief`. Its text opens the prompt. Studio
also checks the file's origin, including disc marks and the
`<data>/reference` folder, independently of the caller's label.
Only the Make page's **Make** button can send protected picture pixels.
A failure carries
its name in `data.error`: `ai.no_provider`, `ai.unsupported`,
`ai.bad_request`, `ai.disc_upload`, `ai.over_budget`, `ai.no_key`,
`ai.quota`, `ai.failed`, `ai.not_found`.

### Text

Studio has no text model provider and keeps no text key. Every text call is the
[assistant](../assistant.md), on the owner's own account. The script
editor's Ask AI sends it a message ([Ask AI](../assistant.md#ask-ai)); the
`openai` key serves image generation only.

## Content checks

An agent building content (the Pogo Stick's sounds, a screen of ours, a
HUD kit element) measures and checks it here before handing it back:
`sound.measure`, `ui.check`, `hud.check`, and `check.run` for all of
them at once.

**`sound.measure`** (`api/sound_measure.rs`) takes one of `tag` (a
`snd!` of the map the Tags tool shows, decoded by the audition as
`sound.read` decodes it), `clip` (one of our WAV clips as the game
embeds them: `pogo/compress`, `pogo/spring`, `pogo/settle` from
`boot::pogo_sound::CLIPS`, `announcer/<medal>` from
`boot::medal_announcer::CLIPS`) or `path` (a WAV file, such as one
`content-gen pogo-sounds` just wrote). WAVs are read by the game's
`parse_wav`: 16-bit PCM, one or two channels; a Git LFS pointer is
`FAILED` and names `git lfs pull`. A tag is measured in every
permutation of `range` (default 0), or the one `permutation` names;
the loudest is the one compared. It answers:

- `levels`: `peak_dbfs` (the largest sample, full scale 32768),
  `rms_dbfs` (every sample of every channel), `lufs` (integrated
  loudness), `max_momentary_lufs` (the loudest 400 ms block),
  `duration_ms`, `clipped` (samples at 32767 or -32768), `clip_runs`
  (runs of three or more in a row in one channel: clipping that is
  heard, where a lone sample at the rail is Xbox ADPCM's clamped
  overshoot, `audio::meter::CLIP_RUN`), `frames`, `rate`, `channels`.
  Levels are to one decimal place; silence is -120.
- `reference`: the open map's `snd!` tags of the same class (the
  header's `+2` byte, unnamed: [sound.md](../../../formats/tags/sound.md)), or of
  every class for a clip or file, or of `class`. Up to `limit` (default
  32, at most 512) of them, spread evenly over the map's tag order, are
  decoded (range 0, permutation 0) and measured. It gives the class,
  how many there are (`considered`), `decoded`, `skipped` (a codec
  stream without the game's executable), the `lufs` and `peak_dbfs`
  spreads (`p10`, `p50`, `p90`, `max`, nearest rank) and the three
  loudest. With no map open it gives `why`.
- `verdict`: `loud` when the loudness is over the reference's p90 by
  more than 1 dB, `quiet` when under its p10 by more than 6 dB, else
  `ok`; `no_reference` with nothing decoded. `over_p90_db` and
  `peak_over_p90_db` are the margins, and `text` says it ("louder than
  the p90 of the map's sounds by 7.2 dB").

The loudness is ITU-R BS.1770-4's (`crates/platform/audio/src/meter.rs`,
shared with the game's `audio.meter`): each
channel K-weighted (the high shelf and high pass, their coefficients
derived for the clip's rate from the 48 kHz design, as libebur128 does),
mean square over 400 ms blocks stepped 100 ms, blocks under -70 LUFS
dropped, then blocks more than 10 LU under the remaining mean,
`-0.691 + 10 log10` of the mean of the rest. Each channel weighs 1, so
a mono 997 Hz sine reads its RMS level and a stereo one 3 dB more. A
clip shorter than 400 ms is one block. Clips and tags are compared
sample for sample: the game's gain, distance and mixing are not
applied.

**`ui.check`** (`api/ui_check.rs`) checks our screens (`screen`, and
`state`, narrow it) in every state with the unsaved edits
(`UiScreens::check_state`: the edited docs in scope, the disc's art
and fonts when a disc is open, else the synthetic source). The checks
are the kit's (`boot::ui_kit::findings::of_state`;
[ui-builder.md](../../../extensions/game/ui-builder.md) "The checks"): text overflowing
its rect (`fit`), overlapping texts, widgets outside the title-safe
area (`unsafe`), contrast under 2.5, missing glyphs and unregistered
string ids, art drawn past its rect or off screen, and the design
system's rules. Each finding has `code` `ui.<check>.<kind>`
(`ui.layout.unsafe`, `ui.layout.fit`, `ui.layout.text_overlap`,
`ui.content.missing_glyph`), `severity` (`error`; `warning` for the
design system's `consistency`; `note` for a layout note), `message`,
`target` (`screen/state`), `path` (the screen's file under
`content/ui/screens/`), and the `screen`, `state`, `check`, `kind` and
widget `ids`. A state that does not draw is `ui.draw`. `checked` lists
each state with its count and the checks the source could not run
(`skipped`). `aspect` is `4:3`, `16:9` or `both` (the default); the
host fits a menu uniformly into a centred 4:3 area at any window
aspect ([high-resolution.md](../../../engine/native-render/post/high-resolution.md), "HUD and
UI"), so the layout checked is the 640 by 480 one and `aspects` says
which fit each aspect asked is.

**`hud.check`** gives each finding's `code` beside its text:
`off_screen`, `outside_frame`, `art_overlap`, `text_overlap` or
`text_spills` (`hud_edit::checks`).

**`check.run {what?, target?, asset?}`** (`api/checks.rs`) runs every check of
`CHECKS` (or one area's: `models`, `sounds`, `ui`, `hud`, `markers`, `stage`, `shaders`, `encounters`, `creatures`) and answers
`{findings, counts, ran, skipped}`. A finding is `{area, code,
severity, message, target, path?}`, worst first; `counts` has `error`,
`warning`, `note`, `total` and `by_area`; `ran` names each check with
its count; `skipped` each check that could not run and why, and each
area with no check registered. `what: "geometry.seams"` is not an area of
`all`: it reads every cluster of the open level and answers the same shape
for the seam findings of `mesh_edit::seams` (`code` `geometry.seams.<kind>`,
`target` the face's `game:face/..` address, and `at`, `size`, `edge`; `counts.by_kind`), its `target`
being none, `bsp:<n>` or `bsp:<n>/c<cluster>` ([inspect.md](../inspect.md#a-face)).

`target` narrows every check to one
thing; a check it does not fit is skipped. With `asset` (an asset id)
the Problems list is read again and the answer is
`{asset, findings, counts, ran, skipped}` for only the rows about that
asset (the rows of `problems.list {asset}`, with `source`, `asset` and the
rest); `what` and `target` are not used. For a package item, both calls
refresh package checks and open-script diagnostics, which are the sources
that can report a finding on an item. The checks:

| Area | Check | What it checks |
|---|---|---|
| `models` | `model.check` | every biped, vehicle and weapon of the scenario tool's map (or the source's only map), or the tag `target` names, read without the Pogo kit: `model.<code>` for each `model.check` finding (`model.no_first_person`, ...), the tag as `target` and the `tag.set` path in the message; `model.tag_memory` once (`api/models.rs`, `check`) |
| `sounds` | `sound.measure` | each of our clips (or the clip id, id prefix such as `pogo`, or `snd!` tag `target` names) against the open map's sounds: `sound.loud` (a warning, an error past 6 dB over the p90), `sound.clipping`, `sound.unreadable`, `sound.no_reference` (a note) |
| `ui` | `ui.check` | every state of our screens, or `target` (`screen` or `screen/state`) |
| `hud` | `hud.check` | the HUD that is shown, at its state (`hud.<code>`); skipped with none shown |
| `shaders` | `shaders.check` | every Halo 1 shader tag of the open map (`senv`, `soso`, `sotr`, `schi`, `scex`, `swat`, `sgla`, `smet`, `spla`) draws with its family's look: `shaders.h1.placeholder` (a warning) once per group still on the placeholder, with the tag count and an example as `message`, the group as `target`; `target` keeps the tags whose name contains it ([h1-shaders.md](../../../engine/native-render/h1-shaders.md#checks)) |
| `hud` | `hud.kit` | every kit HUD (or `target`) in every state and screen mode over the kit's synthetic map, as `h2 hud sheet --synthetic` checks them (`hud_kit::check::all`): `hud.kit.<check>` errors, and a note for each check the synthetic map cannot run |
| `markers` | `markers.check` | the open map's markers (`api/markers_check.rs`): `markers.area.invalid` (error), `markers.hill.corners_and_area` (error), `markers.area.no_floor` and `markers.area.overlap` (warnings, the second naming the pair); no map is no findings |
| `encounters` | `encounters.check` | the open level's squads, spawns, zones, areas, firing positions and orders against its AI pathfinding (`api/encounters.rs`, `content_check`): `encounters.<code>` for each finding of [encounters.md](../encounters.md#checks), the element as `target` (`squad:0`, `position:0/3`, `level`; `target` keeps those it starts); skipped with no map or no encounters |
| `creatures` | `creature.list` | the open level's flocks (`api/creatures.rs`, `content_check`): `creatures.flock` (a warning) for each thing that keeps one from doing in the game what it says ([creatures.md](../creatures.md#the-flock-pane)), `flock:<index>` as `target`; skipped with no map or no flocks |
| `stage` | `stage.run` | the last `stage.run`'s failed checks (`api/stage_checks.rs`, `check`): `stage.<check>` errors (`stage.lit`, `stage.loud`, ...), an advisory `stage.golden` a warning, the run's content as `target`. It never starts a game: with no disc, no `h2` image or no own game running it is skipped with why ([agent-api-workspace.md](agent-api-workspace.md#the-content-stage)) |

A check is a row of `CHECKS`: `ContentCheck { area, name, run }`,
`run` being `fn(&mut App, Option<&str>) -> Result<Vec<Finding>,
String>`.

## Announcer

`voice.say`, `voice.list` and `voice.commit` (`api/voice.rs`, over
`app/announcer.rs`) make announcer lines from text with a Fish Audio voice.
The design, the key and the steps are in [announcer.md](../announcer.md).

**`voice.say {text, voice?, model?, speed?, out?, clip?, play?,
target_lufs?, fresh?}`** says `text` (at most 500 characters) in `voice`
(a Fish Audio model id; default `86126c4c4dad4911979556b4569802cd`), trims
the silence, measures the line against the open map's retail announcer
lines and brings it to their median loudness (`target_lufs` instead), saves
44.1 kHz mono 16-bit PCM under `<data root>/announcer`, and plays it
(`play` defaults to true). The same text, voice, `model` and `speed` reuse
the earlier file: `cached` is true and the service is not called, so no key
is needed. `fresh` asks again. It answers `file`, `raw` (the voice's own
file in the cache), `levels` and `raw_levels` (as `sound.measure`),
`trimmed_ms`, `gain_db`, `limited` (the -1 dBFS peak ceiling held the gain
back), `target` (`lufs`, `from`: `given`, `retail`, `our clips` or
`fallback`, and `why` when not retail), `verdict` (as `sound.measure`),
`playback`, and with `clip` a `ready` object: the checkout path
`content/announcer/<clip>.wav`, the `CLIPS` entry to add, and whether the clip
exists. With no key kept the error is `REFUSED`, its message
says to add the key with the exact command, and its `data` is
`{step: "add_key", service, command}`. A bad param is `INVALID_PARAMS`
before the service is asked; the service's errors and a silent line are
`FAILED`.

**`voice.list`** answers the voice source, the default voice, the voices
kept lines used, whether the key item exists (`key.state`: `present`,
`missing` with the command, or `unreadable`; the key is not read), the
cache's directory and size, and the lines most recently said. It asks
nothing of the service.

**`voice.commit {tag, package?, class?, from?}`** adds a saved line
(`from`, else the last one made, by `voice.say` or `voice.clone.say`) to
`package` (default the edit target; with none, Unsorted, `scratch`) as a `sound` item
that writes the `snd!` `tag`. The WAV is copied in unchanged and the
package's build encodes it, the way `import.sound` does (its reply). A `tag`
the game has is replaced on the levels that have it (`replaces`, `maps`) and
keeps its sound class (`class` is null); any other is a new line of class
`mission_dialog`. `class` says another, as there. A `from` inside a character's `dataset` or `model`
folder is `REFUSED`, and only a `.wav` is taken, so a dataset clip or a
weight file never reaches a package.

**`voice.commit {clip, from?, repo?, replace?}`** saves a standalone
`sound` item of class `mission_dialog` in the edit target. An explicit `repo` exports the WAV to
`content/announcer/<clip>.wav` in that checkout. Use `replace` to overwrite
an exported clip. The export's `next` field gives the steps for
`boot::medal_announcer::CLIPS` and Git. `clip`, `repo` and `replace`
are refused with `tag`.

## Voices

`voice.characters`, `voice.dataset.build`, `voice.dataset.status`,
`voice.inventory`, `voice.clone.train`, `voice.clone.say` and the batch (`voice.say_batch`,
`voice.batch.status`, `voice.batch.run`, `voice.batch.save`) (`api/voice_clone.rs`; new lines, below, `api/voice_newline.rs`; over
`app/voices.rs` and `app/announcer.rs`) clone a game character's voice from
the user's own disc and say new lines with it, all on this machine. The
design, the dataset, the sidecar and the models are in
[voice-cloning.md](../voice-cloning.md).

**`voice.characters {map?}`** lists the characters Studio knows: `id`,
`name`, the tag-path `rules`, how many dialogue sounds of the source's maps
(or `map`) they pick (`tags`), their `dataset` summary (or null) and
whether they are `trained`. `speakers` lists the groups the maps' dialogue
tags fall into (`kind: code` for the letters at the end of a tag name,
`folder` for the first folders under `sound\dialog\`) with a count and a
sample tag, to check the rules against. Nothing is decoded.

**`voice.dataset.build {character, paths?, maps?, asr?, min_ms?, max_ms?,
keep_radio?, limit?, max_permutations?}`** builds the character's dataset
under `<data root>/voices/<character>`: 24 kHz mono clips and
`manifest.jsonl`. `paths` (pieces of tag paths) replaces the character's
rules and allows a new id. It answers `kept`, `tags`, `decoded`, `dropped`
by reason (`too_short`, `too_long`, `silent`, `clipped`, `radio`,
`decode`) with a few `dropped_examples`, `maps_read`, `maps_failed`, the
`dataset` summary (`lines`, `usable`, `minutes`, `from_subtitle`,
`from_asr`, `pending_asr`, `no_text`, `lufs`, `peak_dbfs`), and `asr_job`:
the background transcription started for clips without a subtitle (`asr`
defaults to true). An unknown character without `paths` is
`INVALID_PARAMS`; no map read, or a job still running, is `REFUSED`.

**`voice.dataset.status {character?, job?}`** answers the `sidecar`
(`backend`, `state`: `installed`, `installing` or `missing`, `dir`,
`trains`), the latest `job` (or `job`'s) and the last few `jobs` (`id`,
`kind`: `install`, `transcribe` or `train`, `state`: `running`, `done` or
`failed`, `stage`, `done`, `total`, `text`, `log`, `result` or `why`), and
each built character's `dataset`, last `build` and `model` (`trained`,
`checkpoint`).

**`voice.inventory {game?, map?, character?, text?, ambiguous_only?, list?,
offset?, limit?, refresh?, wait?, detail?}`** (`api/voice_inventory.rs`,
over `app/voice_inventory.rs` and `voice/inventory.rs`) reports what the
sources hold for voice datasets, read only: every dialogue sound of the
open disc's maps and of the level store's Halo 1 and Halo 3 levels, cleaned
and paired as the dataset builder does it
([voice-cloning.md](../voice-cloning.md), "Inventory"). The first call
starts the read and answers `state: reading` with `progress` (`done`,
`total` maps, `map`, `elapsed_ms`); `wait` returns when it ends; `refresh`
reads again. Once read it answers `state: ready`, `read_at_ms`, `took_ms`
and the report:

| Field | Holds |
|---|---|
| `games[]` | `game` (registry key), `name`, `maps`, and the `total` fields for that game |
| `total` | `tags`, `clips`, `seconds`, `kept {clips, seconds}`, `text {subtitle, asr, pending, none}` (each `{clips, seconds}`), `alignment`, `coverage`, `dropped` |
| `alignment` | kept clips by their best match `exact`, `normalised`, `fuzzy`, `unmatched_clips`; `ambiguous_tags`; `subtitles`, `unmatched_subtitles`, `contested_subtitles` (claimed by several tags) |
| `coverage` | `paired_seconds`, `usable_seconds`, `by_seconds` (paired over usable), `paired`, `usable`, `by_count` |
| `dropped` | the cleaning's drops: `decode`, `silent`, `too_short`, `too_long`, `clipped`, `radio` |
| `maps[]`, `characters[]` | per map and per (game, character): `clips`, `kept`, `kept_seconds`, `subtitle`, `asr`, `pending`, `none`, `coverage` |
| `rows` | `{list, total, offset, limit, items}`: a page of `clips`, `ambiguous`, `unmatched_subtitles` or `unmatched_clips` |
| `maps_failed`, `filter` | maps that did not read, with why; the cleaning's bounds |

The filters (`game`: a key, a name or a word such as `ce`; `map`;
`character`: a voice id, `code:<speaker>` or `folder:<path>`; `text`:
`subtitle`, `asr`, `pending` or `none`) apply to the counts and the rows;
a subtitle has no character or text source, so only `game` and `map`
filter the subtitle counts.

`ambiguous_only` keeps the ambiguous tags and
contested subtitles and lists them: a tag row has its `candidates`
(`string_id`, `kind`, `score`), a subtitle row its `claimed_by` (`tag`,
`kind`, `score`). `limit` is 1 to 500 (default 50).

A clip row has `game`,
`map`, `tag`, `perm`, `id`, `character`, `duration_ms`, `state` (`kept` or
`dropped`), `dropped`, `text_from`, `match`, `candidates` and `ambiguous`.

No subtitle or transcript text is in the report; `detail {tag, perm?}`
adds that one clip's row with its `text`, `paired` string id and
candidates. A bad `list` or `text` is `INVALID_PARAMS`; no disc open and
no imported level is `REFUSED`. It writes nothing: no dataset, manifest,
transcript or cache file, no sidecar, no training.

**`voice.clone.train {character, steps?, min_minutes?, backend?}`** teaches
the voice from its lines that are fit to learn from, from the start, as a
background job, and says its lines with what that ends with. It answers
`{job, state: "running", lines, minutes}`. It is `REFUSED` under `min_minutes`
of speech (default 10), without a dataset, before the voice it starts from was
fetched, or while a job runs. `voice.teach.*` is the same with the points
heard and one of them picked (below).

**`voice.clone.say {character, text, reference?, speed?, out?, clip?,
play?, target_lufs?, fresh?, backend?}`** says `text` with the clone,
copying the delivery of `reference` (a dataset clip id, or a source tag
with an optional `#<permutation>`; default a subtitled line near 7 s), and
answers as `voice.say` does plus `engine: "clone"`, `character`,
`backend`, `model` (the backend, and the fine-tune's digest when there is
one) and the `reference` used (null for a cached line). `target.from` is
`character`: the median loudness of the character's own lines. Before the
model is installed it starts the install and is `REFUSED` with
`data.step: "install"`; without a dataset, or with no line that has text,
`data.step` is `dataset`. A model failure is `FAILED` with the sidecar's
message. To hear a committed clip in the game, `voice.commit` it and use
`game.audio` as for any announcer clip.

**`voice.say_batch {character?, rows?, lines?, file?, append?, wait?,
backend?}`** says many lines as the Voices window's **Say all** does, each
row as `voice.clone.say` says a line (cached, levelled, saved under
`<data root>/voices/<character>`, never played). `rows` is a list of
`{text, character?, clip?, tag?}` (`character` defaults to the batch's;
`clip` is the output name; `tag` a `snd!` path for the edit target
package), `lines` one row per line of a text (a tab splits an output name
from the text) and `file` a text file of at most 1 MB. The previous batch
is replaced unless `append`; while rows are queued or running it is
`REFUSED`. A bad param adds nothing. A row with a problem fails at once with
`why`; the others are queued. With `wait` the call returns when every row
has ended; without it the window's frames say one row each, so poll
`voice.batch.status`. It answers `added`, `queued`, `counts` (`idle`,
`queued`, `running`, `done`, `failed`), `active` and `rows`.

**`voice.batch.status {ids?}`** answers the same without asking the model:
each row's `id`, `text`, `character`, `clip`, `tag`, `state` (`idle`,
`queued`, `running`, `done`, `failed` with `why`), and once said its `file`,
`levels` (`lufs`, `peak_dbfs`, `duration_ms`), `verdict` and `cached`;
`saved` or `save_failed` after a save.

**`voice.batch.run {ids?, wait?, backend?}`** says the idle and failed rows
again, or `ids` (a done row too, asking the model again, not the cache).

**`voice.batch.save {ids?, repo?, package?, replace?}`** saves done rows
as `sound` items in the edit target or an explicit `package`. A row's
`tag` or `clip` identifies the item to add or update. A `tag` the game has is
replaced and keeps its sound class; any other `tag`, or a `clip`, is a new
line of class `mission_dialog` ([The batch](../voice-cloning.md#the-batch)).
A row with neither fails with a reason.

With neither a target nor a destination the rows go
to Unsorted (`scratch`), and the reply names it as `package`. An explicit `repo` exports untagged rows to
`content/announcer/<clip>.wav`, overwriting an exported clip with `replace`.
The reply contains `saved`, `failed` and each row's result.

### New lines

`voice.newline.*` (`api/voice_newline.rs`, over `app/new_line.rs`) is a new
line of the [Voice screen](../design/voice.md) as calls, so the assistant can do the whole flow
(for example, "give Johnson a new line when the player enters zone X"): pick
the voice, set it up once, write the line, make takes, audition, keep. It
is one path with the screen ([voice-cloning.md](../voice-cloning.md), "New
lines"); a draft started by a call shows there and the other way round.

| Method | Step |
|---|---|
| `voice.newline.voices {tag?}` | Each character with its state: `not trained`, `training` (its setup runs; `detail` and `setup.line` read `Step 3 of 4: ...`) or `ready`; `suggested` is the voice a `tag` maps to. Read-only |
| `voice.newline.setup {character, train?, min_minutes?, backend?, wait?}` | The one-time setup: dataset from the open disc, the Whisper's text, the local model, the fine-tune (`train` false stops before it). One job at a time; a failed chain starts again from the top. `wait` blocks until it ends. A chain that did work ends with `sample`, a first line said in the new voice; a stopped one gives `reached` |
| `voice.newline.cancel {character}` | Stops a running setup: the dataset build before its next map, a transcription before its next batch, a fine-tune at once (its sidecar is killed); the shared model's install runs on. The step becomes `cancelled` |
| `voice.newline.start {tag?, character?, context?, text?}` | A draft. `tag` is the game sound it goes beside; the character defaults to the voice its path maps to |
| `voice.newline.write {draft, context?, count?}` | Asks the assistant for variants of the scene `context`. REFUSED when nobody answers there. The assistant is sent the character's name, the scene and the tag's path: never a dataset line or audio |
| `voice.newline.offer {draft, lines}` | The variants (the assistant's answer, or an agent's own): 1 to 12 lines of up to 500 characters; a draft with no text takes the first |
| `voice.newline.pick {draft, variant? \| text?}` | The variant (1 based) or text to say |
| `voice.newline.set {draft, character?, context?, text?, like?, speed?, takes?, picked?, name?, replaces?, class?, words?, subtitle?, lips?}` | Changes a draft. How it is said: `like`, a real line whose way of saying it is copied; `speed`, 0.5 to 2; `takes`, 1 to 6. What the kept take becomes: `name`, or `replaces`, the game sound it is heard in place of; `class`; whether its `words` are a subtitle, and `subtitle` when that is not what is said; `lips`, from the `sound` or `shut`. What is left out stays, and an empty string is the draft's own again. Everything is read before anything is changed |
| `voice.newline.generate {draft, text?, takes?, retake?, backend?, wait?}` | As many takes as the draft asks for, three at first, said one after another away from the window (`wait` runs them, `voice.stop` ends them). With no `like`, each is from another dataset reference at its own pace. The same words again are new takes. REFUSED when the voice has no dataset or nothing here can speak for it; a take that fails fails alone with `why` |
| `voice.newline.say_all {character, wait?}` | Takes for every draft of the voice that has words and no take |
| `voice.newline.status {draft?, waveform?}` | Drafts, takes (`state`, `file`, `levels`, `verdict`, and with `waveform` n the peak envelope as n `[low, high]` pairs) and the setup chains. Read-only |
| `voice.newline.play {draft, take}` | Plays a done take (the audition) |
| `voice.newline.keep {draft, take, subtitle?, tag?, package?}` | The take's WAV becomes a `sound` item with a new tag beside the draft's sound (or `sound\dialog\<character>`), or in place of the one it `replaces` on the levels that have it, with its class and lip movement; its subtitle and `made` (`{by, voice}`: who made it) go to the package's `dialogue/new-lines.json`. With no package, Unsorted (`scratch`). The owner's Accept is not involved |
| `voice.newline.batch {lines? \| csv? \| file?, character?, tag?, context?, takes?, wait?}` | One draft with takes for each row. CSV rows are `text`, `text,tag` or `character,text[,tag]`, with an optional header and quoted fields. Rows are read before anything is made; a row the voice cannot say is in `failed` |
| `voice.newline.discard {draft}` | Drops a draft |

```text
voices -> setup (once; cancel stops it) -> start -> write -> offer -> pick -> set -> generate -> status {waveform} -> play -> keep
```

### The Voice screen

The rest of the [Voice screen](../design/voice.md) (`api/voice_screen.rs`).
`voice` is an id of `voice.state`; where it may be left out it is the one the
window shows.

| Method | Does |
|---|---|
| `voice.state {voice?}` | With no `voice`, each one: `name`, `lines` on the level that is open, `made`, `own`. With one, its steps (`find`, `listen`, `teach`, `say`), each with its `state` (`done`, `running`, `waiting`, `warning`), its words, how far it is, and its `actions` with the `call` that does each and `off`, why it is refused; what is set about it (`cast`), what this Mac keeps of it (`kept`), `made_by`, `ready` and `why`. Read-only |
| `voice.read {voice, levels?}` | Finds its lines on the `open` level or on `all`, as a job |
| `voice.listen {voice}` | Writes down what it says in the lines with no words, as a job |
| `voice.stop {what?, draft?}` | Stops the `takes`, the `job`, the `sound`, or `all` |
| `voice.lines {voice?, shown?, find?, limit?, measure?}` | What waits to be said, what it made (`from` says that it was made, and which package has it) and its real lines. `shown` is `all`, `real`, `made`, `to say` or `no words`. `measure` reads that many real lines for their length. Read-only |
| `voice.line.play {voice?, kind, id}` | Plays a row of that list |
| `voice.compare {draft, take, line?}` | Plays a real line and then the take |
| `voice.made.open {voice, id}` | Puts a made line back as a draft with its take |
| `voice.made.remove {voice, id}` | Deletes a made line from this computer. The copy in a package stays |
| `voice.cast.set {voice, name?, ends?, folders?, language?}` | What is set about a voice: how the names of its lines end, folders besides, the language it is listened to in. An empty one is the game's own again |
| `voice.cast.add {name, ends?, folders?, language?}` | A voice of the user's own |
| `voice.cast.remove {voice}` | Takes it off the list. Its files stay in `dir`. Refused while a step of its set-up runs |
| `voice.view {voice?, pane?, shown?, find?, all?, kind?, id?, draft?}` | What the window shows, changed first by what is given. `pane` is `lines`, `setup` or `teach` |

### Teaching a voice

[Teaching a voice](../design/voice-teach.md) (`api/voice_teach.rs`).

| Method | Does |
|---|---|
| `voice.teach.state {voice?, lines?}` | `state` (`no model`, `choosing`, `learning`, `stopped`, `done`), the `step` of `steps`, the time `left`, why it cannot start (`off`) or failed, what is `ready` against what it needs, the three lines it says, what was `kept`. `lines` lists its lines, each with `on` and `why` |
| `voice.teach.set {voice?, line?, on?, say?, steps?, every?}` | Ticks a line or leaves it out, changes one of the three lines (`{n, words}`), or the numbers (0 is as many as fit the lines). Each is one step of Undo |
| `voice.teach.fetch {voice?}` | Fetches the voice every other starts from, 701 MB, as a job. `job` is null when it is here |
| `voice.teach.start {voice?, again?}` | Learns from the ticked lines, or goes on from where it was stopped; `again` starts over |
| `voice.teach.stop {voice?}` | Stops the learning, or the fetching. Both go on later |
| `voice.teach.keep {voice?, step?, kept?}` | Uses the point after `step` (the newest when not given), or one that was `kept` before, for new lines |
| `voice.teach.remove {voice?, kept}` | Removes one that was kept |
| `voice.samples {voice?}` | The three lines at each point as files, and the real line they copy |
| `voice.samples.play {voice?, step?, n?, real?, line?}` | Plays line `n` after `step`, after the real one unless `real` is false; or a line it learns from |

## Look

`look.*` turns the accepted key concept into the level's default
materials and its sun and fill (`crates/apps/studio/src/api/look.rs`,
`src/app/look.rs`, `src/look.rs`, `src/look/light.rs`;
[concepts.md](../concepts.md#material-look),
[Lighting](../concepts.md#lighting)). The socket
measures, suggests, stages and generates the exact patch. Confirming each
outline and Accept are the owner's, in History on a
`look_proposal` item; nothing reaches the package before.

| Method | Params | Answers |
|---|---|---|
| `look.measure` | `map?`, `set?` (must be the chosen set), `swatches?` `[{brush, role, polygon}]` (painting pixels) | `{map, set, key, view, painting, pinned, measured: {registered, why, frame, regions, swatches, local_version}, roles: [{role, from, colour, ranked, missing_swatches}], light, swatches: {from, known, recipe}}` |
| `look.suggest` | `map?`, `set?`, `swatches?` | `{look: {defaults, swatches, sun?, fill?}, roles, light, unassigned, skipped, swatches}` |
| `look.draft` | `map?`, `set?`, `look` `{defaults: {role: material \| {material, reason?, region?}}, swatches?, sun?: {azimuth, elevation, color, intensity, reason?}, fill?: {color, intensity, reason?}}` | `{draft, digest, rows, look}` |
| `look.generate` | `draft` | `{id, state, patch, conflicts, impacts, light, skipped, confirm, confirmed, unconfirmed, files, look, renders: {before, after, painting, outlines}, review, receipt}` |
| `look.result` | `id` | as `look.generate`, with `state` `ready`, `accepted` or `discarded` and Accept's `receipt` |
| `look.accept` | `id` | always `REFUSED` (`data.error` `look.owner`): Accept is the owner's |
| `look.discard` | `id` | `{id, state: "discarded", written: []}` |

| Refusal | When |
|---|---|
| `REFUSED`, `data.error` `look.no_key` | no `concepts/chosen.yaml` with a key, or `set` is not the chosen set |
| `REFUSED`, `data.error` `look.stale` | the block-out's geometry changed since the set (its passes draw differently); the key's files changed since a draft |
| `REFUSED`, `data.error` `look.rows` | a staged look's rows: an unknown role, a material that is not `starter/` or does not resolve, a role no qualified region shows, a pick outside the role's five nearest without a `reason` and a qualified `region`, a bad swatch, a `sun` or `fill` value out of range (by field, `sun.elevation`; the ranges of [blockout.md](../blockout.md#mood)) or one the key did not measure without a `reason`, or a field this flow does not write (`overrides`, `mood`, `sky`, `fog`, `lights`, `bitmaps`, `props`, `suggestions`, each with why) |
| `REFUSED` | a set file whose digest is not the one `set.yaml` pins; a candidate that does not build; a look that changes nothing |
| `INVALID_PARAMS` | an unknown draft or proposal |

A region is `qualified` or carries `skip`: `not registered`, `occluded`,
`tiny`, `insufficient outline`, `insufficient evidence`, `texture-heavy`,
`shifted`, `outline mostly unsupported` or `too few samples`. A conflict
is `authored` (set by hand before any look), `hand_edit` (changed or
deleted since the last look's receipt) or `suppressed` (it would repaint a
face that follows a kept value). A hand-set `mood.sun` or `mood.fill` is
a conflict the same way.

`light` is the key's measured light (`look-light/1`):

| Field | Is |
|---|---|
| `role`, `from` | the role measured and its qualified regions |
| `lit`, `shade` | each side's `pixels`, `colour`, `linear`, `ndl`, `up` |
| `ratio` | the sun's brightest channel over the fill's |
| `sun`, `fill` | the proposed values, the fields of [blockout.md](../blockout.md#mood) |
| `kept` | `sun.azimuth`, `sun.elevation`, `sun.intensity` |
| `abstained` | `null`, or why (then no `sun` or `fill`) |
| `sky_tint` | the top quarter's background colour, or `null` |

The sun keeps the document's
direction and intensity. `sky_tint` is a tint only: a sky is set by hand in
`blockout.yaml`'s `mood.sky`. A patch row for `mood.sun` or `mood.fill`
carries the whole value as an object.

```sh
h2 studio look.measure '{"map":"quarry"}'
h2 studio look.suggest '{"map":"quarry"}'
h2 studio look.draft '{"map":"quarry","look":{"defaults":{"floor":"starter/forerunner_floor","wall":"starter/human_concrete"}}}'
h2 studio look.generate '{"draft":1}'
h2 studio review.add '{"kind":"look_proposal","title":"Quarry look","note":"floor and wall from the key","target":{"look_proposal":"<id>"}}'
```

Tested by `crates/apps/studio/src/api/tests/look_tests.rs` and `crates/apps/studio/src/look/tests.rs`.
