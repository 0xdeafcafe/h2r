# The editor's agent API: assets and media

Status: Built. Code: `crates/apps/studio/src/api`, `crates/apps/studio-proto/src`. Tests: in-source unit tests.
Switch: `H2_STUDIO` (the socket path).

[Method index](agent-api-methods.md).

| Namespace | Methods |
|---|---|
| `upscale` | [Larger pictures](../design/upscale.md#studio-api) on desktop. `estimate {scale?, network?, kinds?}`, `start`, `status`, `stop`, `enable {enabled}`, `exclude {tag, exclude}`, `compare {view, line?, ready?, zoom?}` |
| `sound` | `read {tag, range?, permutation?, bins?}`, `play {tag, range?, permutation?, from_ms?}`, `stop`, `measure {tag \| clip \| path, range?, permutation?, class?, limit?}` ([Content checks](agent-api-media.md#content-checks)) |
| `ui` | `palette {query, run?}`, `screens`, `pick {screen, state \| retail}`, `press {input}`, `widgets`, `render {out}`, `select_folder {folder \| root}`, `sheet {folder?, root?, states?, columns?, out?}`; the shown screen's edits, of our screens or a retail one: `select {id?}`, `move {id, dx, dy}`, `set_rect {id, rect}`, `set_text {id, text}`, `revert {id?}`, `undo`, `redo`, `edits`, `save`, `animate {phase, frames?, out?}` ([ui-builder.md](../../../extensions/game/ui-builder.md#editing-in-the-editor)); `check {screen?, state?, aspect?}` ([Content checks](agent-api-media.md#content-checks)) |
| `card` | `list {store?}`, `render {level, camera?, out?, size?, store?, discard?}`: Halo 1 levels' menu pictures, built from the tag store and drawn from their card cameras at 880x828; `NO_GPU` with no renderer ([level-cards.md](../../../games/h1/level-cards.md)) |
| `fx` | `read {tag}`: an `effe`, `prt3`, `deca`, `sky `, `lens` or `ligh` as its Studio tab shows it, each value with its `tag.set` path (an effect's events with `start` and `end`, parts, systems and emitters; a particle's curves and sprites; a sky's fog and lights with their direction), or a scenario's placed decals ([rich-editors.md](../rich-editors.md#effects-particles-decals-and-sky)) |
| `effect` | `timeline {tag}`, `item {tag, item}`, `edit {tag, edits, run?}`, `copy {tag, items}`, `paste {tag, at, template?}`, `start {tag, template}`, `fit {tag, at, shape}`, `kinds`, `fire {tag, at, forward?}`: an `effe` as items on a line of time with their curves ([Effects and shaders as documents](#effects-and-shaders-as-documents)) |
| `shader` | the slots of a `shad`: `read`, `set`, `preview`, `code`, `override`, `push`, `revert` (below); as nodes and wires: `view {tag, lod?}`, `edit {tag, edits, run?}`; shaders of our own: `graph.new {template?, name?, object?}`, `graph.open {path}`, `graph.list`, `graph.read {graph}`, `graph.edit {graph, edits, run?}`, `graph.undo {graph, redo?}`, `graph.tidy {graph, nodes?}`, `graph.copy {graph, nodes}`, `graph.kinds {words?, gives?, takes?}`, `graph.compile {graph, show?}`, `graph.render {graph, show?, shape?, object?, material?, size?, time?, yaw?, pitch?, out?}`, `graph.save {graph, path?}`, `graph.close {graph, discard?}` ([Effects and shaders as documents](#effects-and-shaders-as-documents)) |
| `font` | `list {disc?, path?}`, `read {font?, units?, text?, out?}`, `glyph.set {unit, pixels? \| png?, advance?, x_offset?, y_offset?, kerning?}`, `import {ttf?, size?, range?, italic?}`, `save {out}`: Halo 2's packed fonts (files under `maps/fonts`, not tags), a glyph's pixels and metrics, the kerning table, a TTF or OTF import and the italic slant ([fonts.md](../fonts.md)) |
| `controls` | `list`, `open`, `read`, `new`, `set`, `delete`, `undo`, `discard`, `preview`, `save` for [Cursors and buttons](#cursors-and-buttons) in the working package |
| `strings` | `list {tag?, language?, query?, limit?, offset?}`: every `unic` string of the open map by name and language, with the write target's overrides laid over; `set {id, language, text, package?}`, `reset {id, language, package?}`: override a string in a package's `strings` item, or take the override out ([rich-editors.md](../rich-editors.md#strings)) |
| `hud` | `list {map \| package}`, `read {hud, state}`, `set {hud, widget, field, value, merge}`, `move {hud, widget, x, y, mode, merge}`, `render {hud, state, out}`, `check {hud, state}`, `save_as {path}` |
| `geometry` | `list {model?}`, `open {target}`, `close {target?}`, `read {target?}`, `check {target?}`, `survey {map?, bsp?, box?}` (each material's surface area and share, for the visual bible: [Reference cards](agent-api-media.md#reference-cards)) |
| `check` | `run {what?, target?}`: every content check in one list ([Content checks](agent-api-media.md#content-checks)); `sweep {kind, subject, over?, tier, views?, out?, workers?}`, `sweep.result {id, wait_ms?}`, `sweep.kinds`: one check over many items as a job ([agent-api-sweep.md](agent-api-sweep.md)) |
| `image` | `generate {prompt, references, bitmap?, image?, size?, alpha?, out?, from?, review?, brief?}`, `result {id?}`, `apply {id}`, `accept {id, save?}`, `discard {id}`: a picture made for a bitmap image from a prompt and the references the user picks ([Generating images](agent-api-media.md#generating-images)) |
| `review` | `add {kind, title, note, target, image_job?}`, `list {state?}`, `get {id, open?}`, `resolve {id, verdict, comment?}`, `wait {id \| any, after?, timeout_ms}`: work left for the owner's verdict in History ([Reviews](agent-api-media.md#reviews)) |
| `mesh` | `mode {mode}`, `select {ids, op \| all \| none \| invert}`, `transform {translate \| matrix, pivot?, merge?}`, `ops`, `apply {ops}`; each with `target?` |
| `reference` | `list {faction?, kind?, state?, use?, dir?}`, `read {id, dir?}`, `check {id?, dir?}`, `capture {id, only?, dir?}`, `sample {path, regions?, palette?, picks?}`, `measure {id, key, value, unit, source, method, capture?, region?, note?, dir?}`, `brief {for, cards?, plan?, budget?, allow_proposed?, faction?, index?, freeze?, dir?}`, `sources {query?, file?}` ([Reference cards](agent-api-media.md#reference-cards)) |
| `model` | `list {group?}`, `read {tag, variant?}`, `render {tag, view?, variant?, character?, biped?, pose?, hands?, size?, camera?, out?}`, `check {tag, variant?}`, each with `map?` and `pogo?` ([Models and customisation](agent-api-models.md#models-and-customisation)); `setup.read {tag}`, `setup.set {tag, ...}` ([The Model tab](agent-api-models.md#the-model-tab-setup-player-and-port)); `colors`, `emblem` (planned) |
| `anim` | `list {tag}`, `pose {tag, animation, frame?, overlay?, model?, size?, out?}`, `read`, `new`, `duplicate`, `key`, `nodes {doc, query?, filter?}`, `key_pose {doc, frame, nodes?, channels?, model?}`, `keys {doc, op, from, to?, by?, at?}`, `check`, `save`, `retarget`, `import` ([Model poses](agent-api-models.md#model-poses)); `play {tag, animation?, frame?, ...}`, `sample {tag, ...}`, `port {from, to, animations, map?, labels?, save?}` ([The Model tab](agent-api-models.md#the-model-tab-setup-player-and-port)) |
| `pose` | `open {character?}`, `get`, `set {node, rotation?, angles?, translation?, select?}`, `reset {node?}`, `mirror {node?}`, `undo {redo?}`, `presets`, `preset.save {name}`, `preset.apply {name}`, `preset.delete {name}`, `clips {query?}`, `clip.apply {name}`, `mouth {weight}`, `lipsync {sound, at_ms}`, `render {path?, size?, view?, background?, light?, renderer?}`, `lights`, `light {preset?, ..., save_as?}`, `background {kind?, colour?, floor?, wall?, floor_shown?, shadow?, sky?, reset?}`, `skies {query?}` ([The Pose page](agent-api-pose.md)) |
| `custom` (planned) | `list`, `set` |

Notes on some:

- **Shaders.** `shader.read {tag, time?}` reads a `shad` as the Material screen shows
  it ([rich-editors.md](../rich-editors.md), "Shaders"; `api/shader.rs`):
  the template, the level of detail shown (0) and how many there are, the
  bitmap, colour and vector slots of the compiled postprocess (each with
  its `tag.set` path, value, and `used_by`: the layer, pass,
  implementation and register or stage the template's binding puts it
  in), the animated properties (each with the `path` of its function
  curve, which `function.read`, `function.set` and `function.sample`
  take, the kinds of target it drives, a `refusal` when it drives a
  target the layer plan does not animate, and its `value` at `time` on
  the preview clock or `no_value` with the reason, such as a missing
  object function, an invalid period or a wave requiring an engine table), `time` and `clock_length`,
  the passes per layer, `names_known` (false until the template's parameter names are
  read), `read_only` and the bindings that did not read (`refusals`).
  `shader.set {tag, slot: {kind, index}, value}` writes one slot: the
  `tag.set` at the slot's path with the same value, one undo step,
  refused as `tag.set` refuses. Both methods return `REFUSED` when the
  slot's bytes lie outside the shader's own payload. Use
  [`asset.fork`](agent-api-workspace.md) with the slot's `path` to give the
  shader an independent, map-scoped edit. A slot past the shader's is
  `INVALID_PARAMS`. `shader.preview {tag, shape?, object?, rig?, tile?, size?, time?, out?}`
  draws the shader alone on a sphere (the default), a flat square
  (`quad`) or an object tag's model, unlit, to a PNG outside Git; it
  answers `passes_drawn`, each left-out layer in `refusals` with its pass
  count and reason, `base` when layer 3 draws nothing, and
  `covered`, the pixels that differ from the background. For an object,
  the shader is drawn only on the model's materials that are it, and
  `coverage {materials, painted, total, test_shape}` gives their indices
  and the triangles of the default variant drawn with the shader, out of
  all of them (`app::shader::Picture::coverage`). With no matching
  material, `materials` is empty, `test_shape` is true and the shader lies
  over every face. A matching material that draws no triangle is
  `REFUSED`. `coverage` is null for `sphere`, `quad` and a Halo 1 shader.
  `time` (0 to 86400 seconds, default 0) is the preview
  clock: the answer repeats it and lists each animated property's value
  there in `animation`. The drawn layer passes use the pixel constants,
  vertex constants and vertex defaults sampled at that time. A bitmap
  frame change or a missing texture-transform input appears in `refusals`.
  `rig: "neutral"` (with `shape: "quad"`, a square `size`, default 256 by
  256) draws the square square-on through an orthographic camera, lit by
  nothing (Flat), `tile` world units across (default 1), so swatches compare
  between cards; the answer adds `rig` (`id`, `lighting`, `projection`,
  `exposure`, `tile`), `texels_per_wu` (the base map's width in texels over
  `tile`; the base map is mapped once over the square, so the shader's own
  repeat scale is `shader.read`'s) and `sha256` of the PNG.
  With no renderer `png` is null and the counts
  still answer. A tag of one of Halo 1's nine shader groups answers with
  its family's look in `h1` (`group`, `family`, `placeholder`, `slot`, `sort`,
  `blend`, `fade`, `depth_write`) and no picture (`png` null): the level draws it in the
  world pass, and a group still on the placeholder is one `refusals` row
  ([h1-shaders.md](../../../engine/native-render/h1-shaders.md#checks)).
  `shader.code {tag, pass?, implementation?}` reads one pass's programs
  as text (`native_view::code`, the Material screen's Code pane): `pass`
  counts the passes across the layers of the first level of detail in
  layer order (default 0), `implementation` picks one of the pass's
  (default 0). The answer gives `passes`, `layer`, `pass_in_layer`,
  `pass_tag`, `implementations`, and for `vertex` (the world
  classification, `classification: "world"`) and `pixel` each
  `{listing, wgsl, warnings}`: the disassembly, the WGSL the translator
  makes of it and the translator's warnings. A state program has its
  listing, a null `wgsl` and the refusal in `warnings`; a program that
  does not decode has a null `listing` too. A pass or implementation the
  shader lacks, or a tag that is not a `shad`, is `REFUSED`. It reads
  with the document's edits and writes nothing.
  `shader.override {tag, pass?, implementation?, text?}` reads or edits the
  WGSL of a pass's program (slice S5; `app::shader_override`): `base` is the
  vertex and pixel programs linked into one module (`vs_main`, `fs_main`;
  default options), `text` the draft (a string sets it, null discards it),
  `check` the draft as the game parses it (`{ok: true}`, or `{ok: false,
  error, line, column}`; null with no draft), `edited` whether it differs
  from `base` and `pushed` the overrides sent from it, each
  `{program, file, state, why}` with `state` one of `queued`, `sent`,
  `loaded`, `refused` and `reverting`. `shader.push {tag, pass?,
  implementation?, program, dir?}` queues the draft as the override of the
  game program `program` (16 hex digits from `render.programs`): a missing
  or unparsable draft is `REFUSED` with its line; the link then writes
  `<program>_studio.wgsl` in `dir` (default the game's default override
  directory on this machine) and calls `render.reload {dir}` on the paired
  game. Not paired, or a game without `render.reload`, ends as `refused` and
  writes no file. `shader.revert {tag, pass?, implementation?, program?}`
  queues deleting the pass's pushed files (or the one `program`) and the
  same reload; a program with no override pushed from here is `REFUSED`.
  An override changes the game's renderer only; nothing is written into a
  map.
- **Curves.** `function.read {tag, path}` reads the function blob a
  `view=function` data field points at
  ([rich-editors.md](../rich-editors.md), "Curves"; `api/curves.rs`):
  the type word (`identity`, `constant`, `transition`, `periodic`,
  `linear`, `linear_key`, `multi_linear_key`, `spline`, `multi_spline`,
  `exponent`, `spline_2`, `unknown_<byte>`), whether it is ranged, the
  two sub-type bytes (set 0's and set 1's wave or shape), the output
  range, the blob's length, and `sets`: the two sets' typed values, the
  words the engine's evaluator reads named as the curve editor's
  handles (`shape`, `from`, `to` for a transition; `wave`,
  `frequency`, `phase`, `minimum`, `maximum` for a periodic; `slope`,
  `intercept`; `base` and three `keys` of `value`, `position`,
  `inverse_span`; `points` and `coefficients`; `minimum`, `maximum`,
  `power`; a constant's, type 6's and type 8's words as `words`; `{}`
  for identity), null for a type with no layout. `editable` is false
  and `read_only` says why for a type the game evaluates as 0 or a
  tag that may not be written. `function.set {tag, path, type?,
  ranged?, range?, stops?, sets?}` edits the curve as one undo step through the
  Tags tool's own command: `type` changes the type (any of `identity`,
  `constant`, `transition`, `periodic`, `linear`, `linear_key`,
  `spline`, `spline_2`, `exponent`), rebuilding the blob at the new
  type's `blob_len` with defaults (`Function::with_kind`: a transition
  from 0 to 1, a periodic cosine of one cycle, a line of slope 1, a
  ramp, a cubic that is `t`, an exponent that is `x`, a constant of 0,
  the flags, output range and unread header bytes kept) and writing it
  as a resize of the data, so a longer blob grows the tag only when
  growth is on and is refused by name when it is off; `sets` in the
  same call apply to the new type. `ranged` turns the second
  set on or off, `range` sets the output range, and each set object's
  keys present are written (its `shape` or `wave` writes the header
  byte, as the dialog's picker rows do); the answer is the new
  `function.read`. A change to a type the game evaluates as 0 (`multi_linear_key`,
  `multi_spline`, an unknown byte) is refused, and so is anything the
  Curves section refuses.
  For a direct-output colour property, `stops` supplies one hex value
  (`#aarrggbb` or opaque `#rrggbb`) per existing stop in
  `function.colours` order. A wrong count or invalid hex value rejects
  the entire edit. Direct-output modes refuse scalar `range` edits,
  and modes without packed stops refuse `stops`.
  `function.sample {tag, path, inputs, range_input?}` returns
  `{outputs}` from `Function::evaluate` itself (the ported engine
  evaluator) at each input, `range_input` blending the two sets of a
  ranged function (default 0, set 0); types the engine does not
  evaluate give 0. A path that is not a function curve field is
  `REFUSED`. `function.colours {tag, path, samples?}` reads the blob as a
  shader colour property (the engine's reader at `0x0013bc00`,
  `Function::output_colour` and `colour_stops`): `mode` (`grey`,
  `single`, `two`, `three`, `four`, `white`, from the flags' high
  nibble), `stops` as `#aarrggbb`, and `gradient`, `samples` (2 to 256,
  default 16) rows of `{at, colour}` over the input 0 to 1. The blob
  does not say it is a colour, so the caller picks the field.
- **Sounds on tracks.** `mix.*` opens, cuts, mixes, plays, measures and saves
  the sounds of the Sound screen, each change one step of undo
  ([the calls](../../../tools/sound-edit/sound-editor.md#the-agent-api)).
- **Sounds.** `sound.read` lists a `snd!` tag of the map the Tags tool
  shows: its header (`flags`, `class`, `class_name`, and `fields`: the
  playback row's `gain_db`, `gain_range_db`, `pitch_cents` and `distance`,
  null when the gestalt has none), every pitch range with its import `name`
  and its permutations (`name`, null when the map has no text for it, `encoded_bytes`, `chunks`, `gain_db`, `skip_fraction`), and for the permutation asked for (range 0,
  permutation 0 by default) its decoded `channels`, `rate`, `frames`,
  `duration_ms` and `bins` waveform columns of `[low, high]` 16-bit
  peaks, and its `mouth` curve. A permutation that cannot be decoded
  gives `refusal` in place of those (a codec stream without the game's
  executable says `This sound needs the game's executable to decode.`)
  or `error` (a bad length, a missing resource file); `mouth` is given
  either way, because the curve needs no executable. It also gives
  `playback`: whether something plays, which, `position_ms` and the
  `output`. `sound.play` plays a permutation from `from_ms` through the
  host's default audio output, opened on the first call, and returns at
  once; a refusal is `REFUSED`, no device or an unreadable resource
  `FAILED`. With `loop` (true, or `[start_ms, end_ms]`) it repeats the
  permutation or that part until stopped; with `replacement` it plays the
  last `sound.replace` of the permutation. With `package` and `source`
  instead of `tag`, it renders and plays the package WAV's current edit
  list; `permutation` selects an additional permutation and `loop: true`
  repeats it. A `sound.edit` or `sound.permutation` change refreshes an
  active draft loop from the beginning; a one-shot stops. Playback starts
  only on an explicit play call. `sound.stop` stops it. Audio already
  queued at the device can remain audible for under 60 ms.
  `sound.replace` puts a WAV or FLAC `file` (from `start_ms` to `end_ms`)
  in a permutation's place as a package patch (`package`, else the write
  target, else `scratch`): each permutation's WAV, a sidecar with
  `replace: true`, and a `raw` patch of the tag, which the package build
  writes over the sound in place as Xbox ADPCM. It answers `package`,
  `patch`, `files`, `permutations`, `duration_ms` and `mouth_ticks` (the
  new curve, when the sound's class speaks). `range` is the pitch range,
  and the others are written as they are. A sound whose other permutations do not decode here is `REFUSED` by
  name (rich-editors.md, "Replace a permutation"). `sound.mouth` reads one permutation's
  mouth curve from the sound's extra-info resource in the map's `ugh!`:
  `{ticks, curve}` with one aperture value, 0 to 1, per 30 Hz tick, or
  `curve: null` for an unvoiced permutation (the sound has no extra
  info, its descriptor index is negative, or the mouth entry is
  zero-length). With `curve` (one value 0 to 1 per tick, exactly the
  stored count), `from_sound` (`{gain?, smoothing?}`: the curve of the
  sound's own loudness), `revert` or `undo` (the last redraw of the shown
  map; no `tag` needed; the reply's `undone` names it or is null)
  `sound.mouth` redraws the curve in place: one undo step, shown by every
  read at once (`edited` is true while it differs from the file), saved
  with the map as a patch of those bytes in the raw data, the checksum
  aside. An unvoiced permutation is given its mouth by the same calls: as
  many values as the `ticks` of `lips.view`, saved in the package that is saved to and written by the level's build.
  `written` is `{ticks, changed, edited}`. It is `REFUSED`, by
  name, for a sound that can have
  no mouth ([why](../lips.md#a-line-without-a-mouth)), a curve of another
  length and a browsed map; `INVALID_PARAMS` for a value outside 0 to 1 or more than
  one of `curve`, `from_sound` and `revert`. The Lips screen
  draws the same curve and writes it the same way. `sound.face`
  is the face preview: the weight the curve gives `at_ms` into a
  permutation (the byte of that 30 Hz tick over 255, 0 past the end;
  the playhead by default while that permutation plays), or a `weight`
  given in place of the sound, and with `on` (an object, a biped) the
  object posed with its graph's `talk` overlay at that weight over its
  `idle`, answered as `anim.pose` answers and drawn to a PNG outside
  Git. `overlay` names another of the graph's animations in place of
  `talk`; a graph with no `talk` at `combat:any:any` or `any:any:any`
  is `REFUSED` by name. The
  executable comes from the source: the disc's `default.xbe`, or the one
  beside a loose map or folder (`H2_XBE` names another).
- **Lips.** `lips.view {tag?, range?, permutation?, at?, ...}` answers what
  the Lips screen shows of a line ([lips.md](../lips.md)): its `text`, its
  `words` (`{text, from, to, heard, pieces}`, a piece `{letters, shape, much,
  from, to}`), the `keys` of the curve, what drew it (`by`), `gain`, `softer`, `between`,
  what the level shows for it in each language (`shown`), the `speaker`, and
  `why` when it cannot be changed. Words and keys are in ticks, 30 a second;
  `at`, `length` and `repeat` are seconds. Its other parameters set what is
  looked at and picked: `play`, `loop`, `repeat`, `word`, `piece`, `keys`,
  `seen`, `show`. `lips.do {do, ...}` does what a press does, one step of Undo:
  `from_words`, `from_sound {file? | line?}`, `fit`, `revert`, `match_sound {lines?}`,
  `words {text}`, `word {word, from?, to?}`, `shape {word, piece, shape?,
  much?, from?, to?}`, `open {open, at?}`, `keys {keys}`,
  `between {shape:linear|smooth}`, `face_key {track:brows|blinks, at?, value}`, `face_keys {track, keys}`, `paste_keys {mouth?, brows?, blinks?}`, `unkey`,
  `finish {gain?, softer?}`, `speaker {who?}`. It takes the `tag`, `range` and
  `permutation` of `lips.view` too, else it works on the line shown. A take
  that came without a mouth has `by` `missing` until something draws it, and
  `given` true: its mouth is kept in the package. One whose mouth is in a
  shared cache has `copied` true: what is drawn is kept in the package, in a
  copy of the sound's mouths. A sound that can have none is
  `REFUSED` with the [reason](../lips.md#a-line-without-a-mouth). `lips.lines {find?, limit?}` lists the level's
  dialogue: `{tag, name, scene, who, seconds, text}`.
- **Motion capture.** `mocap.view {}` answers what the page shows
  ([mocap.md](../mocap.md)): the `step`, how the pictures stand (`view`), the
  `cameras` and what is read (`from`, `looking`), the `state` of a recording
  with its `seconds` and `frames`, what is seen of the person now (`sees`),
  the `takes`, the `clean` settings of the `take` in front and the `clip` it
  becomes: its `frames`, `guesses` and `plants`. `joined` is how it goes into
  the game, and `in_game` what comes of it on the last part: the clips either
  side, the `place`, `frames`, `bytes` and how far a foot `slides`. `off`,
  `try_off` and `put_back_off` say why a button is off. `working` is true
  while a change is worked out. `mocap.do {do, ...}` does what a press does: `open
  {name?}`, `rename {name}`, `step {step}`, `cameras`, `camera {id}`, `look
  {on}`, `video {file}`, `record`, `stop`, `discard`, `take {take}`, `best
  {take}`, `remove {take}`, `clean {set}`, `height {height}`, `looks_right
  {guess}`, `fix {part, at?, to}`, `unfix {part, at?}`, `trim_to_action`,
  `show {show}`, `seek {at}`, `play {on}`, `pictures {keep}`, `over {clip}`,
  `join {set}`, `yours {yours}`, `put`, `try`, `put_back`, `view {view}`. What
  would turn the camera on is `REFUSED`: `look {on: true}`, and `record` while
  it is off. So is `pictures {keep: true}`: only a person keeps theirs. A
  video is read while the window draws. Times are seconds from the start of the take. `tour.mocap {step?}`
  puts an invented take on the page of an isolated serve.
- **My face.** `face.view {}` answers what the page shows of the sound in
  front ([face-page.md](../face-page.md)), which `lips.view {tag}` puts there:
  the `step`, how the pictures stand (`view`, `blend`), the `cameras`, the
  `microphone` and what is read (`from`, `looking`), the `state` of a recording
  with its `seconds` and `frames`, what is seen of the face (`sees`), the
  `takes`, and of the `take` in front its `guesses`, its `settings`, its `words`
  and why it cannot go into the line (`off`). `reading` is true while a take is
  read. `plays` says what a line drives in the game and whether that is proven.
  `face.do {do, ...}` does what a press does: `step {step}`, `cameras`, `camera
  {id}`, `look {on}`, `video {file}`, `record`, `stop`, `discard`, `hush {on}`,
  `take {take}`, `best {take}`, `remove {take}`, `from {from, to, source,
  weights?}`, `slice {at}`, `right {at}`, `words_for_guesses`, `set {set}`,
  `words {text}`, `voice {voice}`, `only_open {on}`, `binding {binding}`, `put`,
  `play`, `go {at}`, `head {document, node, first?, model?}`, `view {view}`,
  `blend {to}`, `mirror {on}`, `points {on}`, `text {on}`. What would turn the
  camera or the microphone on is `REFUSED`: `look {on: true}`, and `record`
  while they are off. Stretches and guesses are in ticks of the take, 30 a
  second. `go` is in seconds. `tour.face {step?}` puts an invented take on the
  line in front in an isolated serve.
- **Short films.** `film.state {find?}` answers what the short film pages show
  ([short-film.md](../short-film.md)): the `film` with a number for every
  person, prop, shot, line and sound, the `shots` with when each starts and
  ends, the `draft` of a new one, and how far the `video` is. `find` lists
  people, props and sounds of the disc by the names `film.do` takes. A person
  is written `bipd:path`, or `bipd:path#variant` for one look of that body:
  Johnson is `bipd:objects/characters/marine/marine#johnson`. `draft {who}`
  takes a list of these, and `add_person {who}` the `who` of a row found.
  `film.do {do, ...}` does what a press does, and each change is one step of
  Undo; `all {edits}` makes several one step. `record` is `REFUSED`: only a
  person at the window turns the microphone on. `film.render {set?}` makes the
  video. Ask `film.state` until its `state` is `done` or `failed`.
- **Lipsync.** `lipsync.read` gives a voiced permutation's mouth curve as
  `keys` (`[{tick, value}]`: the fewest points whose lines redraw it
  within `tolerance`, default 0.02), the `shapes` each tick draws as
  (`closed`, `narrow`, `mid`, `open`), `ticks`, `hz` (30) and `edited`.
  `lipsync.set` redraws the curve from `keys` (the whole list) or one of
  `add` `{tick, value}`, `remove` (an index) and `move`
  `{index, tick, value}`; the write is `sound.mouth`'s, with its undo step
  and refusals, and the reply adds `written`. `lipsync.auto` draws the
  curve from audio with our own method: the permutation's (default), a
  WAV or FLAC `file`, or a said `line` of the Voices batch. It takes
  `gain`, `smoothing` and `phonemes` (default true; under 8 kHz, energy
  alone), and adds `method` (`phonemes` or `energy`) and the ticks per
  class (`silence`, `vowel`, `fricative`, `closure`). `lipsync.set`
  and `lipsync.auto` give an unvoiced permutation its mouth, and
  `lipsync.read` is `REFUSED` until one does; more than one edit, or a key outside 0 to 1,
  is `INVALID_PARAMS`. `lipsync.read` and `lipsync.set` take `actor` (a
  biped whose face the Lips screen shows for the sound; null or `""`
  goes back to the default) and answer `actor` `{tag, source}`, source
  `chosen`, `dialogue` (a `udlg` naming the sound that the biped's
  `dialogue_variants` name) or `path` (its name in the sound's path);
  `lipsync.read` lists `actors` (bipeds, and characters whose `unit` is
  one); `lipsync.set` with `actor` alone only chooses.
  `lipsync.face` writes the actor's head close up to a PNG outside Git:
  the mouth at the weight the curve gives at `tick` (or `at_ms`, default
  the playhead), or at a `weight` in place of the sound; `actor` (else the
  sound's), `overlay` (in place of `talk`), `yaw` and `pitch` (degrees,
  0 0 by default), `zoom`, `size` (default 1080 by 1080, drawn at twice that
  and filtered down), `cpu` (grey on the CPU), `out`. It answers `png`,
  `width`, `height`, `drawn`, `renderer` (`gpu` or `cpu`), `covered`,
  `actor`, `weight`, `tick`, `ticks`, `byte`, `voiced`, `drive`
  `{kind: talk|overlay|jaw|none, what, schematic}`, `base`, `framing`
  `{by: head_vertices|head_node|top, node}` and `notes`. The mouth moves
  over the rest pose. A separate hat or helmet is hidden when the selected
  head has its own geometry. A missing actor or a sound with no mouth
  ticks returns `REFUSED`. Combining `tag` with `weight`, a weight outside 0 to 1 or a zoom of 0
  or less is `INVALID_PARAMS`.
- **Music.** `lsnd.read` describes the Music view of an `lsnd` tag, including its `tracks`, each with its flags (and `flag_names`), gain, fades,
  alternate crossfade, `muted` and `soloed`, and its seven `pieces` in
  the engine's segment order. Each piece has its `sound`, `length_ms`
  and `source`: `decoded`, `swap`, or `schematic` with `why` (timed by
  `max_play_time`, silent in a play). The reply also has `details`, the
  `plan` and `spans`: every sound the engine would start under the plan,
  with `track`, `piece`, `start_ms`, `length_ms`, `overlay` and `fade`
  `[at_ms, over_ms]`. `alternate_at_ms` and `stop_at_ms` (default 30000,
  at most 180000) set the plan for the read. `lsnd.set` changes a
  track's `field` (`flags`, `gain`, `fade_in`, `fade_out`,
  `alternate_crossfade`, `alternate_fade_out`, or a piece set to a `snd!`
  path or null) as a tag write with an undo step. It also takes the
  remix: `swap` `{track, piece, file, start_ms?, end_ms?, crossfade_ms?,
  snap?}`, `unswap` `{track, piece}`, `mute` and `solo` (one boolean per
  track) and `plan`, and answers as `lsnd.read`. Each `swap` reads the
  file again, including when its path is already in use for the piece.
  `lsnd.play` mixes the
  plan as the engine sequences it and plays it, answering `output`,
  `rate`, `length_ms`, `sounds` and the `silent` pieces. `lsnd.save`
  writes the remix to a package: `raw` patches of the swapped pieces'
  sounds and `set` patches of the changed fields (rich-editors.md,
  "Music: looping sounds").

## Effects and shaders as documents

These calls read and edit an `effe`, a `shad` or a shader of our own whole,
as the documents of `effect-edit` and `shader-edit`
([effect-documents.md](../../../tools/effect-edit/effect-documents.md),
[shader-documents.md](../../../tools/shader-edit/shader-documents.md)). The
code is `api/effect.rs` and `api/shader_graph.rs`, over
`app/effect_edit.rs`, `app/shader_edit.rs` and `app/tag_record.rs`.

For a view of the document in `shell.capture`, these choices belong to
the page. They start no trial and make no package edit.

| Call | View |
|---|---|
| `world.tool {"tool":"place","browse_structures":true}` | Open the Structures shelf even when no local pack is installed |
| `world.tool {"tool":"place","inspect":"<key>"}` | Select a local cut from `structure.pack` in Properties without placing it |
| `shader.graph.new {"template":"metal","object":"<tag>"}` | Check the object before creating the graph. Use `shell.front` with `material:<graph>` to see the ball and that object |
| `shader.graph.read {graph}` | `template` names the starting template, including after saving and reopening. It is `null` for a blank start, a copy of a tag or a file without a recorded template |
| `shader.graph.select {graph, node, problems?, above?}` | Select and reveal a node from `shader.graph.read` and show its Properties when the graph is drawn. `problems: true` also opens the graph's Problems pane. `above` puts the preview above the graph, or in the pane beside it. Answers the graph and node numbers. Refuses an unknown graph or node |
| `tag.view {"tag":"<vehicle>","preview":"drive"}` | Expand the trial in Tag data. Also takes `damage` or `fire` for compatible tags. Use `preview.try` to start it |
| `tag.view {"tag":"<effect>","preview":"game"}` | Keep the timeline under the paired picture. Refuses a stale or different level. Use `local` to return to the local preview |

| What | Read | Edit | Undo |
|---|---|---|---|
| an effect tag | `effect.timeline`, `effect.item` | `effect.edit`, `effect.paste`, `effect.start` | the tag's own: `doc.undo` |
| a shader tag | `shader.view` | `shader.edit` | the tag's own |
| a shader of our own, a `.h2shader` file | `shader.graph.read` | `shader.graph.edit`, `shader.graph.tidy` | `shader.graph.undo` |

- **A batch is all or none**, and one undo step. A refusal names the edit:
  `edit 1: the effect has no event 9` (`REFUSED`, counted from 0). An edit
  that is not of a known form is `INVALID_PARAMS`.
- **A drag** sends `run`, a number of the caller's. Edits in a row with the
  same `run` are one undo step. Each `effect.edit` and `shader.edit` of a
  run starts from the tag as it was before the first, so it sends the whole
  move, not the last bit of it.
- **Only what differs is written** to the tag's draft, so the tag form, Save,
  the package and the paired game take these edits as they take `tag.set`. A
  list or a curve that needs more room needs map growth on. One that the map
  keeps once for several tags gets room of its own, which needs it too.
- **A tag an edit names has to be in the map.** Bring it in first with
  `tag.import`. `effect.timeline` lists the tags an effect names in `needs`.
- **Pictures.** `row` of an effect's item, and `rect`, `at` and `line` of a
  shader's nodes, ports and wires, are where to draw them, so a page and an
  agent see one layout. A wire's `line` is a list of curves of four points,
  one more than it has `bends`. `effect.item`'s `line` is the game's own
  curve.
- **`shader.graph.render`** draws a graph as it is now on a `sphere`, a `quad`
  or an `object` of the open map, on Studio's own device
  (`app/graph_picture.rs`), as the Material screen's Preview has it. The light
  and the sky are a plain room's, so it shows how the material behaves and not
  how a level lights it. On an object, `material` is the one it goes on, and
  the other parts are drawn with their own pictures. `show` is one output of a
  node alone.
- `effect.start` makes an effect over from a template. For a new one, copy
  an effect with `tag.new_from` first.
- `effect.copy` keeps its items until the next copy, for `effect.paste` in
  any effect. `shader.graph.copy` answers the clip, which the `paste` edit
  takes.
- `effect.fire` plays an effect once in the connected game, at a point,
  through the game's
  [`effect.play`](../../../extensions/agent/agent-api-input.md#effectplay).
  It is refused with no game, with a paused one, and with the game's own
  words where its level does not have the effect.
- An open shader graph is a tab of the window (`material:<number>`). Closing
  it, or quitting Studio, asks about its unsaved changes; `shader.graph.list`
  has `changed` for each.

## `fx.render`

- **Effects.** `fx.read {tag}` reads an effect, a particle, a decal, a sky,
  a flare or a light as `app::fx` reads it ([rich-editors.md](../rich-editors.md#effects-particles-decals-and-sky);
  `api/fx.rs`). `fx.render {tag, map?, effect?, time?, size?, yaw?, pitch?, distance?, background?, out?}`
  draws an `effe` or a `prt3` as the [Effect screen](../design/effect.md) draws it, to
  a PNG outside Git (default `fx/<name>_<time>.png` in the output folder;
  `app/fx/render_picture.rs`):

  | Param | Meaning |
  |---|---|
  | `map` | none or the shown map: that map with the document's edits, `tag` as `fx.read` takes it; another map of the open source: as on disk, `tag` as `group:path` or `path.group` |
  | `time` | the effect's clock in seconds; default its first burst |
  | `effect` | for a `prt3`: an `effe` to play it in; without it the particle is drawn alone, eight births across one life, side on |
  | `yaw`, `pitch`, `distance` | the orbit in degrees and world units; default the tab's angles, the distance fitted to the particles |
  | `size`, `background` | `[w, h]` 16 to 2048 (default 480 by 320); `dark` (default) or `light` |

  The answer gives `png`, `width`, `height`, `sha256`, `covered` (pixels
  off the background), `tag`, `map`, `edited`, `kind`, `effect`, `time`,
  `length`, `first_burst`, `framing` (`orbit` or `alone`), `camera`
  (`yaw`, `pitch`, `distance`, `fitted`, `eye`, `fov`), `particles`,
  `systems` (each drawn `prt3`: `births`, `template`, `blend`, `bitmap`,
  `sprites`), `refused` (each the game's particle path would not draw,
  `why` in words with the game's name), `warnings` (no particles at that
  time, parts that are not particles, a capped count, a picture of the
  background alone) and `approximations`. Without a GPU `png` is null,
  the systems are still built and a warning says why. A group other than
  `effe` and `prt3` is `REFUSED`.

## Cursors and buttons

`controls.list {}` gives the working package, cursor and controller names,
and 18 controls with `unit`, `name` and Unicode `code`. Use the same numbers
(0 to 17) for a tile and a physical control. Start with `package.target`
to choose where to save. With no target, saves go to Unsorted.

| Method | What it does |
|---|---|
| `controls.open {view?,set?,pressed?,unit?,both?,compare?}` | Bring the page forward. Choose `screen`, `headset` or `buttons` and a set by name. `pressed` picks the cursor state. `unit` picks the button. `both` shows both eyes and `compare` shows the controller table. |
| `controls.read {view?,set?,pressed?,unit?}` | Select without raising the page. Return the cursor's two hot spots, assignments and warnings, headset settings or every tile's picture source, Xbox fallback and physical binding. |
| `controls.new {view?,set?,name}` | Copy the named or selected set and select the copy. Give it its own character or device. Built-in sets are read-only. |
| `controls.set {view?,set?,pressed?,unit?,edit}` | Apply one edit to the selection. Omitted selectors keep the current choice. The table below lists the fields. |
| `controls.delete {view?,set}` | Remove the named custom set from the document. |
| `controls.undo {redo?}` | Undo one edit, or redo it with `true`. |
| `controls.discard {}` | Restore the saved document. Undo is available while you stay in the same package. |
| `controls.preview {view?,set?,pressed?,unit?,out}` | Write one PNG outside Git and return `path`, `width` and `height`. The picture is the desktop bake, headset art or rendered glyph. Xbox glyphs need the game's fonts. |
| `controls.save {}` | Validate and write all sets and headset settings together to the working package's `ui/controls.json`. |

Use one row per `edit` object. Reads and edits return the selection,
`package`, `revision` and `edited`. Errors explain which value to change.
A clipping warning can stay in a draft. It blocks Save and the affected
picture's bake until the hot spot or size fits.

| View | Fields inside `edit` |
|---|---|
| Screen | `name`, `size` (1 to 32 px), `hot` as `[across,down]` from 0 to 127, `same` to link both hot spots, `spartan` and `elite` to assign the cursor |
| Screen or Buttons | `png` with a picture file path to replace just the selected state or tile |
| Headset | `picture` (false for Dot), `cursor_deg`, `dominant_left`, `colour` as `[red,green,blue]` from 0 to 255, `ray_width_m`, `distance_m`, `width_m`. These settings cover the package. |
| Buttons | `name`, `device` (full controller name, case insensitive, or empty to disconnect the set) |
| Buttons | `copy` with another set's name, or `clear:true` to show Xbox until a picture is supplied |
| Buttons | `physical` and optional `device` swap two bindings. Swap sticks with sticks. Buttons, stick clicks and triggers can swap with one another. |
| Buttons | `listen:true` arms Pressed by in the window. `listen:false`, Escape or changing the selection stops it. |

For a page picture, follow `controls.open` with `shell.capture` in serve
mode. Use a separate output path for each view and size.

```text
controls.new {"view":"screen","set":"Covenant","name":"Violet"}
controls.set {"edit":{"elite":true,"hot":[9,9],"size":28,"same":true}}
controls.open {"view":"screen","set":"Violet","pressed":false}
shell.capture {"size":[1440,900],"out":"$OUT/cursors.png"}
controls.set {"view":"headset","edit":{"picture":true,"cursor_deg":1.6,"colour":[115,217,255],"dominant_left":false,"ray_width_m":0.004,"distance_m":2,"width_m":1.6}}
controls.open {"view":"headset","set":"Violet","both":false}
shell.capture {"size":[1440,900],"out":"$OUT/cursors-vr.png"}
controls.new {"view":"buttons","set":"PlayStation","name":"Arcade"}
controls.set {"unit":0,"edit":{"clear":true}}
controls.set {"unit":1,"edit":{"clear":true}}
controls.open {"view":"buttons","set":"Arcade","unit":2,"compare":false}
shell.capture {"size":[1440,900],"out":"$OUT/buttons.png"}
```

Replace `$OUT` with an absolute folder outside the checkout. Repeat each
capture with `"size":[1000,700]` and another file name. These examples
leave the edits unsaved.
