# The VR editor

Status: Built to the game's seams. Graphics, the headset stream, the body view and the weapon hold, the key map's editor and the headset recording are built in Studio; the game does not yet take a key map live (`vr.bindings.set`), and the headset stream and the replay's motion need a headset or a recording to show anything.
Code: `crates/apps/studio/src/ui/play/vr_editor.rs` (the page), `src/play/vr_editor.rs` (the calls and state), `src/play/vr_keys.rs` (the key map), `src/play/vr_bench.rs` (`Orbit`, the mirror camera), `src/api/vr_editor.rs` (`vr.editor.*`); `settings.list {screen}` in `crates/extensions/agent/src/menu.rs`. Tests: `studio::play::vr_keys::tests`, `studio::play::vr_editor::tests`, `studio::play::vr_editor_tests`, `agent::menu::tests::settings_list_takes_a_screen_and_answers_it_in_menu_order`.
Switch: none.

**Engine → VR** opens the page ([game-view.md](game-view.md#enable-vr)): the test scene picker, six sections as icon tabs, and the older session and rig controls folded below. It sits on the Game panel's pieces: the one game session, the VR bench and the grip inspector. It adds no second way to reach the game.

```
 VR   [Test scene · Content stage…]
 (Graphics)(Headset)(Body)(Hold)(Keys)(Record)
 ┌──────────────────────────────────────────────┐
 │ the open section: its picture, then controls │
 └──────────────────────────────────────────────┘
 line: what the last call did or why it did not
 ▸ Session and rig   (enable VR, synthetic pose, eye capture)
```

Every value is a switch, a segmented control, a picker or a bar, as the other custom editors are ([design-standards.md](design-standards.md#rule-1-no-number-boxes)). With no game paired, each section that needs one shows one line saying so.

| Section | Shows | Edits | Game calls |
|---|---|---|---|
| Graphics | the rows of Settings > Video, in the menu's order | a switch for a bool, segments for a few choices or steps, a picker for many choices, a bar for a range (sent when let go). A row set by a flag or the environment is dimmed with its source; a row that waits for a restart or the next map says so | `settings.list {screen: "video"}`, `settings.set {key, value}` |
| Headset | both eyes the headset is shown, as the game draws them | a stream switch and its rate (1 to 10 frames a second). Off while the headset service is off, with an **Enable VR** action | `vr.capture {view: "eyes"}` after each answer, into one file |
| Body | the player from outside, in the game's picture | **Body view** switch; drag the picture to walk round, the wheel to come closer; bars for around, distance and height | the mirror camera's `render.view` ([game-view.md](game-view.md#vr-bench)) |
| Hold | the weapon in the player's hands, in the same picture | a weapon picker (a dialog of `content/vr/grips`); the right hand's contact as three bars in centimetres; Undo; Save | `sim.give`, `vr.grip.set`, and the grip tag's own file ([game-view.md](game-view.md#the-grip-edit)) |
| Keys | each action and the Touch input that drives it | click an action's button, press the button on the controller; or pick the input from a list; Reset an action or all; Save | `vr.hands` while listening; `vr.bindings.set` when the game offers it |
| Record | the game's ring of headset motion, and its saved recordings | **Save the last minutes**, a recording picker, speed, Replay and Stop | `vr.record.status`, `vr.record.save`, `vr.recordings`, `vr.replay`, `vr.replay.stop` |

## Graphics

The rows are the game's own registry (`settings::Def`, `crates/extensions/game-core/src/setting_defs.rs`), the one Settings > Video lists. `settings.list` takes a `screen` and answers that screen's rows in the menu's order, each with its `screen` and `order`. A change is one `settings.set`; its answer replaces the row, so the page shows what the game holds, including `pending` for a setting whose `apply` is `restart` or `next_map`. The page sets only keys that the Video list holds.

## Headset

While the stream is on, the headset service is on and no other VR call is waiting, Studio asks for the next frame when the rate's interval has passed. Frames overwrite one file in the temp directory (`studio-vr-<pid>-stream.png`), so a stream never fills the disk. A replay moves what the headset sees, because the game draws from the pose path the replay feeds.

## Body and hold

The body view is the bench's mirror camera with an orbit: `azimuth_deg` left of where the player faces (35 at the start), `distance_m` along the ground (0.8 to 8, 2.5 at the start) and `height_m` of the eye (0.2 to 3, 1.5 at the start), looking at the chest. It follows the player and replaces the game's own view while on; turning it off sends `render.view {reset: true}`.

Picking a weapon gives it to `player.0`, turns the body view on, and opens `content/vr/grips/<weapon>.grip.yaml` in the grip inspector. A drag of a contact bar is the inspector's drag (`game.grip`): it is sent to the game while the session holds the edit lease and is kept locally in View. **Save** writes the same grip tag file the VR grip tool edits ([studio-redesign.md](studio-redesign.md)). The hold's sliders (support hand reach, shoulder, damping) stay in the Game panel's VR bench.

## Keys

A **slot** is one row of the headset's control map (`input_hands::headset::BINDINGS`): jump, crouch, fire, reload and use, melee, grenade, switch weapon, flashlight, grenade type, and the left stick's crouch. The Menu rows belong to the headset app and are not listed. A rebind puts a slot on an input; the slot that held that input takes the one the first slot leaves, so every input drives one slot (`KeyMap::bind`).

Listening reads the game's pad (`vr.hands`) every 80 ms and takes the first input pressed. An input already down when listening starts counts after it is let go. The map is `content/vr/bindings.yaml`; a save keeps its other lines and comments, and a slot the file does not name keeps its factory input. `vr.bindings.set {bindings: {slot: input}}` sends the map to a game that offers it. The game's pad conversion reads the fixed table today, so the editor says "the game does not take a key map live yet" and the saved file waits for that method.

## Record

The game keeps the headset's last samples in a ring while a headset posts. **Save the last minutes** writes it to a file (`vr.record.save`), lists the recordings and picks the new one. **Replay** feeds a file through the game's pose path at the chosen speed; the headset, body and hold views follow it, and **Stop** reads the hand ray's aim error ([agent-api-input.md](../../extensions/agent/agent-api-input.md#recording-and-replay-the-owners-headset-motion-through-the-real-game-code)).

## For agents

`vr.editor.*` drives each section and `vr.editor.status` reads the whole page ([agent-api-pairing.md](agent-api/agent-api-pairing.md)). The controls answer `{requested: true}` and the window acts; the key map's `bind`, `reset`, `cancel` and `save` need no game.
