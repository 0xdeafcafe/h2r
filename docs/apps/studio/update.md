# Updates and restart

Status: Built. Native and browser restart records have round-trip tests. Window and browser reload timings are measured through the interfaces below.
Code: `crates/apps/studio/src/update.rs` and `src/update/` (executable publication), `src/main.rs` and `src/restart_window.rs` (window and relaunch), `src/app/restore/` (checkpoint and recovery), `src/app/shell/restore.rs` (document records), `src/ui/restart_views.rs` (view records), `src/restart_record.rs` (shared validation), `src/api/update.rs` (agent interface), `src/web/restart.rs` (browser).
Switch: none.

## Restart when built

| Item | Watched | Ready |
|---|---|---|
| Studio in a standard Cargo target | The path to the Cargo executable | Cargo has released the profile lock, the published executable matches the completed Studio unit, and the executable's headers and file ranges fit |
| Installed Studio | The executable at the running path | Its identity changes and the executable's headers and file ranges fit |
| The game | The `h2` that Studio started | Its identity changes and remains stable through the next poll |
| A setting that needs a restart | A reason Studio has recorded | **Restart ick** is shown, with the reason, until Studio restarts |

**Restart when built** in Settings is on by default for dev builds. A
completed Cargo Studio unit prompts an automatic restart. Studio puts
**Restart to update** in the title row, beside the search box, and defers the restart while
a drag, dialog, text field, or document load is active. The setting is
available while a restart waits, and the bar also offers manual restart.
Installed executables offer a manual restart. Cargo's receipt covers the
Studio binary unit. The profile lock is held from the final check to
launch, so another Cargo build cannot replace the verified image in that
interval. A Windows Cargo build runs Studio from a copy beside the binary
so the source executable is available to the linker.

A restart writes the workspace before closing the current window or
letting go of its socket. A failed preflight or final write leaves the
current window open and puts the reason in Output.

The **Rebuild the game** command uses the separate [engine edit loop](engine-loop.md).
It keeps Studio open while it rebuilds and restarts the game or renderer.

## The workspace

