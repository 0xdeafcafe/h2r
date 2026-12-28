# Benches: HUD, screens, cutscenes, motion, lip sync, effects and light

Status: B0, B1 and B2 are built (the shared registry, the stage switch and the diff, the host reloads). The HUD and Screen benches are one screen, for `nhdt`, `wgit`, `hud:` and `screen:` alike ([hud-ui.md](design/hud-ui.md)); HUD edits as patches (H1, `App::hud_sync_patches`; `hud.save_as` is removed); the kit methods `hud.kit.list`, `read`, `set`, `revert`, `new` and `render` and the `differs` and `why` check (H2); `hud.state`; and, from the Screen bench, `ui.open`, `hud.inputs.set`, `ui.setting.list`, `ui.screen.new`, `ui.flow`, `ui.rule.check` and `ui.rule.fix`. Not built: `ui.screenshot`, `h2 ui compare` and `ui.data` (U5), the Draft of what hud-editor.md's "Not modelled" lists (H4), and generated icons into a sprite (H5). The HUD and UI Screens tools' own windows stay for a map that is not the open level
Code: `crates/apps/studio/src/ui/` (`hud.rs`, `screens/menus/`, `cinematics.rs`, `anim/`, `sound.rs`, `voices/`, `sky.rs`, `layers.rs`, `modeling/`, `image_gen/`, `vr_grip.rs`), `app/frame.rs` (`NodeType::of_group`), `app/live.rs` (`Fanout`), `app/bench_stage.rs`, `api/preview.rs` (`game.preview`, `bench.stage`), `api/bench_compare.rs` (`bench.compare`), `game-core/src/ui_reload.rs` and `hud_kit.rs` (the reloads). Tests: each slice names its proof.
Switch: none.

