# Markerless capture

Status: Built.

| Stage | Interface |
|---|---|
| Capture | `body_camera::Session` opens a Mac camera or a local video. In the browser the page does (`body_camera::page`), and `mocap::landmarks::frame` makes a frame of the 33 points its model finds. |
| Keep | `mocap::Take::to_bytes` stores a versioned MessagePack take in its package. |
| Preview | `mocap::Live::step` fits an incoming frame with a One Euro filter. |
| Clean | `mocap::solve` fills gaps, fits the rig and bakes it at 30 frames per second. |
| Save | `anim_edit::to_clip` supplies the base document for Studio's animation save. |

## Capture and keep

| Value | Meaning |
|---|---|
| `Frame::time` | Source presentation time in seconds. |
| `joints`, `root` | Metres with X to camera right, Y up and Z towards the camera. The joints are relative to the hip and the root is relative to the camera. |
| `seen`, `flat` | Joint visibility and normalised image coordinates. Image origin is the top left. |
| `Take::height` | Actor height for scaling root motion to the target rig. Vision supplies a reference height when it lacks sufficient depth metadata. |
| `Take::shape` | Width and height of the source picture, for placing the bones without it. |

`crates/platform/body-camera` uses AVFoundation and Vision 3D on macOS 14 or later. Only starting a camera session can request camera permission. The live queue keeps the newest result, and the file queue processes every decoded frame in order. [Apple Vision body pose](https://developer.apple.com/documentation/vision/identifying-3d-human-body-poses-in-images).

Drain `Session::next` from the page. A `NobodyThere` event has its timestamp and image available via `take_untracked`; recording a frame with zero visibility preserves that interval on the take timeline. `body_height` supplies the most recent height from a consumed frame.

```sh
cargo run -p body-camera --example file -- VIDEO
```

Pictures stay in memory unless the page's person keeps them, and then in a file of their own. The take contains only the source description, joint data, timestamps and height. The file example prints one result per decoded sample.

## Fit and clean

| Setting | Behaviour |
|---|---|
| Map | `Map::guess` matches normalised Halo node names, including `bip01` spellings. `Map::set` edits the assignments and missing list. |
| Smooth | Separate body, arm and head cutoffs with forward and backward passes. Keep the snap increases the cutoff during quick movement. |
| Foot plants | Low, slow ankles enter contact with separate release thresholds. Edited contacts supply source times, hold and ease; an empty edited list disables holds. |
| Trim and loop | Trim starts at its first source time and stops before its end time. Join blends the tail into the first pose. Stay on the spot keeps root travel vertical. |
| Hands and limits | Hand settings pose mapped finger descendants from rest. Limb limits constrain flexion, and the arm clearance setting redirects wrists crossing the torso. |
| Fixes | `Clean::fixes` puts a joint somewhere at one moment. Measurements within `Fix::NEAR` seconds are left out and the joint passes through it. |
| Settled | `Clean::settled` lists guesses that look right. They leave `Solved::guesses` and change no movement. |

`crates/tools/mocap/src/rig.rs` fits rotations from directions and bend planes with fixed local translations. Reverse-bent knees use the rig's own flexion side; an interstitial leg node retains its rest transform. Held feet use analytic two-bone IK and pelvis correction. Missing measurements interpolate between available samples and appear in `Solved::guesses` as source-time intervals.

A `Solved` frame contains parent-local xyzw rotations in graph order and a root offset in rig units along +X forward, +Y left and +Z up. The timeline fits the game clip's signed 16-bit frame count. A take with no usable measurements or a trim outside that frame count yields an empty solve.

## Read a take

| Call | Answer |
|---|---|
| `curves(take, clean, groups)` | Each body part's movement before and after cleaning, on one scale. |
| `busy(frames, group)` | How much a part moves in each frame, for the tracks of a recording. |
| `action(take)` | Where the movement begins and ends, or `None` for somebody who stands still. |
| `joints_at(take, clean, time)` | Where the clean movement has each joint. |
| `sliding(solved, from, skeleton, map)` | The furthest a planted foot slides, in metres. |

## Join the game's clips

`into_game(solved, skeleton, map, joins, around)` in `crates/tools/mocap/src/join.rs` blends the solve with the clip before and the clip after, repeats it, and takes the legs, the torso or the hands from a stance. The result is a `Solved` that `to_clip` accepts.

## Save to the game

| Step | Call |
|---|---|
| Rest rig | Read graph nodes and pair them with `App::anim_rest(doc, model)` in graph order. |
| Clip | `anim_edit::to_clip(&solved, &skeleton)` builds a base `AnimDoc`. |
| Open as a draft | `app.anim_new(graph, clip.name(), clip.frames())`, then `app.anim_doc_mut(id)?.become_copy_of(&clip)`. |
| Save in a package | `app.anim_save(id, package, AnimationPlacement { mode, class, weapon_type, action: Some(action) })`. |

`crates/tools/anim-edit/src/mocap_clip.rs` reduces the solved transforms through `tags::anim_keys`. The existing package builder encodes them into a local, non-inherited `jmad` graph. Body displacement is a translation channel on the first hierarchy root.

## Not verified

Live camera behaviour and the fit on a person and a disc rig need a Studio session. The synthetic fit tests check bone lengths, contact movement, knee direction, wrist gaps and sampling at several input rates. The bridge test decodes a written base clip to check rest translations and sampled motion.
