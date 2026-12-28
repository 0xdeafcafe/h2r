# The editor's agent API: the Pose page

Status: Built. The page's gaps are in [pose-studio.md](../pose-studio.md#rules-and-limits).
Code: `crates/apps/studio/src/api/pose/mod.rs` (`PoseApi`), `crates/apps/studio/src/api/pose/controls.rs` (the stage's controls), `crates/apps/studio/src/api/pose/lights.rs` (the light). Tests: `crates/apps/studio/src/api/tests/pose_tests.rs`, `crates/apps/studio/src/app/pose_tests.rs`.
Switch: none.

`pose.*` drives the Pose page ([pose-studio.md](../pose-studio.md)) through
the `app::pose` functions its controls call, on the same state, so what a
call sets the window shows. The index is [agent-api.md](agent-api.md).

## Methods

A character is an object tag of the map the Tags tool shows whose model
names a graph it uses; its pose is a one-frame document on the graph's
skeleton, so each edit is one undo step. `node` is a bone's name (any
case) or index.

| Method | Params | Reply |
|---|---|---|
| `pose.open` | `{character?, wears?}` | `{characters: [{tag, name, group, graph}], character: {tag, name, group, graph, bones, looks, wears} or null}` |
| `pose.characters` | `{query?}` | `{reading, read, total, maps: [{map, characters: [{object, name, group}]}]}` |
| `pose.thumbnail` | `{map, object, path?}` | `{state, png, width, height, why}` |
| `pose.get` | `{}` | `{character, bones, selected, mouth, can_undo, can_redo, undo_step, panels, view, stage, notes}` |
| `pose.set` | `{node, rotation?, angles?, translation?, select?}` | `{node, changed, bone}` |
| `pose.ik` | `{node, target?, pole?, pin?}` | `{node, upper, lower, end, pole, pinned}` |
| `pose.look` | `{to?}` | `{point, head, neck}` |
| `pose.select` | `{node?, step?}` | `{selected, name}` |
| `pose.reset` | `{node?}` | `{removed}` |
| `pose.mirror` | `{node?}` | `{wrote: [bone]}` |
| `pose.undo` | `{redo?}` | `{moved, can_undo, can_redo, undo_step, redo_step}`: the newest step of the graph's document, as Cmd+Z takes it; `undo_step` and `redo_step` name a pose step, null for another document's |
| `pose.camera` | `{view?, frame?, zoom?, orbit?, reset?}` | `{yaw, pitch, zoom, pan}` |
| `pose.panel` | `{bench?, show?, picker?, tool?, space?, bones_hidden?}` | `{bench, show, picker, tool, space, bones_hidden}` |
| `pose.presets` | `{}` | `{presets: [{name, from, bones}]}` |
| `pose.preset.save` | `{name}` | `{name, bones, path}` |
| `pose.preset.apply` | `{name}` | `{bones, missing}` |
| `pose.preset.delete` | `{name}` | `{deleted}` |
| `pose.clips` | `{query?}` | `{clips: [{name, frames, graph, inherited}]}` |
| `pose.clip.apply` | `{name}` | `{bones}` |
| `pose.animation.save` | `{name, action?, mode?, class?, weapon_type?, frames?, package?}` | `{doc, package, tag, map, source, item, action, frames, bones, mouth_left_out}` |
| `pose.match` | `{file?, clip?, pairs?: [{from, to?}], select?, again?, fits?, feet?, hands?, walks?, frame?, name?, make?, package?}` | `{file, clips, clip, frames, frame, fits, feet, hands, walks, name, matched, selected, rows: [{index, from, to, why, because, follow}], notes, refused, made}` |
| `pose.mouth` | `{weight}` | `{weight, drive, talk}` |
| `pose.brow` | `{weight?, side?, part?}` | `{brows: [{node, name, side, part, weight}]}` |
| `pose.curl` | `{amount?, side?, grip?}` | `{hands: [{side, amount, why}], grips: [{name, clip}]}` |
| `pose.blink` | `{amount?}` | `{amount}` |
| `pose.lipsync` | `{sound, at_ms}` | `{weight, voiced, tick, ticks, byte, drive}` |
| `pose.render` | `{path?, size?, view?, background?, light?, renderer?}` | `{png, width, height, covered, quality, gaps, parts, sky, notes}` |
| `pose.lights` | `{}` | `{presets: [{id, label, tip, rig}], saved: [{name, rig}], current: {name, preset, changed, rig, record}}` |
| `pose.light` | `{preset?, key?, fill?, rim?, ambient?, follow_camera?, exposure?, reset?, save_as?}` | `pose.lights`' `current`, and `saved` (the file) after `save_as` |
| `pose.background` | `{kind?, colour?, floor?, wall?, floor_shown?, shadow?, sky?, turn?, level?, spot?, facing?, level_light?, reset?}` | `{kind, colour, chip, floor, wall, floor_shown, shadow, sky_turn, level_facing, level_light, sky, sky_title, sky_picked, level, level_title, level_picked, spot}` |
| `pose.skies` | `{query?}` | `{groups: [{group, maps: [{map, title}]}], current}` |
| `pose.spots` | `{map?}` | `{map, title, spots: [{name, kind, position, facing}], world, current}` |
| `pose.spot.save` | `{name}` | `{saved, spot, map}` |

