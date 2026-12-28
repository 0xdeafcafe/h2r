# The Pose page: pose a character and its face

Status: Partly built. The game's renderer lights the character with a
lighting record made from the page's light rig, or, standing in a level,
from the light of the level's floor under it; the Lighting card has no Level preset (the Level background's **Lit by the
level** switch stands in), and a level draws its worlds and sky, not its
objects.
Code: `crates/apps/studio/src/app/pose.rs` (`PoseStudio`, `App::pose_open`),
`crates/tools/anim-edit/src/ik.rs` (IK, Look) and `mirror.rs`,
`crates/apps/studio/src/app/pose_hand.rs` (drags, a clip's first frame),
`crates/apps/studio/src/app/pose_clip.rs` (a pose saved as a clip),
`crates/apps/studio/src/app/pose_brow.rs` (the brows),
`crates/apps/studio/src/app/pose_thumbs.rs` (the picker's pictures),
`crates/apps/studio/src/ui/screens/rig/` (`Rig`, the screen), `crates/apps/studio/src/ui/pose/mod.rs` (the picture, the dialogs and the cards it draws), `crates/apps/studio/src/api/pose/mod.rs` (`pose.*`).
`crates/apps/studio/src/app/pose_stage.rs` and `crates/apps/studio/src/ui/pose/game.rs` (the game's renderer on the stage),
`crates/apps/studio/src/ui/pose/places.rs` (the Sky and Level rows),
`crates/apps/studio/src/app/stage_light.rs` (the light rig and its presets),
`crates/apps/studio/src/app/pose_background.rs` and `crates/apps/studio/src/app/pose_backdrop_gpu.rs` (the background and its pass).
Tests: `crates/apps/studio/src/app/pose_tests.rs`, `crates/apps/studio/src/app/pose_hand_tests.rs`, `ui::screens::rig`, `crates/apps/studio/src/api/tests/pose_tests.rs`,
`crates/apps/studio/src/headless/pose_page.rs` (the page on the disc's characters),
`crates/apps/studio/src/headless/pose_page/lights.rs` (the presets on Chief),
`crates/apps/studio/src/headless/pose_page/background.rs` (the backgrounds and skies behind Chief).
Switch: none.

The Pose page is the [Rig](design/rig.md) screen, which the browser's Studio
has [with less behind him](design/rig.md#in-the-browser). It puts one character on a stage: pick a biped, vehicle or any
object whose model names an animation graph, turn its bones, open its mouth
by hand or by a sound's lip-sync curve, and see it drawn. **Animate > Pose**
opens it as a document (`page:pose`). The pose is a
one-frame animation document on the graph's skeleton (`App::anim_new_pose`),
so every edit is one undo step of it and the Clip screen's code poses,
samples and composes it; the page forks none of it. Its steps are the
graph's document's: Edit > Undo and Redo, Cmd+Z with the page in front
and `pose.undo` all take the graph's newest step (`Doc::Tag(graph)`,
`EditOwner::Doc`, `App::doc_step`,
[studio-flow.md](studio-flow.md#shared-patterns)).

## How it works

```
 Animate > Pose ─► page:pose ─► every map's characters (body, or the dialog)
                                   │ pose_pick(map, object): map shown read only
                                   │ pose_open(object)
                                   ▼
   object ─► hlmt ─► mode + jmad ──► one-frame AnimDoc (kept per map + object)
                                   │ keys at frame 0, one gesture per drag
                                   ▼
   Loaded::pose(doc, 0, overlay = mouth) ─► model-space bones ─► the game's renderer
                                                                (else Portrait, the preview)
```

| Step | Code |
|---|---|
| The picker lists every object of every map of the source whose model names a graph, read on a worker map by map (a progress line while it reads), a group per map with the shown map first, each by kind (bipeds, creatures, vehicles, weapons, then the rest) and name; the search matches name and kind. With no character the document is this list, so no map needs opening first | `App::pose_catalog`, `pose_catalog::by_map`, `pose::characters_in` |
| A row shows the character's picture beside its name and tag path: at its model's rest, three-quarter, drawn in Studio light with Auto brightness by the palette thumbnail renderer on a worker. Only the rows in view are asked for, four waiting at a time, and a row keeps its kind's glyph until its picture is there, or when its model does not draw. Pictures are 88 pixels square, kept in `<cache dir>/studio/pose-thumbs-auto` by map checksum and tag | `App::pose_thumb`, `pose_thumbs::draw`, `tags_side::ThumbCache` |
| A pick from another map shows that map in the Tags tool read only (a browse, never the editor's level), then opens the character | `App::pose_pick`, `App::browse_tags` |
| Opening makes (or finds again) the pose document for the map and object and frames the stage on the model's bounds | `App::pose_open` |
| The first open picks a character by itself: Master Chief, else an Elite, else the shown map's first biped | `ui::pose::first_pick` |
| A bone set is a key at frame 0; a drag of a handle or of a field is one undo step, and with **Both sides** the other side of the character does the same in it | `App::pose_set`, `App::pose_put`, `App::pose_across`, `anim_edit::Gesture` |
| With the page in front and a character on it, except while his bones are changed ([rig.md](design/rig.md#bones)), Cmd+Z, Shift+Cmd+Z and Edit > Undo and Redo take the graph document's steps, the pose's among them, and nothing behind the page; a pose step is named for the menu (**Undo Rotate l_forearm**, **Undo Reset pose**, **Undo Mirror pose**, **Undo Apply pose "salute"**), a step of another of the graph's documents reads **Undo in** the graph | `EditOwner::Doc(Doc::Tag(graph))`, `App::pose_title`, `App::pose_step_title`, `AnimDoc::name_step`, `App::doc_next_serial` |
| Unkeyed bones are the model's rest; the mouth's overlay goes over the pose; worlds compose parent first | `Loaded::pose`, `App::anim_doc_pose_mouth` |
| The stage draws the posed model through the game's renderer, else a resident preview renderer, the chip at the picture's top left saying which; the picture is cached on (document, revision, mouth weight, view, size, background, light, renderer) | `pose_stage::GameStage`, `PoseUi::shot`, `scenario_edit::native_view::preview::Portrait` |

Pose documents stay out of the Clip screen's new clips and unsaved list
(`Anim::posing`).

## Layout

The screen's parts, their sizes and what is not built are in
[rig.md](design/rig.md).

| Pane | Place | Holds |
|---|---|---|
| **Bones** | left | the tree, all of it or the bones that are not at rest, and a search |
| the picture | the document | the posed character, his bones over him and the handles of the one picked |
| **Properties** | right | **Place**, limb **Hold**, hand controls, light and background choices, [face](#face), character and [As a clip](#save-as-animation) |
| **Light and background** | right | [Background](#background) and [Lighting](#lighting) settings |
| **Poses** | under the picture | the poses kept and the clips' first frames ([Presets](#presets)) |

The bench **Match** has a table beside the picture for a clip of another
skeleton's, matched to him ([rig.md](design/rig.md#match)).

What an edit did, or why it was refused, is at the left of the status bar.
`App::pose.asked` (`pose::RigPane`) brings a pane in front, as `pose.panel`
does.

## Controls

The keys are the screen's own (`Rig::keys`) and work in the part of the
window that has the keyboard. The ones that walk the bones and type a turn
work in the picture.

| Input | Does |
|---|---|
| Left drag beside the handles | orbit; with Space or Shift, pan; with Option, turn the key light |
| Middle drag | pan |
| Wheel, pinch | zoom toward the pointer (`View::zoom_toward`) |
| [Controller](component-kit.md#a-controller) | flies (`View::fly`); A frames the bone, or the character |
| Click | pick the bone under the pointer (its joint within 10 points, else its line); on nothing, let go |
| Option + click | the next bone under the pointer |
| Double-click | frame the bone, or on nothing the character |
| Right click | the bone's menu: back to rest, copy, paste, the other side, stay, look at it |
| Drag a hand's or a foot's joint | with **Hold** on, it goes there and its limb follows |
| Option while a handle is dragged | the other side does the same, or with **Both sides** on does not |
| `R` `G` | Turn, Move, and with the pointer over the picture [begin it there](component-kit.md#a-run) |
| `X` `Y` `Z` | with one of those in hand, begin it along that axis of the bone or, with **Turn about** on **The scene**, of the scene |
| `V` | Look at |
| `H` | hide or show the bones |
| `F` | frame the character |
| `.` or `Shift+F` | frame the bone picked |
| `1` `2` `3` `4`, `0` | front, side, three-quarter, back; reset the camera |
| Up Down Left Right | the parent, the first child, the previous and the next sibling |
| Esc | let go of the bone |
| `P` | the hand or foot picked stays where it is |
| Option+`R`, Shift+Option+`R` | the bone back to rest, every bone |
| `M`, Shift+`M` | mirror the bone to its opposite, the pose |
| Cmd+`S` | the Poses pane, its name field ready |
| `L`, Shift+`L` | the next light preset, the one before |

| Tool | Handle |
|---|---|
| Turn | rings on the bone picked; **Snap** turns by 5°, and Cmd does the other of what it says while it is down |
| Move | arrows on the bone; with **Hold** on, on a hand or a foot the IK handle: the forearm and upper arm (calf and thigh) solve to reach it, the elbow (knee) toward a pole drawn as a diamond, which drags too. One drag is one step: **Undo Move r_hand (IK)** |
| Look at | a point in front of the face; dragged, the head turns 70 % of the way to it and the neck the rest (**Undo Look with** and the head bone's name) |
| Stay | a hand or foot that stays (a gold square) is where it was while the bones above it turn; IK holds it in the same step |

Limbs are found by name: a bone with `hand` under ones with `forearm` and
`upperarm`, a bone with `foot` under `calf` and `thigh`
(`anim_edit::ik::limb`); the head is the bone ending in `head`, the neck
its parent when named so (`ik::head_and_neck`).

### Hands and fingers

The animation graph's `jmad.nodes` block stores names, parent and sibling
links, model flags, joint flags, a base vector and a range. The tag reader
in `crates/formats/tags/src/anim.rs` records zero base vectors for the
retail samples it inspected. Model nodes in `mode` give the rest transform.
None of these says which way a finger bends or how far, so a curl is read
off the hand at rest (`anim_edit::curl`): fingers bend about the line of
their knuckles, to the side they lean to, and the thumb about its own lean.

| Control | Does |
|---|---|
| **Left hand**, **Right hand** | pick the hand |
| **Grips** | the fingers of both hands as the first frame of the game's own `combat:<what he holds>:idle` clip has them, or **None** for at rest. It says **By hand** once a finger is moved (`App::pose_grip`) |
| **Left curls**, **Right curls** | the fingers and thumb together, 0 at rest to 100 closed. Each joint keeps its turn to the side. With **Both sides** the other hand follows. Off, with why, for a hand with fewer than two fingers or one that rests flat (`App::pose_curl_set`) |
| **Mirror hand** | copies the matched turns to the other hand |
| **Back to rest** | the hand and its fingers |
| **Left fingers**, **Right fingers** | each joint in chain order, turned about its own three axes |

How far a joint goes at a whole curl is Studio's own measure
(`curl::FINGER`, `curl::THUMB`). A curl is kept nowhere: it is read off the
joints, so an undo, a preset or a turned joint moves its slider.

**Hold** has the elbow or knee of the picked bone's limb. **Bends to** is its
angle, 180 straight: the hand or foot goes nearer the shoulder or hip along
the line it is on (`ik::bend`, `ik::bent_to`).

**Look** on the bar puts him in one of his model's variants. It says how he
is drawn here, on the Clip screen and in Lips, and changes no tag
(`app/pose_worn.rs`).

### Save picture

**Save picture** saves the clean stage at its current pixel size. Handles,
joint names and pins belong to the editor overlay. Desktop opens a PNG
picker. The browser downloads a PNG once WebGPU has returned the colour
buffer from the game renderer. Transparent uses the difference between
black and white clears of the same pose for alpha. See
`ui/screens/rig/export.rs`, `ui/pose/game.rs` and `ui/browser/pose_picture.rs`.

## Mirror

Halo models face +x with +y to their left, so the mirror plane is y = 0.
A bone's opposite is the bone whose name swaps the side word in the same
case: `l`/`r`, `left`/`right`, `lf`/`rt` as a token split at space, `_`,
`-` or `.`, or a run-in `Left`/`Right` prefix (`pose::opposite_name`).

| Part | Rule |
|---|---|
| Rotation | the target's model-space turn is the source's turn from its rest, reflected (`(x, y, z, w)` to `(-x, y, -z, w)`), on the target's rest; written back local to the target's parent |
| Translation | the source's move from rest, its y negated in the model frame |
| One bone (**Mirror it**, `pose.mirror {node}`) | copies onto its opposite; refused for a bone with none |
| Whole pose | swaps each pair and reflects each centre bone onto itself, one undo step |

## Presets

The shelf below the stage groups saved poses and clip starts. Its small
pictures project the skeleton in each pose. Hover previews the character
in a separate picture without editing the working pose. Click, Return
or a drop on the stage applies matching bones as one edit. See
`ui/screens/rig/poses.rs`.

A preset is a named set of bone values, keyed by bone name, saved in
`<data root>/studio/pose-presets.json` (`pose::PRESETS_FILE`). Saving keeps
the posed bones only and is refused with none posed. Applying puts every
bone back to rest, then sets each preset bone the skeleton has (any case),
one undo step; the bones it lacks are named. The **Poses** pane keeps,
copies and deletes them (`App::pose_preset_copy`, `App::pose_preset_delete`).

The same pane lists the clips of the character's graph and of the graphs it
inherits from, overlays left out (`App::pose_clips`). A press puts the
character in the clip's first frame, one undo step (`App::pose_from_clip`).

## Save as animation

**As a clip** in the Properties writes the pose into a package as a new
animation of the character's graph (`App::pose_save_animation`): a base clip
that holds the posed bones for its length.
The bones at rest have no keys, so in the game they stand at the model's
own rest.

| Field | Value |
|---|---|
| **Name** | the clip's name in the graph |
| **Plays as** | what the game and scripts play it by; left empty, the name in lower case, its words joined by `_` (`pose_clip::action_for`) |
| **Length** | 30 frames (a second) until set, 1 to 18,000 |
| **While he**, **Holding**, **Of the type** | the graph's mode, weapon class and weapon type; `any` each until set |
| **Save as a clip** | the edit target's package, else Unsorted, named under the button; the status bar says what was saved |

```text
 pose document ── AnimDoc::hold(frame 0, N frames) ─► a draft of the graph ── App::anim_save ─► package
   (its undo untouched)                                (the Clip screen opens it)             animations/<name>-<id>.anim.yaml
```

- The same name again writes the pose into the same draft and the same
  package item. Once the draft is edited anywhere else that is refused, so
  the page never writes over keys made on the Clip screen.
- A name another draft or one of the graph's own animations has is
  refused.
- The mouth is not in the clip, as it is an overlay the game plays with
  the sound; the status bar says so when it is open.

## Face

| Drive | When | The mouth |
|---|---|---|
| talk | the graph's own talk overlay (`face::find`, `Loaded::mouth`) | its frame 0 over the pose at the mouth's weight |
| jaw | no talk overlay, a jaw bone (`jaw_node`) | the schematic jaw turn at the weight |
| none | neither | does not move; **Jaw** is off and its tooltip says why |

The weight is **Jaw** (0 closed, 100 open), or a sound's lip-sync
curve at **At**: the byte of its 30 Hz tick over 255, as the game reads it
(`App::face_weight`, the weight `sound.face` answers). **Play** plays the
sound through Studio's audio and moves **At** with it.

The brows are bones: the game's human faces have an inner and an outer one
a side (`f_l_brow_inner`, `f_l_brow_outer`, `f_r_...`), found by a side, a
`brow` and an end in the name (`pose_brow::brows`). A skeleton without a
whole brow has no brow sliders.

| Control | Does |
|---|---|
| **Brows** | the bones' weight, -100 lowered to 100 raised: a move of the bone's translation key up the face, 100 being 0.35 of the brow's length (`pose_brow::REACH`, Studio's own measure, not the game's). One drag is one step (**Undo Set brows**) |
| **Brows apart** | on, each end of each brow has its own slider, and with **Both sides** the other side follows |
| **Blinks** | how far both eyes are shut: the upper lids moved to where the lower ones rest, 100 being shut (`pose_lid::lids`). One drag is one step (**Undo Blink**). A skeleton without an upper and a lower lid has no slider |

A slider reads its weight off the bone's key, so **Move**, a mirror, a
preset and an undo move it too, and a preset or a saved animation carries
the brows.

## Renderer

The stage and `pose.render` draw through the game's renderer
(`app::pose_stage`). The character is loaded by the game's object loader
with no game (`level_objects::host::HostObjects`,
[native-objects-host.md](../../engine/native-render/objects/native-objects-host.md)),
off the UI thread, once per map and object. It is placed at the origin in
the page's pose (`HostPlacement::nodes`).

| Layer | Parts | When |
|---|---|---|
| 1 | the depth and accumulation pass layer 3 tests `Equal` | first |
| 3 | the opaque parts | |
| 2 | Chief's emblem (`mc_emblem`) | after the lights |
| 15 | the sorted parts | last |

Each goes through the game's planners (`HostObjects::stage_sorted`). The
frame is drawn by `native_render::Renderer` through the graph and its post
chain; the backdrop pass then draws it with the background behind into a texture of the stage's own ([Background](#background)).

```text
 GameStage::route ── Loading ──────────► preview + "Shown plainly while the game's picture is made"
       │          ── Preview(why) ─────► preview + "Shown plainly: " and why
       ▼ Game
 CharacterLayer (HostPlacement { nodes: the pose }) ─► LevelFrame { scene, look: noon over the background's clear }
       ─► Renderer (graph, post) ─► HostedFrame colour + depth ─► backdrop pass ─► the stage's texture | read back (pose.render)
```

The chip at the picture's top left says what drew it, and
`pose.get`'s `stage` says the same:

| Chip | When | `pose.render` |
|---|---|---|
| none | the game's renderer drew everything | `quality: "game"`, `gaps: []` |
| **2 things not drawn** at its top right, which lists them in Problems ([what a picture lacks](level-lights.md#what-a-picture-lacks)) | a part the game's planner left out or refused | `quality: "game"`, `gaps` in full |
| **Shown plainly while the game's picture is made** | the load or the first pipelines are not done | (it waits for them) |
| **Shown plainly**, and why; **Shown plainly** in the status bar asks for it again | the game's renderer cannot draw the character: no `default.xbe` tables, a definition that did not load, nothing of it with a program, or its picture holds none of the character | `quality: "preview"`, a note with the reason |

The first finished picture of each load and size is read back (`GameStage::check`, and every `pose.render`). One that holds no pixel but the clear is not the game's quality: the probe (`GameStage::explain`) draws the frame again with the object tap armed on the character (`native_render::object_tap`), then once at rest, and the reason names the first step that failed, with the counts of each:

```text
 plan issued no draw ─► stage never encoded ─► every draw dropped (the tap's reason)
  ─► the camera does not see the character ─► the pose moves the mesh away (at rest it draws)
  ─► encoded but nothing reached the target (the first draw's depth, colour writes, blend, cull)
```

The counts include the layer-1 parts and each drawn section's parts by
layer (`Placed::sections`).

A frame drawn again that holds the character is no failure: the first
finished frame was a frame early.

The game keeps its own data in the colour's alpha: Chief's pixels hold
under 1, some 0. The picture is the RGB, opaque. The backdrop pass writes alpha 1
so the panel does not show through, and `GameStage::read` (the checks)
writes 255.
A viewer that flattens an RGBA picture onto white shows it washed out.

The fallback is the native preview (`Portrait`, the Lit debug mode): base
maps, one key light (the rig's strongest lamp), no game shaders. There a part
whose game shader is an illuminated bump and environment map draws as its
base map alone. The frame of 04b_floodlab's
`door_tron_lg_containment_shield` (part 0.0, `tex_bump_env_illum_combined`)
then reads as a black slab behind the door (`model.parts` lists each
part's shader and template). `pose.render {renderer: "preview"}` draws the
preview alone, for a side-by-side.

The game's route gives the character a lighting record made from the
page's light rig (`stage_light::Rig::object_light`,
[Lighting](#lighting)), under the noon sun of Dynamic lighting.

The record carries the character's change colours, which a record-less
object cannot: its definition's, from the initial permutation of each
channel (`HostObjects::change_colours`), as the game packs a new
object's. Chief draws olive, not the default colour's white.
`pose.render`'s `parts.colours` names the colours drawn with.

It carries the function values the character's shaders' animated
properties read too (`HostObjects::set_emblem`). Chief's emblem reads the
emblem names, which the game answers from the body's emblem at the base
level's emblem callout (`bc970`). The stage answers them as the game does
for a new profile's emblem (all zero), with the executable's names and
constants (`HostEmblem`, read with its tables). Every other name has what an
object that stands gives it
([Functions at rest](../../engine/native-render/objects/native-objects-host.md#functions-at-rest)).

## Background

The **Light and background** pane sets what the character stands
against (`app::pose_background`, `ui::pose::background`). Each kind keeps
its settings while another is shown.

| Kind | The stage | `pose.render` |
|---|---|---|
| **Grid** (default) | blue world-unit lines and the character's contact shadow | the same, opaque |
| **Studio** | a floor curving up into a backdrop, no horizon, and the character's contact shadow on the floor | the same, opaque |
| **Colour** | one colour: a swatch and five chips (Stage dark, Mid grey, White, Chroma green, Chroma blue) | the same, opaque |
| **Sky** | a map's own sky: the model of the first sky its scenario names, drawn around the character by the game's sky stage | the same, opaque |
| **Transparent** | a checker | alpha 0 where nothing of the character is; a translucent part (the visor) keeps its share |

| Control | Does |
|---|---|
| Kind switch | Grid, Studio, Colour, Sky, Level, Transparent (a menu when the column is too narrow for the tabs) |
| **Floor** | the floor's swatch and the **Show floor** switch: off, the backdrop's colour alone, no floor and no shadow; the swatch and **Shadow** stay, dimmed, so the rows hold their place |
| **Shadow** | the contact shadow's strength, 0 to 1 (0.6) |
| **Backdrop** | the backdrop's swatch, where the floor curves up behind |
| **Presets**, **Custom** (Colour) | the chips, the chosen one in the accent's ring, wrapping as one group in a narrow column; under them the custom swatch, its colour picker, **In use** beside it when the colour is no chip |
| **Sky** | the map whose sky shows (the character's own until one is picked) and **Change...**: the map picker, a search over the source's maps by group (Campaign, Multiplayer, Other; the shared resource maps left out), each by its title (the name the level lists give it, as the Open level picker shows it) over its file name; the search matches either. A line under it says the sky is loading, or why it did not load |
| **Turn** (Sky) | the sky's turn about the character, -180 to 180 degrees, the camera staying put; **Auto** (dimmed while in use) gives it back to the sky: the way that sees most of it |
| **Level** | the map whose level the character stands in (the character's own until one is picked) and **Change...**: the same map picker. A line under it says the level is loading (with a 2 pt activity line along the stage's top and a chip saying which), or why it did not load |
| **Spot** (Level) | a list: **From the World view** (the World view's target, facing its eye; only on the map the World view shows), the scenario's **Starting locations** (`Start 1`, ...) and **Camera points** (the cutscene camera points by name), the **Saved** spots of the map; each row gives its position. The level's first spot until one is picked |
| **Facing** (Level) | the way the character faces, -180 to 180 degrees, the camera turning with the character; **Spot's** gives it back to the spot |
| **Light** (Level) | **Lit by the level**: on, the character takes the light of the level's floor under the spot; off, the Lighting card's rig |
| **Save** (Level) | a name and **Save this spot**: the spot and facing kept for the map in `<data root>/studio/pose-spots.json` |
| **Reset** (the head) | back to the shared preview backdrop, the character's own sky and level, and the level's first spot |

The game's frame clears to the kind's colour (`Background::clear`: the
Colour's colour, the sweep's backdrop, the Stage chip under a sky, a level and the checker).
The backdrop pass (`app::pose_backdrop_gpu`) then reads the frame's
colour and depth and writes the stage's texture:

```text
 frame colour ─┐
 frame depth ──┼─► depth not clear ─► the frame's colour
 background ───┘   depth clear ─────► background + (frame colour − clear)
                                       alpha 1
```

Where the depth is clear, the frame's colour less its clear is added to
the background, so what the frame drew over nothing (a glow, an edge's
antialiasing) stays over it.

The sweep is drawn per pixel from the frame's camera ray: floor where the
ray points down, backdrop a little above the eye's level, a smooth turn
between. The contact shadow is drawn where the ray meets the floor plane
at the character's lowest point, in two parts: a soft patch
(`pose_backdrop_gpu::contact_shadow`) and a dark contact under each sole
(`pose_backdrop_gpu::soles`).

| | Soft patch | Sole contact |
|---|---|---|
| Size | the character's footprint across, longer along the key's travel | a circle, its radius 0.09 of the character's height |
| Place | pushed away from the key by half the character's height times the key's slope, at most its height | under each of the two lowest spots of posed nodes within 0.06 of the height over the lowest, spots 0.12 of the height apart |
| Strength | **Shadow** times 0.55 to 1, fainter as the key falls toward the horizon; none from a key below the floor | **Shadow** times 1.5, at most 0.9, fading to 0.3 of that as the foot is held up in the band; none for a foot lifted out of it |

It is a contact shadow, not the character's silhouette.

### Sky

The Sky kind loads the map's scenario's first sky with the game's loader
and no game (`HostSky`, the World viewport's sky layer,
`viewport::level::SkyLayer`), off the UI thread (`GameStage::sky_route`).
It is drawn in a frame of its own by the game's sky stage
(`AfterLights`), placed about the camera by its tag's rows, from the
character's eye with the same lens (`pose_stage::sky_view`):

| The sky's view | |
|---|---|
| Way | the camera's, turned by **Turn**; left to the sky, the way a level view sees most of its model (`HostSky::best_yaw`: its drawn corners from 15 degrees below the horizon to 45 above, over a view's 80 degrees) brought in front of the three-quarter view |
| Pitch | level, tilted up so the horizon stands a third up the frame, whatever the orbit's pitch |
| Planes | far past the sky: the model's box at its scale (`HostSky::reach`), else 100,000 units; near a ten-thousandth of it |

A retail sky's model is built round its level: it has no surface where
the level's ground and walls stand in the game (Lockout's has almost
none toward -y; Coagulation's dome stops about 6 degrees below the horizon).
The view is held level for that, and the backdrop pass
(`pose_backdrop_gpu.rs`, `sky_at`) fills what the model leaves:

| Where | Fill |
|---|---|
| below the horizon band's rim: nothing drawn, or darker than a quarter of the band | a hazy ground: the band's own colour, fading toward the frame's foot to 35% of it |
| any other hole | the nearest drawn sky, eight ways out up to a quarter of the frame, turning into the sky's horizon colour away from it |

The band is the bright drawn rows within a seventh of the frame's height
of the view's horizon, in the column and its neighbours; its rim is the
lowest of them still half as bright. Read only there, a sun or moon
higher up never colours the ground.

The horizon colour is the tag's
first fog colour, else its fallback lighting colour
(`HostSky::horizon`), either counted missing when black or near it (no
channel over 0.05), else a pale haze. The stage's clear never shows.
While the sky loads the character stands over the clear.

```text
 sky map (picked, else the character's) ─► scenario_skies ─► HostSky::load
       ─► SkyLayer ─► LevelFrame { scene: [sky], sky_view } ─► the sky's frame
 character's frame ─► backdrop pass (kind 3) ─► the sky's frame where its depth is clear
```

The backdrop pass reads the sky's frame texel for texel as the
background, filled where the sky drew nothing; no floor and no contact
shadow. `covered` and the page's
check count the character on its own frame, which holds no sky. A sky the stage cannot draw is a gap (`sky: ...`),
and `pose.render` notes a sky that did not load.

The skies are each map's own. Presets of ick's 3D sky come later.

### Level

The Level background draws a map's level by the game's renderer as the
World viewport draws it: its BSPs' worlds (`NativeWorld`, Game
lighting, `level_picture::layers::world_layers`) and its sky
(`app::pose_level`), loaded off the UI thread (`GameStage::level_route`).
The level is a frame of its own from the stage's camera carried into the
level (`pose_level::level_view`): the stage's point under the
character's soles goes to the spot, the stage's +x (the character's
front) turns to the facing, and the far plane reaches past any level
(`LEVEL_FAR`, 4000 units). The character orbits as on any background;
the level turns with the camera.

```text
 level map ─► read_all_with_palette ─► NativeWorld per BSP ─► world layers ─┐
           └► scenario_skies ─► HostSky ─► SkyLayer ──────────────────────┤
 stage view ─► level_view(spot, facing, soles) ─► LevelFrame ─► the level's frame
 character's frame ─► backdrop pass (kind 4) ─► nearer of the two per pixel
```

Both frames keep the game's W-buffer depth (view depth over the far
plane) from the same eye and lens, so the backdrop pass compares them
as view depths: the level hides the character where it stands in
front, and the character's glows and edges stay over the level. Where
the world crosses the line from the character's middle to the eye (the
camera behind a wall), the level's near plane moves just past the
crossing nearest the character (`PoseLevel::between`,
`pose_level::cut_near`): the wall is cut away, not drawn over the
whole frame.

| Spot | From |
|---|---|
| Starting locations | the scenario's player starting locations, `Start 1` on (`pose_spots::level_spots`), facing their own way |
| Camera points | the scenario's cutscene camera points by name (`app::cinematics::read`), facing their yaw |
| From the World view | the World view's camera target, facing its eye (`App::pose_world_spot`) |
| Saved | `<data root>/studio/pose-spots.json`: map, name, position, facing (`App::pose_spot_save`) |

Every spot stands on the floor under it: the highest world triangle
within 200 units below a point a quarter unit over it
(`PoseLevel::floor_under`), so a camera point in the air puts the
character on the ground beneath it. The light there is the lightmap texel
of the highest lightmapped part under the spot (`NativeLoad::light_at`,
as the editor's scene reads it, `Scene::light_at`); **Lit by the level**
makes it the character's rig (`Rig::level`: the colour from everywhere,
a little more from above, a key from the way the lightmap's lighting
vector there says the light comes, in the level, so it stays as the
character turns (from above the front with none); their strengths
as the square root of the floor's light, since the floor's texel is
darker than what reaches a standing figure under an overhang). With no
lightmapped floor there the page's own rig lights the character.

The level draws no objects (scenery, weapons, vehicles) and casts no
shadow of the character. `pose.render`'s `level` reports the spot, the
light, the level frame's view and how much of it the level drew, and its
gaps (`level: ...`).


`pose.render` checks its picture on the frame as drawn, against the clear
(`covered`), before the backdrop pass. A Transparent picture is two more
frames of the same pose, cleared black and white
(`pose_background::matte`): a pixel's alpha is one less how far it moved
between them, against how far the clear itself moved. The preview
(`Portrait`) has no backdrop pass: over its clear, no sweep and no
shadow, and the same two frames for Transparent.

## Lighting

The **Light and background** pane sets the stage's light rig
(`app::stage_light`, `ui::pose::lighting`). The game's object shaders
read it as a lighting record, the one an object takes from its level.

| Part | Values |
|---|---|
| Key | direction (yaw, pitch), colour, strength 0 to 4 |
| Fill | direction, colour, strength 0 to 2 |
| Rim | direction, colour, strength 0 to 4 |
| Ambient | sky colour (from above), ground colour (from below), strength 0 to 2 |
| Follow camera | on: the directions are the camera's, so an orbit keeps the look; off: the stage's, as a camera in front of the character sees it |
| Exposure | -3 to +3 stops: the record's colours times 2^EV |

A direction is the way to the lamp, as the direction ball shows it from
above: yaw 0 from the right, 90 from behind the character, 180 from the
left, 270 from the camera, pitch up from the horizon.

```
 Rig { key, fill, rim, ambient, follow camera, exposure }
       |  each lamp's direction in the camera's frame or the stage's
       v
 candidates: key, fill, rim, the ambient's sky over its ground
       |  the two strongest -> primary, secondary; the rest -> ambient / 4
       v
 record { ambient, primary + direction, secondary + direction }
       x 2^exposure; the record clamps each colour to 0..1
```

The record holds an ambient and two lights, so a rig is fitted to it
(`Rig::object_light`):

| Record | From the rig |
|---|---|
| ambient | the ambient's strength x 0.5 x the mean of sky and ground |
| primary, secondary | the two strongest of the key, the fill, the rim and the ambient's sky over its ground (a light from above, or from below when the ground is the brighter), each strength x 0.25 x its colour |
| the rest | join the ambient at a quarter, a lamp's mean over a sphere |

A lamp of strength 2 facing a surface gives the record's 0.5, which draws
the base map whole, as the 3D sky's far models are lit. An ambient of 1
does the same everywhere, so Flat is the reference with no shading. The
stage's frame has no exposure stage of its own, so the exposure scales
the record.

| Preset | Look |
|---|---|
| **Studio** (default) | warm key 45° left and above 1.6, cool fill opposite 0.5, rim behind 1.2, neutral ambient 0.6; follows the camera |
| **Soft front** | broad key over the camera 1.4, fill 0.9, ambient 0.8 |
| **Rim** | no key; lights behind left (the fill, 2.0) and right (the rim, 2.4); ambient 0.15 |
| **Top down** | key straight above 2.0; ambient 0.3 |
| **Noon** | high white sun 2.2, sky-blue ambient 0.8 over a warm ground; fixed to the stage |
| **Dusk** | low orange sun 1.8, violet sky 0.5; fixed to the stage |
| **Night** | pale blue moon from the front 1.4, cold rim 1.6, dark blue ambient 0.45; fixed to the stage |
| **Covenant** | magenta-violet key, deep blue fill, cyan rim |
| **Forerunner** | cool white key from above, teal fill, hard white rim 2.6 |
| **Flat** | ambient 1.0 alone |
| **Cold** | cool blue key to the left, muted blue-grey ambient |

Pose **Properties** shows the current light name, with the Soft, Noon,
Dusk, Cold and Rim tiles and editable azimuth and elevation for the key.
It shares the key, fill, rim, ambient, exposure and follow-camera fields
with **Light and background**. Its Background group selects a kind and a
colour backdrop. The toolbar selects a stage light and **Turn about**
selects the bone or scene axes. The status bar reports the number of saved
poses.

| Control | Does |
|---|---|
| Preset tiles | a sphere lit by each preset's record (`stage_light::lit`), painted at the framebuffer's scale with an anti-aliased edge (`lighting::sphere_pixels`), then the saved rigs; the chosen one is framed. `L` and Shift+`L` step the fixed ones |
| Name under the tiles | the preset or saved rig, `Studio (changed)` once edited |
| **Key**, **Direction** | a swatch (its colour picker) and a strength bar; under it the direction ball (96); Alt+drag on the stage turns it too |
| **Fill**, **Rim** | a swatch and a strength bar each; their direction balls (64) under **Fill and rim directions** |
| **Ambient** | sky and ground swatches and a strength bar |
| **Follow camera** | the switch |
| **Exposure** | a bar, -3 to +3 EV |
| **Save as...**, **Reset** (the head) | keep the rig under a name in `<data root>/studio/pose-lights.json` (`stage_light::LIGHTS_FILE`; a fixed preset's name is refused); back to the preset or saved rig it came from |

The light is not on the undo stack. The key casts no shadow of the
character's shape; the Studio background's contact shadow falls away
from it ([Background](#background)).

## Agent API

`pose.open`, `pose.characters`, `pose.thumbnail`, `pose.get`, `pose.set`, `pose.ik`,
`pose.look`, `pose.select`, `pose.reset`, `pose.mirror`, `pose.undo`,
`pose.camera`, `pose.panel`, `pose.presets`, `pose.preset.save`, `pose.preset.apply`,
`pose.preset.delete`, `pose.clips`, `pose.clip.apply`, `pose.animation.save`, `pose.match`,
`pose.mouth`, `pose.brow`, `pose.curl`, `pose.blink`, `pose.lipsync`, `pose.render`, `pose.lights`, `pose.light`,
`pose.background`, `pose.skies`
([agent-api-pose.md](agent-api/agent-api-pose.md)). They
call the functions the screen's controls call and share its state.

## Rules and limits

- A character is an object tag whose model names a graph that the object
  uses; an `hlmt` or `mode` alone is not listed.
- The mirror assumes a rest pose symmetric about y = 0.
- A talk overlay the graph inherits is not followed: the drive is none,
  with a note naming the inherited graph.
- Lip sync reads the sound's first permutation of its first pitch range.
- Undo and redo are the graph document's (Cmd+Z, Edit > Undo) and
  `pose.undo`.
- A pose is kept while Studio runs, per map and object; a preset or an
  animation keeps it longer.
- The list covers the source's maps (disc or maps folder); levels of the
  tag store (`h2 import` levels) are not listed.
- Showing another map's character changes what the Tags tool shows; the
  pose follows the map shown.

## Not verified

- Lip sync against a retail sound and a graph with a talk overlay.
- The brows' reach on a drawn human face.
- The way the disc's own hands curl, and a grip of each class.
- A saved pose played by a running game.

## Related

- [animation-editor.md](animation-editor.md): the Clip screen, which opens
  a pose saved as a clip.
- [model-tab.md](model-tab.md): the Model tab's picture of the same models.
- [frame.md](frame.md): pages, the strip and the menus.