| # | Bench | Mark and lens | Opens for | Body it re-homes | Here shows |
|---|---|---|---|---|---|
| 1 | [HUD](#1-hud) | `U`, HUD | `nhdt`, `hudg`, a kit HUD (`hud:`) | the Design view of Menus and HUD (`ui/screens/hud/`, `hud-edit`), the kit's preview (`hud-kit`) | the game's frame, the HUD at the bench's state |
| 2 | [Screen](#2-screen) | `U`, Screen | `wgit`, `wgtz`, `wigl`, `skin`, a screen of ours (`screen:`) | Menus and HUD (`ui/screens/menus/`) to find one, its Design view (`ui/screens/hud/`) to change it | the game on that screen |
| 3 | [Cutscene](#3-cutscene) | `C`, Plan | `cine:` | the Cinematic screen (`ui/screens/cinematic/`), Recordings | the level through the shot's camera |
| 4 | [Motion](#4-motion) | `A`, Animate; Rig on `mode`, `hlmt` | `jmad` | the Clip screen (`ui/screens/clip/`), `ui/screens/world/physics/shapes.rs`, `ui/vr_grip.rs` | the object in the level, on the bench's frame |
| 5 | [Lip sync](#5-lip-sync) | `S`, the Lips view | `snd!`, `udlg` | the Lips screen (`ui/screens/lips/`, [lips.md](lips.md)), Voices (`ui/screens/voice/`) | the speaker in the level, saying the line |
| 6 | [Effect](#6-effect) | `F`, Effect | `effe`, `prt3`, `PRTM`, `pmov`, `cont`, `deca`, `lens`, `MGS2`, `tdtl`, `egor` | the field panel's groups, the curve and colour editors | the effect where the level fires it |
| 7 | [Light](#7-light) | `L`, the Light and the Sky tool | a level; `sky `, `fog `, `fpch`, `ligh`, `ltmp` | `ui/sky.rs`, `ui/layers.rs`, `h2 lighting` | the level in a lighting view |

Mockups use invented names, counts and values.

## One shape

```text
+----------------------------+-----------------------------------------------------------------+
| HERE                       | BENCH  path > entry   [Edits apply to]   [View|Form|Bytes] […]  |
| the level, in the game:    +--------------------------------------------+--------------------+
| the same asset where the   |                                            |                    |
| level uses it              | STAGE  the asset alone                     | RAIL  its parts,   |
|                            |        Draft | Game | Diff                 | then the picked    |
| -------------------------- | STRIP  time or states; CHECKS              | part's fields      |
| what the game holds for    | COST   what it costs the game              | LINKS              |
| it (Running game, Objects) |                                            |                    |
+----------------------------+--------------------------------------------+--------------------+
```

A tag has one [document bar](design/tags.md#the-bar). The main toolbar
owns **Save**, **Saves to**, Back and Forward. The foot reports the
last save and opens Changes. On desktop, select the game status for
**Running game → Objects** filtered to this tag.

A level structure (`sbsp`) opens on **Structure** (`ui/bsp_summary.rs`).
It lists clusters, instances, faces and bounds in world units. **Edit
geometry** opens the matching structure in World Geometry. If the level
has no match, several matches or only shared clusters, the view explains
why it cannot pick a writable structure. **Frame level** fits the level.

| Rule | Holds for every bench |
|---|---|
| One copy | the bench edits the tag document or the package's source file. A view that cannot model a tag shows why and the fields ([live-editors.md](live-editors.md)) |
| An edit is a patch | every control ends in `patches.add` (`set`, `block`, `raw`, `new`, [tag-workspace.md](../../tools/workspace/tag-workspace.md#patches)) or in a source file of the write target. **Saves to** names the package and **Edits apply to** sets the maps for the next edit. Undo removes the patch |
| No save | no bench writes a map: `hud.save_as`, the retail arm of `ui.save` and the sound's map patch go. A source file is written as it is edited |
| Class | Field, Raw, Shape or Host decides the delivery (`app::live::route`); the patch row reads `live` or `reload` |
| Compare | the stage draws Draft (Studio's render), Game (the capture `game.preview` took) or Diff. Where they differ the game is right |
| Draft first | every tool that previews in the game also draws a Draft inline, from its open document, with no game, and redraws it on every edit. The stage control is Draft, Game, Diff: Draft is the default, and Game and Diff are off, with a line saying why, until a game is paired. `bench.stage {view: "draft", tool}` writes the Draft as a PNG, so an agent captures it headless (`api::bench_draft`). A tool with no Draft of its own has a hole in the table below, not a Game-only button |
| Picks | a tag, state, bitmap, string or template is chosen in the pick dialog (`fields::picker`). No row cycles its values with arrows |
| AI | a generator is an AI job ([agent-api-media.md](agent-api/agent-api-media.md#ai-jobs): policy, cache, budget, provenance). Its output is a Review item; Accept is one undo step and one patch. A disc file that is not pixels never leaves the machine (`ai/policy.rs`) |
| API | every control is a method in `session.methods`; the assistant's tools are those methods |
| Attached game | a game Studio did not start is read: no write, no reload, no input |

```mermaid
flowchart LR
  E["edit in the bench"] --> P["patch, or a source of the write target"]
  P --> F["app::live::Fanout, by class"]
  F -- Field, Raw --> G["own game: next tick or frame"]
  F -- Host --> R["the source's reload"]
  F -- Shape --> B["build, then Reload map"]
  G --> V["game.preview: reads and a capture"]
  R --> V
  V --> C["stage: Draft, Game, Diff"]
```

The preview method is `game.preview` with `game.result` (`studio_proto::GAME_PREVIEW`,
[agent-api-pairing.md](agent-api/agent-api-pairing.md#previewing-content-in-the-sessions-game));
`game.audio` reads what the game plays. Each bench adds a `what` or uses one that is built.

| Slice | Shared work | Proof |
|---|---|---|
| B0 | Built. The bench registry. `NodeType::of_group` takes the groups of the table above, in either form `fourcc_text` writes (`sky ` also arrives as its hex). `U` has two destinations, HUD and Screen; a `unic` is a string table (`N`, Strings), and `L` two types, Level and Light. `hud:<package>/<name>` and `screen:<package>/<name>` are addresses, so host content has a chain link. `lens_ok` takes a type's own lenses (`mouth`, `rig`, `light`, `own_lenses`) | `app::frame::tests`: every group resolves to its destination, a type takes its own lenses and no others; `api::tests::chain_tests`: `chain.open` on each address kind |
| B1 | Built. The stage's Draft, Game and Diff switch over one preview job (`bench.stage`, `app::bench_stage`): Game and Diff share one capture, one `game.preview` job a preview asked. `bench.compare {draft, game, out?, parts?}` answers the diff per part and writes the difference picture. The stage's own control, in the bench body, is the benches' to draw | `app::bench_stage::tests`; `api::bench_compare::tests`: two known PNGs give the known diff by part; `api::preview::tests`: one job a press on the fake game, then the diff |
| B1a | Built. The Drafts of tools that had only the game: the VR grip. `model.grip_draft` (`api/models/grip.rs`) draws the weapon's own model as `model.render` does, the first-person model and hands (or a biped's hand, `scene: third_person`), from a side camera and a top camera in one PNG; `app::grip_draft` marks the barrel axis, the muzzle on the model, the hand box and thumb (the roll), the trigger contact, support palm and shoulder contact when present, and the arms over each, through that camera's projection. The tool draws the same PNG inline (`ui/vr_grip.rs`, `GripView`) under a Draft, Game, Diff control, and `bench.stage {tool: "vr_grip", doc?, out?, map?}` writes it, or uses it as the Diff's draft. It needs a map with the weapon, as `model.render` does, and says so when there is none | `app::grip_draft::tests` (an edit to the contact, roll, muzzle, axis or an arm changes the marks); `api::models::tests`: the PNG from the socket with no game shows model pixels and an edit changes it (skipped without a GPU); `api::tests::doc_save_tests`: no grip, no map and an unknown tool are named |
| B2 | Built. Host reloads in the game: `ui.reload {screens}` (screen docs swapped in whole or not at all) and `hud.kit.reload` (the kit installed again over the loaded map). `app::live::Host::method` names them, and `Host::NO_RELOAD` is left for host sounds | `game_core::ui_reload::tests`; `play::tag_sync::tests`: a Ui change and a HUD kit change are one reload call each on the fake game. Not run on a game: `hud.kit.reload` over a loaded map, and an open screen taking a reloaded doc |

## 1. HUD

The owner's rule: a HUD element copies Halo 2 exactly, through the
[HUD kit](../../tools/hud-kit/hud-kit.md). The bench draws retail widgets and kit
elements in one picture and never offers a blank element. Both open on
the page [Menus and HUD](design/hud-ui.md), which is the page as built.

```text
+----------------------------------------------------------------------------------------------------------+
| HERE example v  >  [U] HUD trooper                                     SAVES TO my-hud                   |
+------------------------+--------------------------------------------------------+------------------------+
| WORLD  (o) Game        | trooper   [In every map v]     [HUD | Form | Bytes] …  | WIDGETS                |
| the game's frame, the  | (o) Draft ( ) Game ( ) Diff   Full | Split 2 | Split 4 | v bitmap               |
| HUD drawn at the       | +------------ 640 x 480, the HUD frame ------------+   |     shield_meter       |
| bench's state          | |                                                  |   |     tracker_rim        |
|                        | |                                                  |   | v text                 |
| [Send state]           | | [shield =======   ]                  [ ammo 36 ] |   |     ammo_count         |
| [Capture]              | |                        +                         |   | v kit (ours)           |
| ---------------------- | | (tracker)   [arm bar ====  ]        [ grenades ] |   |     arm_bar  = meter   |
| STATE IN THE GAME      | +--------------------------------------------------+   | ---------------------- |
| shield 0.6  health 1.0 | STATE  shield [====  ]  health [=====]  zoom [off]     | SELECTED arm_bar       |
| zoom off    split 1    |        weapon [pick...]  grenade [pick...]  ammo 36    | template [pick...]     |
| inputs held by Studio  | CHECKS 0 errors, 1 note: art 1 px outside the frame    | anchor   [pick...]     |
|                        |                                                        | offset   101, -41      |
|                        |                                                        | differs  nothing       |
|                        |                                                        | [New element...]       |
+------------------------+--------------------------------------------------------+------------------------+
```

| Edits | Tags and fields | Written as | Reaches the game |
|---|---|---|---|
| A retail widget | `nhdt` bitmap and text widgets: anchor, offset and registration per screen mode, sequence, bitmap, shader, inputs, the gate's show and hide words, thresholds, justification, font ([hud-editor.md](../../tools/hud-edit/hud-editor.md)) | `set` (`HudSession::write` hands its run to `patches.add`) | Field, next tick |
| A widget added or removed | the `nhdt` widget blocks | `block` | Shape, reload |
| Messages, training, waypoints | `hudg` | `set` | Field |
| An element of ours | `content/<package>/huds/<hud>.hud.yaml`: kind, template, place, states, inputs | the YAML, a source of the write target | Host, `hud.kit.reload` |
| Art | a `bitm` sequence or sprite, in Pixels | `raw` | Raw, next frame at the same size |
| Text | `unic` | `set`; a new string is Shape | reload |

An element of ours names a **template**: the retail widget whose shader, font, anchor,
colour and registration it copies. **New element...** is a dialog of templates. `differs`
lists each field that departs from the template, and the `hud.kit` check fails on a
departure with no `why:` in the YAML.

The loop: the state strip sets Studio's `HudState` (`hud.state`); **Send state** holds the
same inputs in the own game (`hud.inputs.set`, which touches no sim state); `game.preview
{what: "hud"}` captures; Diff is per widget rectangle.

| AI tool | Does | Through |
|---|---|---|
| Icon or sprite | a flat white silhouette on alpha, shaped like the neighbours the user picks | `image.generate {bitmap, image, references}` on sol or astra; the `hud.icon` check: one colour, alpha only |
| Explain the diff | names the widgets whose rectangle or colour differs between Draft and Game | `ai.ask` with both PNGs and `hud.read` |
| Assistant | "put the grenade count under the ammo, as the template places it" | the `hud.*` tools |

| API | Methods |
|---|---|
| Have | `hud.list`, `hud.read`, `hud.select`, `hud.set`, `hud.move`, `hud.anchor`, `hud.revert`, `hud.render`, `hud.check`, `check.run` (`hud`, `hud.kit`), `game.preview {what: "hud"}`, `image.*` |
| Add to Studio | Built: `hud.kit.list`, `hud.kit.read`, `hud.kit.set`, `hud.kit.revert`, `hud.kit.new {template}`, `hud.kit.copy`, `hud.kit.delete`, `hud.kit.move`, `hud.kit.render`, `hud.state`, `bench.compare` |
| Add to the game | `hud.kit.reload`, `hud.inputs.set` |

| Slice | What | Proof |
|---|---|---|
| H1 | The HUD screen is the `nhdt` bench; a write is a `set` patch | a moved widget is one `set` patch with its `from`, undo removes it, a map with another value is skipped by the guard |
| H2 | Kit elements in the same picture and rail; the template dialog; `differs` | `hud.kit.set` on a place changes `hud.render`; a departure with no `why` fails `check.run` |
| H3 | State to the game, capture, Diff | fake game: one `hud.inputs.set` and one job a press. On a game: a retail HUD's Diff, recorded in `notes/` |
| H4 | Draft draws what hud-editor.md's "Not modelled" lists: shader colours, strings, widget effects, split frames | each item against a capture of the game, per widget |
| H5 | Generated icons into a sprite | fake provider: Accept is one `raw` patch; a coloured icon fails `hud.icon` |

## 2. Screen

The owner's rules: UI is defined in content packages
([adding-ui.md](../../extensions/game/adding-ui.md), "Decisions"), a choice opens a dialog,
and an icon is a flat white silhouette. So the bench writes package files, never a `wgit`
patch, and its checks hold the other two. The game's menus and the screens of
ours open on [Menus and HUD](design/hud-ui.md).

```text
+----------------------------------------------------------------------------------------------------------+
| HERE Repository  >  [U] SCREEN video_settings                              SAVES TO ui                   |
+------------------------+--------------------------------------------------------+------------------------+
| WORLD  (o) Game        | video_settings  [In every map v] [Screen|Form|Bytes] … | WIDGETS                |
| the game on this       | (o) Draft ( ) Game ( ) Diff          state [pick...]   | v pane 0               |
| screen, opened by      | +--------------------------------------------------+   |     title              |
| ui.open                | |                                                  |   |   v list, 3 rows       |
|                        | |                                                  |   |       Resolution       |
| PAD (A) (B) (X) (Y)    | |  VIDEO                                           |   |       Field of view    |
|     d-pad   start      | |  > Resolution              1440p                 |   |       Shadows          |
| a press goes to the    | |    Field of view           90          [picture] |   |     legend             |
| Draft and to the game  | |    Shadows               < High >                |   |     picture            |
| ---------------------- | |  (A) Select   (B) Back                           |   | ---------------------- |
| STACK IN THE GAME      | +--------------------------------------------------+   | SELECTED Shadows       |
| main > settings >      | STATES [focus 1] [focus 2] [picker open] [empty]       | opens  [value picker]  |
| video_settings         | CHECKS 1 error: row "Shadows" cycles with arrows       | text   [pick string]   |
|                        |        [Make it a picker]                              | icon   [pick image]    |
|                        |                                                        | ---------------------- |
|                        |                                                        | FLOW  < settings       |
|                        |                                                        |       > value picker   |
+------------------------+--------------------------------------------------------+------------------------+
```

| Edits | Tags and fields | Written as | Reaches the game |
|---|---|---|---|
| A retail screen | `wgit` panes and their text, bitmap, list and model blocks; `skin`; `wigl`'s dialog table; `unic` | a retail edit, `content/<package>/retail-edits/<screen>.yaml` (`ui.export_edits`) | Host, `ui.reload` |
| A screen of ours | layout, widgets, texts, art and icon, on a retail class | `content/<package>/screens/<name>.yaml` | Host, `ui.reload` |
| A settings page | `sily` rows and a `goof` page; a row with choices opens the value picker | the package's `settings` item (`ui.setting.add`) | Shape, reload |
| Art and icons | `bitm` images a `bitmap-images` item appends | `content/<package>/art/<id>.png` | Shape, reload |
| Engine primitives | `content/ui/primitives/*.yaml` ([ui-primitives.md](../../engine/ui-prim/ui-primitives.md)) | the YAML | Host |

| Check | Finds | Fix in the bench |
|---|---|---|
| `ui.rule.arrows` | a row that cycles its value with left and right | **Make it a picker**: the row opens the value picker dialog on top |
| `ui.rule.icon` | an icon that is not one white colour on alpha | regenerate it, or open it in Pixels |
| `ui.rule.copy` | doubled or missing spaces, a glyph the font lacks | the string, typed in place |
| `ui.check` (built) | fit, overlap, safe area, legend, focus | drag, resize, retype |

The loop: an edit rewrites the YAML and the Draft (`ui.render`); `ui.reload` reads the
package's screens again in the own game; `ui.open {screen}` shows it and the pad's presses
go to `ui.press` in both; `game.preview {what: "ui", target}` answers `matches` and a
capture. Diff is per widget, from the rectangles `ui.screenshot` writes
([the fidelity loop](../../extensions/game/ui-builder-yaml-editor.md#the-fidelity-loop)).

| AI tool | Does | Through |
|---|---|---|
| Art for a slot | pane pictures and icons from the jobs of `content/<package>/art/generate.yaml` | `image.generate {review}`, Review, sol or astra |
| Critique | a vision model reads `ui.sheet` against the three rules and the safe area, and files findings | `ai.ask`, `review.add` |
| Copy | shorter strings that fit their row, as pending changes | `ui.set_string` |
| Assistant | "add a Shadows row to Video that opens a picker" | the `ui.*` tools |

| API | Methods |
|---|---|
| Have | `ui.screens`, `ui.widgets`, `ui.render`, `ui.sheet`, `ui.check`, `ui.consistency`, `ui.select`, `ui.move`, `ui.set_rect`, `ui.set_text`, `ui.set_string`, `ui.set_image`, `ui.set_skin`, `ui.hide`, `ui.duplicate`, `ui.animate`, `ui.undo`, `ui.redo`, `ui.edits`, `ui.apply_edits`, `ui.export_edits`, `ui.save` (ours), `ui.setting.add`, `ui.press`, `ui.pick`, `package.check`, `game.preview {what: "ui"}` |
| Add to Studio | `ui.screen.new`, `ui.setting.list`, `ui.flow`, `ui.rule.fix` |
| Add to the game | Built: `ui.open`, `ui.reload`. Not built: `ui.screenshot`, `ui.data` |

| Slice | What | Proof |
|---|---|---|
| U1 | UI Screens is the bench for `wgit` and `screen:`; its gallery is the Library filtered to `U`; the pad and the states strip | `headless::frame_shots`; `chain.open` on a `screen:` then `ui.widgets` |
| U2 | New screen and list rows (`ui.screen.new`, `ui.setting.list`) | the new file is in the write target, `package.check` is clean, `ui.render` draws it |
| U3 | The three rule checks and **Make it a picker** | an invented screen with an arrow row yields `ui.rule.arrows`; the fix clears it and `ui.sheet` has the picker state |
| U4 | `ui.reload` and `ui.open` in the game | on a game: an edited string is in `game.preview`'s capture with no restart |
| U5 | The fidelity loop as Diff (`ui.screenshot`, `h2 ui compare`) | four retail screens: each widget's rectangle within 1 unit |
| U6 | The Flow rows from `ui.flow` | three invented screens: each lists its opener and what it opens |

## 3. Cutscene

A cutscene is a script ([cinematics.md](cinematics.md)). The bench keeps that page's rule,
Studio never guesses a time, and adds what the game does not hold: the shots and their
boards, kept in the package.

```text
+----------------------------------------------------------------------------------------------------------+
| HERE example v  >  [C] CUTSCENE intro                                 SAVES TO my-cine                   |
+------------------------+--------------------------------------------------------+------------------------+
| WORLD  (o) Game        | intro [This level v] [Plan|Stage|Timeline|Light|Record]| TRACKS                 |
| through the shot's     | SHOTS                                 2 of 3 boarded   |   Camera               |
| camera; on Stage,      | +----------+  +----------+  +----------+               |   Units, recordings    |
| top-down: points with  | |          |  |          |  |          |               |   Animation            |
| their frusta, flags,   | |          |  |          |  |          |               |   Dialogue             |
| unit paths             | | board    |  | capture  |  | no board |               |   Titles, fades        |
|                        | |   010    |  |   020    |  |   030    |               |   Light                |
| [Look through]         | +----------+  +----------+  +----------+               |   Script               |
| [Fly and drop points]  | 010 wide on the gate    0:00 to 0:04  cp_01 > 02  done | ---------------------- |
| ---------------------- | 020 trooper turns       0:04 to 0:07  cp_03       lit  | SHOT 020               |
| IN THE GAME  playing   | 030 over the shoulder   0:07, open    cp_04       todo | camera [pick point]    |
| tick 214 of 1230       | TIMELINE   0s        10s        20s        30s         | fov    60              |
| shot 020               | Camera     [cp_01  ][cp_02     ][cp_03   ][cp_04   ]   | light  key fill amb    |
|                        | Light      [key 40, 210  ][key 10, 180             ]   | line   [pick sound]    |
|                        |                                                        | note   turns on the    |
|                        |                                                        |        second beat     |
+------------------------+--------------------------------------------------------+------------------------+
```

| View | For | Shows | Edits |
|---|---|---|---|
| Plan | planning | the storyboard cards and the shot list | `content/<package>/cinematics/<map>/<name>.shots.yaml`: id, name, span, points, line, note, state; `boards/<id>.png` |
| Stage | mapping | in Here, the level top-down: camera points with frusta, flags, unit starts, recorded paths | camera points and flags |
| Timeline | creating, running | the tracks of `hs::cinematic::timeline`; play, stop, seek, step | the script's calls |
| Light | lighting a shot | a key, a fill and an ambient per shot, on a dial each | the cinematic lighting calls |
| Record | recording | the own game: a unit's performance, the camera, the picture | recordings, points, clips |

| Edits | Tags and fields | Written as | Reaches the game |
|---|---|---|---|
| Camera points, flags, titles | `scnr` blocks: position, orientation; a title's string and fades | `set`; add and remove are `block`; level-local | live (`cinematic.point.set`) |
| The script | `camera_set` and its ticks, waits, field of view, fades, titles, `recording_play` | the level's script, through the Scripts compiler ([rich-editors.md](rich-editors.md), "Scripts") | reload |
| A new cutscene | a static script with the framing calls and one point | the same | reload |
| A shot's light | `cinematic_lighting_set_primary_light`, `_secondary_light`, `_ambient_light`, and `object_uses_cinematic_lighting` per unit ([native-objects.md](../../engine/native-render/objects/native-objects.md)) | calls at the shot's first tick | `hs.eval` in the own game while the dials move |
| Recordings | `scnr` recorded animations (`recording.write`) | `block` and the stream | reload when the stream grows |

A shot is the span between two cuts. **Split into shots** makes one per `camera_set` that
cuts; a shot after a wait the walk cannot count is `open`. Record has three kinds:

| Kind | How | Method |
|---|---|---|
| Performance | drive a unit in the own game; its control each tick becomes a recording | the game's `unit.possess` and `unit.capture.*`, `recording.write` |
| Camera | fly the game's free camera; a key drops a point at `render.view.current` | not built: Studio does not grow the camera point block |
| Picture | play a shot and keep its frames; the first is the board | `render.capture_clip`, at most 300 ticks a clip |

| AI tool | Does | Through |
|---|---|---|
| Board | a card for a shot with nothing built, from its text and a Draft render of its camera | `image.generate` |
| Shot list | names and notes for each shot of an existing script; writes the shots file only | The assistant, over `cinematic.read` |
| Blocking | "wide, over the shoulder, close on the speaker": points framed on named placements, shown on Stage as pending | not built (it needs points added) |
| Lines | a new line in a character's voice with its mouth curve | bench 5 |

| API | Methods |
|---|---|
| Have | `cinematic.list`, `cinematic.read`, `cinematic.play`, `cinematic.stop`, `cinematic.scrub`, `cinematic.point.set`, `cinematic.undo`, `cine.read`, `cine.set`, `cine.new`, `cine.save`, `cine.shot.import`, `cinematic.point.add`, `cinematic.point.remove`, `cinematic.flag.*`, `cinematic.title.*`, `bench.timeline`, `recording.*`, `script.*`; the game's `cinematic.*` (with `seek`, `pause`, `step`, `restore`), `unit.possess`, `unit.capture.*`, `recording.play`, `hs.eval`, `render.view`, `render.view.current`, `render.capture_clip` |

| Slice | What | Proof |
|---|---|---|
| C1 | The panel is the Cinematics page (a `cine:` address opens it) with Timeline and Stage; a point edit is a level-local `set` patch | a moved point is one patch on that level; `bench.timeline` equals `cinematic.read` |
| C2 | Plan: the shots file, **Split into shots**, a board from a capture | an invented script: one shot per cut, an open wait stays open; a capture writes `boards/<id>.png` |
| C3 | Points, flags and titles added and removed (cinematics.md slice 4) | the block grows as a `block` patch; removing a point a script names is refused |
| C4 | Seek, step and restore in the game (slice 5) | on a game: play from a shot's tick lands on it; stop puts the camera and letterbox back |
| C5 | The script edited from the timeline (slice 3); new cutscene | an unedited script compiles to the same tables; a longer `sleep` moves the later bars |
| C6 | Light | the shot's light calls are written; a capture with the key turned differs on the lit unit only |
| C7 | Record: camera, picture, then performance | a dropped point equals `render.view.current`; a captured stream replayed from the same start ends in the same place |
| C8 | Boards and blocking | fake provider: nothing is applied before Accept |

## 4. Motion

Animation is built ([studio-redesign.md](studio-redesign.md), "The animation editor": AN1
to AN5). Rigging is the new part: the skeleton, markers, weights, node masks, physics
bodies and the first-person grip, on the model the graph poses.

```text
+----------------------------------------------------------------------------------------------------------+
| HERE example v  >  [P] bipeds #3  >  [A] MOTION trooper               SAVES TO my-anims                  |
+------------------------+--------------------------------------------------------+------------------------+
| WORLD  (o) Game        | trooper   [This map v]  [Animate|Rig|Grip|Form|Bytes] …| CLIP  [pick...]        |
| the object in the      | +--------------------------------------------------+   | combat > rifle > idle  |
| level, held on the     | |                                                  |   | over   [pick base]     |
| bench's frame          | |                                                  |   | ---------------------- |
|                        | |   the posed model: bones, markers, ground;       |   | NODE r_forearm         |
| [Spawn here]           | |   on Rig, the picked node's weights as heat      |   | rot    12, -4, 0       |
| [Scrub in game]        | +--------------------------------------------------+   | key    smooth          |
| ---------------------- | [|<] [<] [ > ] [>] [>|]   frame 14 / 42   30 Hz  loop  | ---------------------- |
| IN THE GAME            | Timeline | Curves         0     10     20     30       | RIG                    |
| bipeds #3              | v pelvis      R T         o-----o---------o------o     | nodes 51  markers 14   |
| idle, frame 14         |   r_forearm   R           o--o--o------o-----o---o     | weights, up to 4       |
|                        | events        sound ^           effect ^               | mask   left arm        |
|                        | CHECK  feet under the ground at 22; loop seam 0.4 deg  | physics 9 bodies       |
|                        |                                                        | [Retarget from...]     |
|                        |                                                        | [Import glTF...]       |
+------------------------+--------------------------------------------------------+------------------------+
```

| Edits | Tags and fields | Written as | Reaches the game |
|---|---|---|---|
| A clip's keys | `jmad` animations: channels per node, frames, codec ([animation.md](../../formats/tags/animation.md)) | an `animation` item, `.anim.yaml` (`anim.save`: `replace` or `add`) | reload; **S**: live through the raw overlay |
| The graph | modes, classes, types, actions, overlays; node flags (the left-arm mask) | `set`; a new action is `block` | Field: the decoded clips are flushed (`hot_glue::tag_written`) |
| Events | a clip's frame, sound and effect events | `set` | **S**: the decoding is E first |
| Skeleton | `mode` nodes: name, parent, rest transform | `set`, with the count of clips posed on it | next spawn |
| Markers | `mode` marker groups: node, position, rotation | `set`; a new marker is `block` | next spawn |
| Weights | the sections' vertices: node indices and weights | `raw` | Raw |
| Physics | `phmo` shapes and bodies per node (`model.physics.set`) | `set` | next spawn |
| Grip | `content/vr/grips`: the grip point, the barrel axis, the left hand ([the rig's facts](../../extensions/game/notes/2026-12-03-first-person-rig-facts.md)) | the YAML (`game.grip`) | Host, `vr.grip.set` |

### The VR pose page

`ui/vr_grip.rs` lays the pose out round the Draft picture. The picture
(side view left, top view right, drawn by `model.grip_draft`) takes the
middle; the strip, the weapon and one section at a time sit round it.

```text
 [↶][↷] │ [💾] │ [▶]                          undo redo │ save │ preview in game
 [ weapon tag path ........................ ]
 Draft Game Diff
 +--------------------------------------------------------+
 |  side view with marks      |   top view with marks     |
 +--------------------------------------------------------+
 (+ Hand)  (support)  (barrel)  (arms)                      icon tabs
 Right hand contact
 [X ░▓▓░░ ] [Y ▓░░░░ ] [Z ░░▓▓░ ]                           cm, number on hover
```

| Section | Controls |
|---|---|
| Hand | the contact as three bars (cm) |
| Support | a **Support hand** switch; with it on, the idle palm and the foregrip adjustment as bars, an **Aim settling** bar (s), a **Shoulder contact** switch and the stock's bars |
| Barrel | the axis on a direction ball (the rim level, the middle straight up), the roll on a compass dial, a **Muzzle position** switch and its bars |
| Arms | **Rigid**, **Hidden** or **Untracked** (hidden while the controller is lost) for each arm |

The bars of one point share a span centred on zero that widens fourfold
when a value outgrows it; a double-click types an exact value. The icons
are Undo, Redo, Save (**Save pose** on a local pose, **Save to package**
otherwise) and **Preview the contact in the game**; each is greyed with its
reason as the tooltip. The picture is not an editor: the Draft PNG's
projections stay in the renderer, so a mark cannot be dragged on it.

The loop: `game.preview {what: "animation", target, animation}` spawns the object and
plays the clip; **Scrub in game** holds the object on the bench's frame
(`world.object.animate` with `frame` and `hold`). Diff is the node poses, not pixels.

| AI tool | Does | Through |
|---|---|---|
| Motion from video | the user's video to a glTF clip by a local pose model, then `anim.import` and the retarget | `ai.generate {kind: "motion"}`, local providers only |
| In-between | keys between two picked poses | local |
| Node pairing | `{source, target}` pairs where names differ, shown in the node table before a document is made | The assistant, `anim.retarget {preview: true}` |
| First weights | weights for an imported mesh from bone distance; no model | `rig.weights.auto` |

| API | Methods |
|---|---|
| Have | `anim.list`, `anim.pose`, `anim.read`, `anim.key`, `anim.new`, `anim.duplicate`, `anim.save`, `anim.check`, `anim.retarget`, `anim.import`, `model.read`, `model.render`, `model.check`, `model.physics.shapes`, `model.physics.set`, `import.model`, `game.grip`, `game.preview {what: "animation"}` |
| Add to Studio | `anim.event.list`, `anim.event.set`, `anim.scrub`, `rig.read`, `rig.node.set`, `rig.marker.set`, `rig.mask.set`, `rig.weights.get`, `rig.weights.paint`, `rig.weights.auto` |
| Add to the game | `world.object.animate` takes `frame` and `hold` |

| Slice | What | Proof |
|---|---|---|
| M1 | The Clip screen is the `jmad` bench; its clips are a pane | `headless::frame_shots`; `chain.open` on a `jmad` then `anim.list` |
| M2 | Rig, read: the node tree, markers, weight heat, masks, physics bodies | an invented model: `rig.read`'s counts; a heat render against a golden |
| M3 | Rig, write: markers, masks, weights | a moved marker is one `set` patch; painted weights sum to one a vertex and are one `raw` patch |
| M4 | Grip: `ui/vr_grip.rs` as a view of the bench, on the first-person rig | a `game.grip` step is one YAML change and one `vr.grip.set` on the fake game |
| M5 | Scrub in the own game | on a game: the object's node pose at a frame equals `anim.pose` within the codec's error |
| M6 | Events and root movement | E first, then a round trip of an invented clip |
| M7 | Motion from video, in-between | fake provider: the output is a document; nothing is saved before Accept |

## 5. Lip sync

Halo 2 keeps the mouth in the sound: one jaw byte per 30 Hz tick, blended onto the
speaker's `talk` overlay ([rich-editors.md](rich-editors.md), "Sounds and facial
animation"). This bench is the **Lips** view of a sound, with the lines of one
speaker beside it.

```text
+----------------------------------------------------------------------------------------------------------+
| HERE example v  >  [C] intro  >  [S] SOUND hello_01                  SAVES TO my-lines                   |
+------------------------+--------------------------------------------------------+------------------------+
| WORLD  (o) Game        | hello_01   [In every map v] [Wave|Lips|Form|Bytes] …   | LINES  [pick who...]   |
| the speaker in the     | text   "Hello there, trooper."     [pick subtitle]     |   hello_01   edited    |
| level, the camera on   | wave   ~~^^~~~^^^~~~~-----~~~^^~~------       1.9 s    |   hello_02   ok        |
| the head, saying the   | words  | hello | there |     | trooper |               |   warn_01    no curve  |
| line                   | mouth  __/^^\__/^^^\_________/^\/^^\____    57 ticks   |   warn_02    check     |
|                        |        draw on the track  [From the sound] [Align]     | ---------------------- |
| [Say in game]          |        0 s                1 s                  1.9 s   | PERMUTATIONS           |
| ---------------------- |        |------------------|----------------------|     |   0  1.9 s  57 ticks   |
| IN THE GAME            | +----------------------+  Preview on [pick biped]      |   1  2.1 s  63 ticks   |
| bipeds #3 speaking     | | the face: the talk   |  onset 0.4   release 0.2      | ---------------------- |
| jaw 0.42 at tick 31    | | overlay at the       |  (o) Draft ( ) Game ( ) Diff  | [Line from text...]    |
|                        | | playhead's weight    |  [>] play   [Say in game]     | [Align all]            |
|                        | +----------------------+                               |                        |
|                        | CHECK  jaw open in silence at 1.2 s                    |                        |
+------------------------+--------------------------------------------------------+------------------------+
```

| Edits | Tags and fields | Written as | Reaches the game |
|---|---|---|---|
| A mouth curve | the gestalt's (`ugh!`) extra info for one `snd!` permutation | `raw` at the curve's span (`Gestalt::mouth_span`) | Raw; **S**: whether a sound that is playing reads it again |
| A curve where there is none, or of another length | the extra-info resource and its descriptors | the package's `sound` item: `<line>.mouth` beside the WAV | Shape, reload |
| The jaw's response | the unit's `lip_sync_onset_weight` and `lip_sync_release_weight` | `set` | Field |
| The pose blended | the graph's `talk` overlay, frame zero | bench 4 | there |
| Who says what | `udlg` vocalisations | `set` | Field |
| A new line | a `snd!` from a WAV or a cloned voice ([voice-cloning.md](voice-cloning.md)) | `new` (`import.sound`, `voice.commit`) | reload |
| Facial sequences | weight keys per pose frame ([the note](../../formats/tags/notes/2026-11-24-facial-sequences.md)) | not edited: no retail sound is known to have one | |

The loop: play and scrub draw the face at the playhead's byte (`sound.face`). **Say in
game** is `game.preview {what: "speech", target, speaker}`: the unit says the line, a
private camera sits on its head, and the jaw's weight is read each tick. Diff is the read
weights over the drawn curve.

| AI tool | Does | Through |
|---|---|---|
| Align | the line's words where they are said, by their spelling and the audio, and a shape for each part of them (built; no model and nothing sent) | `lips.do` `fit`, `from_words` |
| From the sound | loudness per tick with a gain and a smoothing (built) | `sound.mouth` |
| Line from text | the cloned voice says it, its loudness draws the curve, the face plays it | `voice.clone.say`, then `lips.do` `from_sound` with `line` |
| Check | a jaw open in silence, flat over speech, a length that is not the sound's | `sound.mouth.check` |

| API | Methods |
|---|---|
| Have | `sound.read`, `sound.play`, `sound.stop`, `sound.mouth`, `sound.face`, `sound.measure`, `lips.*`, `voice.*`, `anim.pose`, `game.preview {what: "sound"}`, `game.audio` |
| Add to Studio | `sound.mouth.check`, `dialogue.list`, `game.preview {what: "speech"}` |
| Add to the game | `audio.speak {object, sound}`; the jaw's weight in `world.object` |

| Slice | What | Proof |
|---|---|---|
| L1 | The Lips view of the Sound bench shows the track, the face, the biped picker. A redraw is a `raw` patch | the `sound_mouth` tests on the patch: one stroke, one patch; drawing the file's values back removes it |
| L2 | The lines: `dialogue.list` for a `udlg` and for a cutscene's dialogue track, with each line's state | an invented `udlg`: its rows and states |
| L3 | Onset and release in the face preview | a step curve eases at the invented unit's weights |
| L4 | `sound.mouth.check` and Align | invented audio (silence, tone, silence): the check flags the open jaw, Align closes it |
| L5 | Curves for new lines through the sound item | a built map's new `snd!` reads its curve back (`Gestalt::mouth_curve`) |
| L6 | Say in game | on a game: the jaw's weight follows the curve within one tick |
| L7 | Facial sequences, only if a census of the tree finds one | the census's count |

## 6. Effect

Studio's renderer does not draw effects, so the stage is the game's picture
([live-editors.md](live-editors.md), "The subject"). The game has no method that starts
an effect; `effect.play` is the first thing this bench needs.

```text
+----------------------------------------------------------------------------------------------------------+
| HERE example v  >  [P] scenery #4  >  [F] EFFECT spark_burst            SAVES TO my-fx                   |
+------------------------+--------------------------------------------------------+------------------------+
| WORLD  (o) Game        | [Play] [Fired from v] [Show] [lamp] [Timeline|Form]    | PARTS                  |
| the effect where the   | +--------------------------------------------------+   | v event 0, at 0 s      |
| level fires it: a      | |                                                  |   |     sound              |
| placement's marker, a  | |                                                  |   |     decal  scorch      |
| material hit, a script | |   the game's picture of the effect on the stage  |   |   v particles          |
|                        | |   pad: a private camera, orbit and zoom          |   |       sparks           |
| [Fire here]            | +--------------------------------------------------+   |       smoke            |
| ---------------------- | [Fire] [Loop every 45] [Slow x0.25] [Step]    A | B    | v event 1, at 0.2 s    |
| IN THE GAME            | surface [pick material]    attach [pick marker]        |     light              |
| systems 3   live 212   | CURVE  sparks: alpha over life                         | ---------------------- |
| refused 0              | 1 |\___                                                | SELECTED sparks        |
|                        |   |    \_______             colour [gradient strip]    | bitmap [pick...]       |
|                        | 0 +------------\___ 1                                  | blend  [pick...]       |
|                        | COST   particles 212   births 40 /s   gpu 0.3 ms       | rate   40 /s           |
|                        |                                                        | life   0.3 to 0.6 s    |
|                        |                                                        | [Sprite sheet...]      |
+------------------------+--------------------------------------------------------+------------------------+
```

| Edits | Tags and fields | Written as | Reaches the game |
|---|---|---|---|
| The effect's tree | `effe`: locations, events (delay, duration), parts (the sound, decal, light, object or damage each makes), particle systems and emitters ([effects.md](../../formats/tags/effects.md)) | `set`; a part added is `block` | Field at the next fire; a `block` reloads |
| A particle | `prt3`, `PRTM`: bitmap and sequence, shader template, blend, billboard; colour, alpha, scale, rotation and frame over life | `set`; a function that grows is Shape | next fire |
| Movement | `pmov` stages and their parameters | `set` | next fire |
| Contrails, lightning, light volumes, flares, screen effects | `cont`, `tdtl`, `MGS2`, `lens`, `egor` | `set` | next fire |
| A decal | `deca`: type, layer, bitmap, radius, lifetime, fade, the next decal | `set` | the next decal placed |
| What fires it | `foot` material effects, an object's attachments, a script | read, in Links | |
| Flipbook art | the particle's `bitm` sequence, in Pixels | `raw` | Raw |

The loop: a Field write whose effect word is `NextUse` fires the effect again once
(`effect.play` at the stage pad, or **Fire here** at Here's pick). `A | B` fires the
unpatched tag beside the patched one (`patches.toggle` between fires). The cost row is
the game's own counts: `render.particles`, `render.effects`, `render.flares`, and a
refused `prt3` walk by name ([native-particles.md](../../engine/native-render/objects/native-particles.md)).

| AI tool | Does | Through |
|---|---|---|
| Sprite sheet | flipbook frames for a sequence, shaped like the frames the user picks | `image.generate` into `bitmap.sequence.*` |
| Variation | "like this, green, half as long": a duplicate with its field and function sets as one pending change | The assistant: `tag.set`, `function.set` |
| Reading | a vision model reads four frames of the loop against the note the user wrote | `ai.ask` with `render.capture_clip` frames |

| API | Methods |
|---|---|
| Have | `effect.*` (the effect as a timeline: [effect-documents.md](../../tools/effect-edit/effect-documents.md)), `fx.read` (what an effect, a particle or a decal holds: [rich-editors.md](rich-editors.md#effects-particles-decals-and-sky)), `tag.open`, `tag.subject`, `tag.set`, `tag.block.*`, `function.read`, `function.set`, `function.sample`, `function.colours`, `tag.colours`, `bitmap.sequence.*`, `bitmap.sprite.*`; the game's `render.particles`, `render.effects`, `render.flares`, `render.view`, `render.capture_clip` |
| Add to Studio | `effect.fire {tag, loop?, at?, surface?}` (planned in the method table), `effect.stats`, `decal.test` |
| Add to the game | `effect.play`, `effect.stop`, `decal.place`, `decal.clear` |

| Slice | What | Proof |
|---|---|---|
| F1 | The tree and grouped fields are the bench for every group of the table (live-editors LE7) | an invented `effe`: `fx.read` lists its events, parts and systems; a grouped field equals the same `tag.set` |
| F2 | `effect.play` in the game, the loop, the stage's picture and camera | fake game: a `NextUse` write fires once. On a game: `render.particles` counts births after Fire |
| F3 | The curve and gradient strip (rich-editors F1, C1 to C3) | a dragged stop equals `function.set`; `function.sample` matches the strip |
| F4 | Decals: surfaces by material, the chain, the `foot` links | `decal.place` on two materials, a capture each |
| F5 | The cost row and refusals | a refused `prt3` walk shows by name in the bench |
| F6 | Sprite sheets and variations | fake provider: Accept is one `raw` patch |

## 7. Light

| Task | Where | Effect |
|---|---|---|
| Set the time and sun | [The Sky tool](light-lens.md) | Preview the light in the World or the paired game |
| Edit cloud cover and layers | [Sky and clouds](light-lens.md#clouds-and-the-world-as-tags) | Save the map’s `clds` and `wrld` tags |
| Inspect a fixture | [Per-light inspector](light-lens.md#per-light-inspector) | Inspect the selected light and its source |
| Check the lightmaps | [Lightmaps](light-lens.md#lightmaps) | See each BSP’s bundle and edits awaiting a bake |
| Bake a custom map | [Bake](light-lens.md#bake) | Run the offline job, then send `lighting.reload` to the paired game |

Studio keeps the [recipe](light-lens.md#recipe) with the package. The
[GPU baker](../../engine/native-render/lighting/gpu-lightmaps.md) writes
the pages under the local data root. A lightmap tag can supply a custom
level’s charts. Maps from a shipped game keep their own lighting.

The [background scheduler](light-bake-background.md) marks the affected
pages when a source moves. The manual job and queue take priority.

| API | Use |
|---|---|
| `light.params`, `light.set`, `light.view` | Inspect and adjust the live view |
| `clouds.params`, `clouds.set`, `clouds.save` | Work with the map’s clouds |
| `lighting.lightmaps`, `lighting.bake.auto` | Read the bundle and background status |
| `lighting.bake`, `lighting.bake.queue`, `lighting.bake.result` | Start and follow a custom bake |

## Build order

| # | Bench | Why here | Waits on |
|---|---|---|---|
| 0 | B0 to B2 | every bench stands on them | nothing |
| 1 | Screen | most of it is built; the gap is four methods | `ui.reload`, `ui.open` |
| 2 | HUD | the tool is built; H1 and H2 are re-homing | `hud.kit.reload` |
| 3 | Effect | the one kind with no preview at all | `effect.play` |
| 4 | Light | the Sky and the Light tool, lightmaps and background jobs | the GPU lightmap page, the cloud experiment |
| 5 | Motion | Animate is built; Grip serves the VR work, so M4 can go first | nothing |
| 6 | Lip sync | small, and Cutscene's dialogue track needs it | Motion's face, voice cloning |
| 7 | Cutscene | uses Motion, Lip sync and Light; C1 and C2 (Plan) need none of them and can start at once | the Scripts compiler for C5 |

## Decisions

| # | Question | Proposed |
|---|---|---|
| 1 | Is lip sync a type of its own? | No: the Lips view of a sound, where the data is |
| 2 | Do UI edits become `patches.yaml` ops? | No: retail-edit and screen YAML stay the stored form, listed as rows in Patches |
| 3 | How does a HUD state reach the game? | Held inputs on the HUD only (`hud.inputs.set`, own game); never by changing the sim |
| 4 | Does a package carry baked lightmap pages? | No: the recipe. Pages derive from disc geometry, so each machine bakes its own |
| 5 | May AI motion tools see disc clips or models? | No: user files and local models only, as `ai/policy.rs` reads |
| 6 | Where do `ligh` and `lens` open? | `ligh` in Light, `lens` in Effect |
| 7 | Storyboards | a capture by default; a generated board only for a shot with nothing built |

## Not verified

- That the game reads a `nhdt` field, an `effe` field or a mouth curve again without a
  reload: each needs its `applies=` line and a run.
- That a unit made to speak by a method moves its jaw as a scripted line does.
- That the game can inject screens again under a loaded menu map (`ui.reload`): the
  package is baked into the image and injected at map load.
- That `world.object.animate` can hold a frame.
- That a baked page set can be swapped under a running level.
- The cloud experiment's parameters: none is named here.

## Related

- [frame.md](frame.md), [live-editors.md](live-editors.md), [realtime-edits.md](realtime-edits.md), [content-stage.md](content-stage.md), [game-view.md](game-view.md)
- [hud-kit.md](../../tools/hud-kit/hud-kit.md), [ui-in-maps.md](../../extensions/game/ui-in-maps.md), [vr-head-look.md](../../extensions/game/vr-head-look.md)
- [vibey-lighting.md](../../engine/native-render/lighting/vibey-lighting.md), [live-gi.md](../../engine/native-render/lighting/live-gi.md), [native-decals.md](../../engine/native-render/objects/native-decals.md)
- The game's methods: [agent-api.md](../../extensions/agent/agent-api.md)