- `pose.open` with `wears` puts the character in one of its `looks`, the
  variants of its model. The tag keeps its own.
- `pose.open` with `character` opens it and brings the page forward;
  opening it again finds the pose as it was left. Without it only the
  picker's list answers. An object whose model names no graph is
  `REFUSED`.
- `pose.get`: each bone is `{index, name, parent, depth, opposite,
  posed: {rotation, translation}, rotation, angles, translation, world}`
  in tree order; `rotation` is `[x, y, z, w]` and `angles` `[yaw, pitch,
  roll]` degrees, both local to the parent; `posed` says which channels
  are keyed (the rest are the model's rest); `world` is the posed
  model-space matrix. `mouth` is `{weight, drive, talk, sound, at_ms,
  ticks, byte}`; `drive` is `talk`, `jaw` or `none`.
  `stage` is what drew the page's stage last, as its renderer's chip says:
  `{quality, gaps, why}`, `quality` `game` or `preview` (null before the
  page drew it), `gaps` the parts not as in the game, `why` the preview's
  reason.
- `pose.characters` lists every map's posable objects as the picker
  does, the shown map first; while the catalogue is read on its worker
  `reading` is true and `read` is below `total`.
- `pose.thumbnail` is the picture the picker shows on a row (`map` and
  `object` as `pose.characters` lists them), written as a PNG. `state` is
  `ready`, `failed` (`why`: its model does not draw) or `pending` after 20
  seconds. No character is opened for it.
- `pose.get`'s `undo_step` names the step Edit > Undo takes (`Rotate
  l_forearm`); `panels` is `pose.panel`'s reply.
- `pose.set` takes `rotation` or `angles` (not both) and/or
  `translation`. A bone the skeleton lacks and nothing to set are
  `REFUSED`.
- `pose.ik` reaches the arm or leg `node` (a hand or a foot) ends to
  `target` (model space, as `world`), the elbow or knee toward `pole`,
  one step (`Undo Move r_hand (IK)`); `pin` holds the end in place while
  the bones above it turn. A bone that ends no limb is `REFUSED`.
- `pose.look` turns the head (70 %) and neck (30 %) from the Look point
  to `to`, one step; a skeleton with no head bone is `REFUSED`.
- `pose.select` selects `node` (null for none) or takes a `step` from
  the selection (`parent`, `child`, `previous`, `next`, `opposite`).
- `pose.camera` and `pose.panel` move the camera and set the screen's
  tool, axes, bones and character picker as its keys do. `bench` is `pose`,
  `bones` to change the bones he has (`rig.bones`): he stands at rest
  and `doc.undo` with no `doc` is the map's; or `match` for a clip of
  another skeleton's (`pose.match`). `show` brings a
  pane in front: `bones`, `properties`, `setting` (the light and the
  background) or `poses`; the reply's `show` is the one still to come, null
  once it is drawn. None of them is on the undo stack.
- `pose.reset` puts one bone, or with no `node` every bone, back at rest
  in one step.
- `pose.mirror {node}` copies the bone onto its opposite (the name with
  the side word swapped); a bone with none is `REFUSED`. With no `node`
  the whole pose swaps sides and each centre bone reflects onto itself.
  The rule is in [pose-studio.md](../pose-studio.md#mirror).
- Presets live in `<data root>/studio/pose-presets.json`. Saving keeps
  the posed bones (`REFUSED` with none); applying starts from rest and
  sets each preset bone by name, one step; `missing` names those the
  skeleton lacks. An unknown preset is `REFUSED`.
- `pose.clips` lists the clips of the character's graph and of the graphs
  it inherits from, overlays left out, those with every word of `query`.
  `pose.clip.apply` puts the character in the first frame of one, one step
  (`Undo Stand as` and the clip); one that is not listed is `REFUSED`.
- `pose.animation.save` writes the pose into `package` (else the edit
  target, else Unsorted) as a base clip held for `frames` frames (30), as
  **As a clip** in the Properties does
  ([pose-studio.md](../pose-studio.md#save-as-animation)). `action`
  defaults to the name in lower case, its words joined by `_`; `mode`,
  `class` and `weapon_type` to `any`. The same `name` updates the same
  item. Nothing posed, a name another draft or an animation of the graph
  has, and a clip edited since the page saved it are `REFUSED`. `doc` is
  the draft, as `anim.*` numbers it; the save is no undo step of the pose.
- `pose.match` is the Rig screen's **Match**
  ([rig.md](../design/rig.md#match)). `file` opens a `.glb` or `.gltf` and
  brings the bench in front; later calls go on with it. `rows` has the bones
  the clip moves, `why` is `name`, `place`, `choice` or null for one nothing
  was found for, and `follow` what that one might follow. `pairs` names
  bones by name or index: `to` null leaves one out, no `to` takes back what
  was said, and `again` takes back all of it. What is said is kept by the
  bones' names in `<data root>/studio/rig-matches.json` and is on no undo
  stack. `refused` is why no clip can be made of it. `make` writes the clip
  into `package` (else the edit target, else Unsorted) under `name`, which
  may say its mode, class and weapon type first (`combat:rifle:br:wave`);
  the same name updates the same item, on the terms of
  `pose.animation.save`. No character, no clip open, and a clip that moves
  no bone are `REFUSED`; a bone or a clip there is not is `INVALID_PARAMS`.
  `select` picks a moving source bone by name or index for Properties.
  `tour.rig_match` opens a stand-in clip with invented animation keys under
  the private data directory of an isolated Studio serve process. It
  requires an open character and returns `{file}`.
- `pose.mouth`: `weight` is 0 (closed) to 1 (open); outside that is
  `INVALID_PARAMS`. `pose.lipsync` takes the weight from `sound`'s
  lip-sync curve at `at_ms` (`sound.face`'s weight); a tag that is no
  sound is `REFUSED`.
- `pose.brow` sets the brow bones of `side` (`left`, `right`, `both`) and
  `part` (`inner`, `outer`, `both`) to `weight`, -1 lowered to 1 raised,
  one step (`Undo Set brows`); without `weight` it only answers. A
  skeleton with no brow bones is `REFUSED`, a weight outside -1 to 1
  `INVALID_PARAMS`.
- `pose.curl` closes the fingers and thumb of `side` to `amount`, 0 as the
  hand rests to 1 closed, one step (`Undo Curl left hand`). `grip` puts the
  fingers of both hands as a clip of `grips` has them, and `none` at rest
  (`Undo Grip as Rifle`). `why` is why a hand cannot curl, which an
  `amount` for it is `REFUSED` with.
- `pose.blink` shuts both eyes to `amount`, 0 to 1, one step (`Undo
  Blink`). A skeleton with no eyelid bones is `REFUSED`.
- `pose.render` draws the stage's picture to a PNG outside Git (default
  `<out>/pose/<name>.png`) as the stage does: through the game's renderer
  once the character's pipelines are made, else through the native preview
  with a note giving the reason (docs/apps/studio/pose-studio.md,
  "Renderer"). `quality` is `game` or `preview`; `gaps` names the parts the
  game's renderer left out; `parts` is `{opaque, first, overlay, sorted, sections,
  colours, frames, frame}`: the layer-3, layer-1, layer-2 and layer-15 parts
  it drew, each drawn section's parts by layer, the change colours it drew
  with (null: the default colour), the frames it drew for the picture, and
  the last frame's `{stages, draws, passes}`. The picture is opaque (the game keeps
  its own data in the frame's alpha), but over Transparent, where alpha 0
  is the background. `covered` counts the pixels the character covers, on
  the frame as drawn, the background left out. `parts` is null for the preview. `renderer: "preview"`
  draws the preview alone, for a side-by-side.
  `view` is `front`, `side`, `three_quarter` or `back`, framed on the character;
  `background` is `studio`, `colour`, `sky`, `level` or `transparent`, drawn with
  the stage's settings for that kind (`pose.background`; a sky that does
  not load is a note); `light` is a light
  preset's id or a saved rig's name (`pose.lights`). Each defaults to the
  stage's own. Under a sky drawn by the game's renderer, `sky` is
  `{model, scale, camera_share, angle, extent, offset, horizon, turn,
  turn_auto, near, far, eye, forward, survey, drawn, pixels, sections}`:
  the sky tag's placement, its model's extent and the executable's node
  offset, its horizon colour (the fill of a hole away from the horizon band), the turn
  its view took and the one left to the sky (degrees), the view of the sky's
  own frame, `survey` where the drawn parts' corners stand for that view
  (`HostSky::survey`: their world box, how many lie in the frustum, how
  many by 45-degree way around the eye, the first ahead, turning left, and
  by height: below -10 degrees, to 20, above), how many of its `pixels`
  the sky drew, and the parts its layer-15 pass draws (each
  section's `{part, shader}`); null otherwise. Under a level drawn by the game's renderer, `level` is `{spot,
  facing, light, light_way, lit_by_level, spots, sky, eye, forward, far,
  drawn, pixels, black_cells, gaps}`: the spot the character stands on
  (on the floor under the one asked for), the facing drawn, the light of
  the level's floor under it and the lightmap's lighting vector there
  (null: no lightmapped floor there) and whether it lit the character, how many spots the scenario gives, whether the level's sky
  loaded, the view of the level's own frame, how many of its `pixels`
  the level drew, how many of its 16 by 16 cells are black (holes in its
  own frame, which holds no character), and what of it does not draw;
  null otherwise; a level
  that does not load is a note. With no renderer `png` is null and a note says why.
- `pose.lights` and `pose.light` are the Light and background pane's Lighting card
  ([pose-studio.md](../pose-studio.md#lighting)). A rig is `{key, fill,
  rim, ambient, follow_camera, exposure}`: each lamp `{yaw, pitch,
  colour, strength}` (degrees; yaw 0 from the right, 90 from behind the
  character, 180 from the left, 270 from the camera), the ambient `{sky,
  ground, strength}`, the exposure in stops. The presets are `studio`,
  `soft_front`, `rim`, `top_down`, `noon`, `dusk`, `night`, `covenant`,
  `forerunner` and `flat`. `current.name` is the preset or saved rig the
  rig came from, `(changed)` after it once edited; `preset` is the fixed
  preset it still is (null once changed); `record` is the lighting record
  the game's object shaders take at the stage's camera (`{ambient,
  primary, primary_direction, secondary, secondary_direction}`, null with
  no character drawn).
- `pose.light` applies `preset` (a preset's id or label, or a saved
  rig's name) first, then `reset`, then the fields given over the rig,
  each clamped to its range; a field the rig has not is
  `INVALID_PARAMS`. `save_as` keeps the rig in
  `<data root>/studio/pose-lights.json`; a fixed preset's name is
  `REFUSED`. The light is not on the undo stack.
- `pose.background` is the Light and background pane's Background card
  ([pose-studio.md](../pose-studio.md#background)). `kind` is `studio`
  (a floor curving into a backdrop, the character's contact shadow on the
  floor, cast away from the key light), `colour`, `sky` (a map's own sky
  model around the character, by the game's sky stage), `level` (a
  map's level by the game's renderer, the character standing at a spot of
  it, lit by the level; the nearer of the two shows per pixel) or `transparent`
  (a checker on the stage, alpha 0 in `pose.render`), by name or label.
  `colour` is `[r,g,b]` 0..1 (gamma) or a chip: `stage`, `grey`,
  `white`, `green`, `blue`; `chip` answers the chip it is, null for a
  colour of its own. `floor` and `wall` are the sweep's colours,
  `floor_shown` false leaves the backdrop's colour alone, `shadow` is 0
  to 1. Values clamp; an unknown kind or chip, or a malformed colour, is
  `INVALID_PARAMS`. `sky` is the map whose sky the Sky kind draws, a map
  of the source by file name in any case (null: the character's own map);
  `sky_title` is its title (as `pose.skies` gives it); `sky_picked` says
  whether one was picked. `turn` is the sky's turn about up in degrees,
  wrapped to -180..180, added to the camera's way for the sky's level
  view; null (the default) leaves it to the sky, the way that sees most
  of it (`pose.render`'s `sky.turn_auto`). `sky_turn` answers it. `level` is the
  map whose level the Level kind draws, as `sky` takes one (null: the
  character's own); `level_title` and `level_picked` answer as for the
  sky; another map forgets the spot. `spot` is where the character
  stands: a name `pose.spots` lists (any case), `world` the World view's
  target (refused when the World view shows another map), null the
  level's first; an unknown name is `INVALID_PARAMS`. A new spot takes its
  own facing unless `facing` comes with it. `facing` is degrees about up,
  wrapped to -180..180 (null: the spot's), answered as `level_facing`;
  `level_light` false lights the character by the Lighting card's rig.
  `reset` is the stage's own (studio, the character's sky and level, the
  level's first spot) before the fields.
  Each kind keeps its settings while another shows; not on the undo
  stack. `pose.get`'s `view.background` is this reply.
- `pose.skies` lists the maps the Sky kind offers as its picker does:
  `Campaign` (a name led by its mission's number), `Multiplayer` and
  `Other` (the main menu), each in the source's order as `map` (its file
  name, what `sky` takes) and `title` (the name the level lists give it,
  as the Open level picker shows it; a menu's own name; else the file
  name), the shared resource maps left out, empty groups dropped; `query`
  keeps the maps whose title or file name holds all its words. `current` is pose.background's `sky`.
- `pose.spots` lists the spots of `map` (else the Level kind's map): the
  scenario's player starting locations (`Start 1`, ...), its cutscene
  camera points by name, then the map's saved spots, each `{name, kind,
  position, facing}` with `kind` `start`, `camera` or `saved`, `position`
  where the scenario puts it (the stage stands the character on the floor
  under it) and `facing` in degrees (0 along +x). `world` says whether
  `spot: "world"` stands on that map (the World view shows it);
  `current` is the spot asked for (null: the level's first).
- `pose.spot.save` keeps the spot stood on (`pose.background`'s `spot`,
  else the level's first) with the facing drawn as `name` for the
  level's map in `<data root>/studio/pose-spots.json`; one of that name
  on that map (any case) is replaced, and the background then stands on
  it. No name or no level is `INVALID_PARAMS`.

## Tests

`pose.*` runs its examples in `every_method_in_methods_has_a_test` on the
invented stickman (`api::anim::tests::anim_map`), opened on the page first;
`pose.lipsync`'s, `pose.ik`'s and `pose.look`'s examples are refused there, as the
map has no sound and the stickman no hand, foot or head (`crates/tools/anim-edit/src/ik.rs`
checks IK and Look on an invented arm and neck).
`api/tests/pose_tests.rs` checks the picker's list and the page in front,
the rest pose read back, a turn as one undo step and its redo, a bone and
the whole pose reset, the mirror refused for a bone with no side and the
whole mirror reflecting a turn about z, a preset saved under the data root,
listed and applied by name in any case, the mouth's weight and its
refusals, the background set by kind, chip and colour and its refusals, the skies listed and a sky picked by name, and a render (the PNG only where there is a GPU). The side
pairing and the mirror's maths are checked on an invented biped skeleton
in `app/pose_tests.rs`.

## Related

- [pose-studio.md](../pose-studio.md): the page.
- [agent-api-models.md](agent-api-models.md#model-poses): `anim.*`, the
  animation documents the pose is one of.
