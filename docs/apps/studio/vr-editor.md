# The VR editor

Status: Built to the game's seams. The workspace, the headset stream, the body view and the weapon hold, the key map's editor, the VR settings and the headset recording are built in Studio; the game does not yet take a key map live (`vr.bindings.set`), and the headset stream and the replay's motion need a headset or a recording to show anything.
Code: `crates/apps/studio/src/ui/play/vr_editor.rs` (the workspace: header, canvas, inspector), `ui/play/vr_inspector.rs` (Hold, Body, Controls, Settings, Test pose), `ui/play/vr_perf.rs` (Performance), `ui/play/vr_scene.rs` (Scene and Start), `ui/controls/pane.rs` (its controls), `src/play/vr_editor.rs` (the calls and state), `src/play/vr_keys.rs` (the key map), `src/play/vr_bench.rs` (`Orbit`, the body camera), `src/api/vr_editor.rs` (`vr.editor.*`); `settings.list {screen}` in `crates/extensions/agent/src/menu.rs`. Tests: `studio::ui::play::vr_editor::tests`, `studio::play::vr_keys::tests`, `studio::play::vr_editor::tests`, `studio::play::vr_editor_tests`, `studio::headless::frame_shots::the_vr_workspace_shots`, `agent::menu::tests::settings_list_takes_a_screen_and_answers_it_in_menu_order`.
Switch: none.