A plain launch opens [Home](home.md#what-is-in-front-at-the-start) in front
and the saved workspace as tabs behind it. Explicit document arguments open
the requested document. A relaunch carries the workspace in its handoff
file, goes back to the page that was in front, and uses its original arguments for settings such as the data folder
and socket. It creates the window with the saved size, location, display
and full-screen state, then shows the saved page's name with an opening
state while its level loads. Exact window position is subject to what the
window manager exposes. If a display is gone, the window manager places
the window on an available display.

The shell applies the layout first and resolves document and view records
against the data that opens. Output names records that can no longer be
resolved. Input prevents deferred records from changing the current
selection, scroll or front page. The level worker can finish its read
while the user works elsewhere.

| Page | Record |
|---|---|
| All open documents | Tab order, front page, last-used tabs, pane layout and widths, navigation links and lenses where available |
| World | Map or package, camera pose and lens, tool, placement selection by scenario object ID or unique row identity |
| Library and Outliner | Search, filters, folds, scroll and selection where the names still resolve |
| Tag | Tag address and scope, preview or pinned tab, lens, field and block view, searches, folds, and applicable preview pose |
| Scripts, Cinematics, Skybox | Their level tabs, the active saved cinematic draft and Skybox view |
| Playlists and Rules | File or available default, playlist entry, Rules lens and cursor when its source still matches |
| UI Screens and HUD | Screen and state or HUD source and tag, with selected item or widget where it still resolves |
| Voice, Forge, skull sets and campaigns | Saved source, selection where it still resolves, and supported page filters |
| Game Content, Package and authored assets | Game Content query and filter, package item, or source asset reference |
| Material and Sound | Material graph, saved sound project or imported WAV or FLAC, with supported preview state |
| History | Filters, entry key, detail key and comparison view |
| Other linked pages | The route and its lens from the page registry |

Preview state is kept for Model, Bitmap, Material, Effect, Rig, Clip and
Skybox views. It is applied as the corresponding picture is opened. A Rig
character is looked up on the loaded map, and a retail Clip is looked up by
its unique name. Modal preview settings are local to the dialog. GPU
resources are recreated on demand. A rendered retail mix without a saved
project, a Live playlist working copy without a file, and a translated
source preview without a persistent source cannot reopen. A Forge base
placement needs a stable identifier to be selected again.

Native checkpoints live in `<data>/studio/session.json` with a previous
readable copy. The writer encodes and replaces the file off the window
thread every three seconds when the state changes, on quit, and before
relaunch. The checksummed record accepts the old unwrapped workspace
format. A run marker reports an unexpected exit once at the next launch.
If the same record is implicated in two consecutive failures, Studio opens
Home with its default workspace and holds the failed record for inspection.

Browser Studio stores checkpoints in IndexedDB and keeps a current-tab
checkpoint for reload. A reload of the tab goes back to its page
(`browser-reload.json`), and a new visit opens on Home with the tabs behind
it. It reopens data for which the browser has a resident
copy or permission. If the browser needs the person to grant access, it
prompts for the source before applying the level's records. The browser
owns window and display placement and any full-screen permission. Its
Performance timeline records **Studio workspace restore** from handing
the saved record to the editor until the pages have been applied.
The crash counter detects editor panics in the tab.

### Unsaved work

| Editing state | What happens at restart |
|---|---|
| Strings drafts | The record keeps exact drafts, timestamps, undo and redo with its own version and checksum. After a crash, journal text newer than the checkpoint appears under **Recover unsaved text** on Home |
| Other unsaved editors | The save question lists the pending edits before the window closes. Save writes them to their owning documents. Explicit discard drops them |
| Browser edits beyond Strings | The browser's page-leave confirmation asks before it discards pending edits |

File-backed content that has already been saved reopens from its source.
Undo stacks that reference a live map revision, and editing stacks in
ImGui or Monaco, do not travel with a saved file.

### Processes

Studio's game and renderer end with their owner. The workspace holds
editor state and stable document references. A supervisor would have to
own both child processes and the play-copy scratch files, lease control to
one UI session, verify protocols and the document revision before reuse,
reconnect the picture streams, and reap abandoned sessions. The editor's
restart record can then restore views against the reattached document.

## Agent API

| Method | Result |
|---|---|
| `studio.update` | `{studio:{update_ready, watching, can_restart, restart_when_built, can_restart_when_built, restart_deferred}, game:{out_of_date}, restart_needed, items}` |
| `studio.restart {"what":"studio"}` | `{requested, held, from_pid}`. A held request waits on the save question |
| `studio.restart {"what":"status"}` | `{state, pending, from_pid?, first_frame_ms?, usable_frame_ms?, parts?}`. Parts include window, layout, level, documents, World, History, Strings and views as applicable. A part reports its result, its time in milliseconds and its completion time since process startup |
| `studio.restart {"what":"game"}` | Stops and starts the game Studio owns |

For ten consecutive runs, open a level and two other tabs, move the World
camera, select a placement and reorder the tabs. Record `shell.tabs` and
`view.camera` before the first restart. Ask for each restart from the current
socket. Once the new socket answers, read its status until `pending` is false
and `usable_frame_ms` is present. Check `from_pid` against the request, compare
the document order, front page and World selection IDs with the first result,
and record both frame times and the completion time of each part.

```sh
h2 studio shell.tabs
h2 studio view.camera
h2 studio studio.restart '{"what":"studio"}'
```

```sh
h2 studio studio.restart '{"what":"status"}'
```

The first-frame clock starts on entry to Studio's process. It covers
registration, window and graphics setup, and the first presentation.
Time across the old process's checkpoint and spawn separately from the
request and the new socket. For a crash or ordinary launch, `from_pid`
can be absent.