**Engine → VR** opens the workspace ([game-view.md](game-view.md#enable-vr) has its parts): a header with the scene (the Maps picker's level cards, with **Content stage** beside the search), **Start VR test**, the **Headset** menu, **● Rec** and **Screenshot**; one picture on the left with its **View**; an inspector on the right with worded tabs and the **Test pose** fold. The header wraps when the status and capture actions do not fit; the inspector section picker replaces its tabs when they do not fit. The canvas keeps 480 points where the available width permits. It sits on the Game panel's pieces: the one game session, the VR bench and the grip inspector. It adds no second way to reach the game.

```
 VR  Scene ▾  [Start VR test]            (● Headset · USB · 72 Hz ▾)  ● Rec ▾  Screenshot ▾
 ──────────────────────────────────────────────────────────────────────────────────────────
 View  Headset | Left eye | Body | Wide        │ Performance  Hold  Body  Controls  Settings
 ┌──────────────────────────────────────────┐ │ the open tab
 │ one picture, fitted                      │ │
 └──────────────────────────────────────────┘ │
 one muted line: what it is, or what is wrong  │ ▸ Test pose
```

Every value is a labelled row with its number beside the bar, a switch, a segmented control or a menu, as the other custom editors are ([design-standards.md](design-standards.md#rule-1-no-number-boxes)). The global game menu shows the session state and offers **Pair over lab**.
Offline, **Headset** offers the local USB check and the preview points to
the scene picker. **Start VR test** appears once, beside the picker.

Launch progress and errors appear below the picture. A writable session
with VR disabled offers **Turn VR on** in the eye preview. The headset
menu shows the route and refresh rate while streaming. Frame rate and
latency belong to **Performance**.

| Part | Shows | Edits | Game calls |
|---|---|---|---|
| Headset, Left eye | the left eye, cut to the lens's centre or whole | the Studio preview rate (1 to 10 frames a second) on **Settings** | `vr.capture {view: "eyes"}` after each answer, into one file |
| Body | the player from outside, in the game's picture | drag to walk round, the wheel to come closer; **Round**, **Away**, **Eye height** and **Reset camera** on the **Body** tab | the body camera's `render.view` ([game-view.md](game-view.md#vr-bench)) |
| Hold | the weapon in the player's hands | a weapon menu (`content/vr/grips`); the hold's A/B sets and rows; the right hand's contact in centimetres; Undo; Save | `sim.give`, `vr.tuning.set`, `vr.grip.set`, and the grip tag's own file ([game-view.md](game-view.md#the-grip-edit)) |
| Controls | each action and the Touch input that drives it | click a binding, press the button on the controller; **Reset** on a changed row; Reset all; Save | `vr.hands` while listening; `vr.bindings.set` when the game offers it |
| Settings | a Pause menu button, then the rows of Settings > Video, grouped Picture, Comfort, Input (VR) and Video (the flat picture's) | segments for a few choices, a menu for many, a row for a range (sent when let go) | `settings.list {screen: "video"}`, `settings.set {key, value}` |
| ● Rec | the game's ring of headset motion, and its saved recordings (read when the list opens; seven rows, then it scrolls) | **Save the last minutes**, a recording, speed, Replay and Stop | `vr.record.status`, `vr.record.save`, `vr.recordings`, `vr.replay`, `vr.replay.stop` |

## Quest apps on USB

Open **Headset** and choose **Check Quest apps** to inspect the headset
on this computer's USB port, even with no game running. Studio keeps the
last result and its age until another check or a new game connection.
Lab sessions hide this local check. Streaming and pairing work independently.

| Row | What Studio checks |
|---|---|
| Viewer | The streaming app `com.h2recomp.quest` |
| Standalone | The on-device game `com.h2recomp.quest.game` |
| Game files | A non-empty `disc/default.xbe`, `disc/maps/mainmenu.map` and `libh2game.so.stamp` in the standalone app's files |
| Last launch | The most recent standalone attempt and time to its first game image, when reported |

The launch report can outlive the running process. A first game image
confirms the local renderer submitted a frame. It cannot tell whether the
headset displayed it or whether a level loaded.

**Copy command** copies the missing installation step for the repository
root. Studio leaves the headset unchanged. The [standalone app](../h2host/quest.md)
checks the pack against its APK on launch. File presence alone cannot
confirm a matching build or a successful boot.

## Settings

The rows are the game's own registry (`settings::Def`, `crates/extensions/game-core/src/setting_defs.rs`), the one Settings > Video lists. `settings.list` takes a `screen` and answers that screen's rows in the menu's order, each with its `screen` and `order`. The tab shows every row of that screen, in groups (`play::vr_editor::SettingGroup::of`): keys under `vr.` or named `*.vr_*` go to Picture, Comfort or Input, the rest (field of view, lighting, shadows) to Video.

The headset has no debug menu, so these rows are where the graphics change. **Pause menu** (`vr.editor.pause_menu`, the game's `editor.pause_menu`) opens the game's own pause menu: a game Studio holds hides Start from its guest (`NoStart`), and this request is the one press the gate lets through. A change is one `settings.set`; its answer replaces the row, so the tab shows what the game holds, including `pending` for a setting whose `apply` is `restart` or `next_map`. The page sets only keys that the Video list holds.

## Headset

The connection menu distinguishes the eye-stream client route from a held pose. A held pose can come from the headset or the test-pose control; it does not prove tracking health. Missing route data is reported as no eye client reported, and the service listening mode is not used to infer a client route. Performance shows recent samples and hides them while the game is unpaired or VR is off.

While an eye view is shown, the headset service is on and no other VR call is waiting, Studio asks for the next frame when the rate's interval has passed. Frames overwrite one file in the temp directory (`studio-vr-<pid>-stream.png`), so a stream never fills the disk. A replay moves what the headset sees, because the game draws from the pose path the replay feeds.

## Body and hold

The body view is the bench's mirror camera with an orbit: `azimuth_deg` left of where the player faces (35 at the start), `distance_m` along the ground (0.8 to 8, 2.5 at the start) and `height_m` of the eye (0.2 to 3, 1.5 at the start), looking at the chest. It follows the player and replaces the game's own view while on; turning it off sends `render.view {reset: true}`.

Picking a weapon gives it to `player.0`, switches the picture to **Body** (which turns the body camera on), and opens `content/vr/grips/<weapon>.grip.yaml` in the grip inspector. A drag of a contact row is the inspector's drag (`game.grip`): it is sent to the game while the session holds the edit lease and is kept locally in View. **Save** writes the same grip tag file the VR grip tool edits ([studio-redesign.md](studio-redesign.md)). The hold's rows (support hand reach, shoulder, steadying) are the VR bench's, on the **Hold** tab and in the Game panel.

## Keys

A **slot** is one row of the headset's control map (`input_hands::headset::BINDINGS`): jump, crouch, fire, reload and use, melee, grenade, switch weapon, flashlight, grenade type, and the left stick's crouch. The Menu rows belong to the headset app and are not listed. A rebind puts a slot on an input; the slot that held that input takes the one the first slot leaves, so every input drives one slot (`KeyMap::bind`).

Listening requires a paired game; reset and save remain available offline. Listening reads the game's pad (`vr.hands`) every 80 ms and takes the first input pressed. An input already down when listening starts counts after it is let go.

The map is `content/vr/bindings.yaml`; a save keeps its other lines and comments, and a slot the file does not name keeps its factory input. `vr.bindings.set {bindings: {slot: input}}` sends the map to a game that offers it. The game's pad conversion reads the fixed table today, so the tab says the map is saved for later and the saved file waits for that method.

## Record

The game keeps the headset's last samples in a ring while a headset posts. **Save the last minutes** writes it to a file (`vr.record.save`), lists the recordings and picks the new one.

In **● Rec**, choosing a recording selects it as the bench motion source; the same selection appears on **Body**. Selection and speed are held while a replay is running; stop it to change them. Saving is available after the game reports samples.

**Replay** feeds a file through the game's pose path at the chosen speed; the headset, body and hold views follow it, and **Stop** reads the hand ray's aim error ([agent-api-input.md](../../extensions/agent/agent-api-input.md#recording-and-replay-the-owners-headset-motion-through-the-real-game-code)).

## Saved Performance records

The Performance view's **Record** writes one `{"t_ms", "status"}` line a sample to `<data root>/studio/vr-perf/vr-perf-<unix seconds>.jsonl` (`src/play/vr_perf.rs`). `vr.editor.perf` reads them back with no game and no window:

| Call | Answer |
|---|---|
| `vr.editor.perf {}` | `{dir, recordings: [{file, bytes}], truncated}`, newest first, 500 at most |
| `vr.editor.perf {file}` | `{file, partial_last_line, view, summary}` |

`view` has the shape of `game.vr {op: "perf"}` and covers the whole record: `window_s` is the record's length, and `latest`, `latency` and `bottleneck` are its last sample. `summary` is the Copy button's text.

`file` is a bare name from the list (ASCII letters, digits, `-`, `_`, `.`, ending `.jsonl`, not starting with `.`); a path is `INVALID_PARAMS`. A link or folder, a file over 64 MiB or 14,400 samples, a line that is not a sample, or a `t_ms` that goes backwards is `FAILED` with the line named. A cut-off last line with no newline is left out and sets `partial_last_line`.

## For agents

`vr.editor.*` drives each section and `vr.editor.status` reads the whole page ([agent-api-pairing.md](agent-api/agent-api-pairing.md)). The controls answer `{requested: true}` and the window acts; the key map's `bind`, `reset`, `cancel` and `save` need no game.
