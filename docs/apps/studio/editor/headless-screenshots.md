# Studio headless screenshots

Status: built. Code: `crates/apps/studio/src/headless.rs`, `script.rs` and `probe.rs`.

Studio renders six frames offscreen (no window) and writes the last:

```
cargo run --release -p studio -- --disc <iso> --pick <map> --screenshot out.png [--size 1600x1000] [--scale 2]
```

With `H2_STUDIO_SHOT_DIR=<dir>` set, every frame a headless test captures
(`Headless::capture`) is also written there as `<test>-<n>.png`, named by the
test's thread:

```sh
H2_STUDIO_SHOT_DIR=shots cargo xtask test -p studio -E 'test(/headless/)'
```

`headless::text_quality::studio_text_stems_and_edges` measures stem
coverage and edge sharpness through the same renderer as the window.
It writes `studio-text.png` in the capture folder. Read the pairs of
light and dark rows from top to bottom at 1×, 1.5× and 2×. The left
column uses Selawik with automatic oversampling as a reference. The
right column uses the kit's body font and current palette. View at
actual size to judge the edges.

A test that measures something writes its figures there too, as
`<test>.txt` (`headless::note`), since a runner drops what a passing test
prints. Without that folder they go to `studio-figures` in `$RUSH_KEEP`, else
in the temporary folder.

The flags that set the scene up:

| Flag | Effect |
| --- | --- |
| `--pick <map>` | open this map in the scenario tool |
| `--tool tags --tag <group>:<path>` | focus the Map tool's Tags tab and show a tag of the open map |
| `--tags-map <map>` | browse another map of the source in the Tags tool (`shared`, `single_player_shared`); `--tag` then picks one of its tags |
| `--halo1 <iso\|dir>` | open a Halo 1 source (else `$H1_ISO`, `$H1_MAP_DIR`, `disc/halo1.iso`) |
| `--mappack <iso\|dir>` | open the Map Pack (else `$H2_MAPPACK_ISO`, `mappack.iso` beside the disc, `disc/mappack.iso`) |
| `--halo1-map <map>` | show a map of it, read-only |
| `--package <dir>[#H1\|#H2]` | open a package from the Maps list (a converted map's variant by its sandbox) |
| `--overlay on\|off` | switch the Halo 1 overlay |
| `--select <block>:<index>` | select a placement (`vehicles:0`, `netgameequipment:3`) |
| `--focus` | frame the camera on the selection (F) |
| `--camera <yaw>,<pitch>,<distance>` | orbit the camera (degrees, world units), after `--focus` |
| `--tool scenario\|scripts\|playlists\|ui-screens\|hud` | show that tool (`scenario` selects Map; `scripts` its Scripts tab) |
| `--hs-doc <file>` | name builtins in the Scripts tab from this script documentation listing ([rich-editors.md](../rich-editors.md#scripts)) |
| `--hud-map <map>`, `--hud-package <key>` | open a map of the source (or a package) in the HUD tool |
| `--hud <nhdt>` | show that HUD (its full name, or its last part: `masterchief`) |
| `--hud-widget <name>` | select that widget |
| `--ui-screen <screen>/<state>` | pick a screen of ours on the UI screens page |
| `--ui-press <inputs>` | then press these on it (`up,right,a`) |
| `--hopper <file>\|default --playlist <1..16>` | open a playlist file (or the default lineup) at a playlist |
| `--preset <n>` | pick historical preset `n` for that playlist |
| `--dialog edit-target\|unsaved` | open the package picker, or nudge the selection and ask to quit |
| `--nudge <x>,<y>,<z>` | move the selection by that much, as an edit |
| `--no-disc` | open no disc and no Halo 1 source (the first run) |

Scripted input runs over the settled frames to show states the flags cannot
set up. The written frame can be cropped and annotated:

| Flag | Effect |
| --- | --- |
| `--do '<step>; <step>...'` | `hover`, `click`, `rclick`, `dclick` or `move` a target; `down`, `up`; `drag <target> => <target>`; `reveal <target>` scrolls it into sight; `type <text>`; `key [cmd+\|ctrl+\|shift+\|alt+]<name>[*n]`; `hold <key>` and `release <key>`; `until <target>` (it is drawn) and `gone <target>`, for 20 seconds at most; `wait <frames>`; `sleep <ms>`; `wheel <dy>` |
| `--crop <target>` (repeatable) | write only the union of these targets' rectangles |
| `--pad <points>` | grow the crop by this much (default 8) |
| `--crop-height <points>` | make this tall from its top |
| `--callout <target>=<badge>` (repeatable) | draw an orange box round the target with the badge on it |

A target is a point `x,y`, a window `win:<name>`, or a widget
`[<window>>]<label>[#n]`, each optionally `@dx,dy` from its top left rather
than its centre. Aim at an id where there is one: words change more often.

| Target | What it is |
| --- | --- |
| `win:##menu-row`, `win:##studio-bar`, `win:##status-row` | the menus, the toolbar and the status bar |
| `win:###screen-world`, `win:###pane-world-level`, `win:###pane-world-properties` | the World's picture and its panes: `###pane-<screen>-<pane>` |
| `win:###pane-window-console` | a pane at the foot, once it is open |
| `win:##Popup`, `win:##Tooltip`, `win:##Combo` | the menu or list in front, the tooltip, a combo's list |
| `##menu-row>VIEW`, `###menu-reset-layout`, `###menu-group-layout` | a menu's title, a command by its catalogue id, a submenu |
| `strip-world>##rotate` | a tool of the World's strip, by its id |
| `pane-world-level>###netgame_equipment`, `###place:netgame_equipment:0` | a group in Level, and one thing in it |
| `pane-world-properties>###placed-respawn-time-name` | a field's name in Properties |

Widgets are found by label through Dear ImGui's test-engine hooks
(`studio::probe`; the `test-engine` feature of `dear-imgui-rs`): `ItemAdd`
gives each item's rectangle and window, and `ItemInfo` its label. Combos do not
report a label, so scripts' labels are also hashed on each item's window ID
stack and matched by ID. The hooks record only headless renders. Set
`H2_EDITOR_PROBE=1` to print every window and widget the last frame drew.

```
h2studio --disc disc/halo2.iso --pick ascension --select netgameequipment:0 \
  --do 'click ##menu-row>VIEW; hover ###menu-frame-all' \
  --crop '##menu-row>VIEW' --crop 'win:##Popup' --screenshot menu-view.png
```

![The View menu open with one row highlighted, cropped to the menu](../../../images/editor/menu-view.png)

*The command opens the View menu, hovers an item and crops to the menu.*

`scripts/editor-screenshots.sh` renders the pictures of Studio in these docs this
way into `docs/images/editor/`. It names a shot whose target is no
longer drawn, leaves that shot's old picture and exits 1. The
`headless::tests::renders_the_studio_offscreen` test does the same over an
invented scenario and skips when the machine has no wgpu adapter.

## Studio tour

| Stage | What runs |
| --- | --- |
| Open | Three headless Studios divide the steps. Each uses its own socket, temporary data, cache and settings. The tour opens the supplied disc through the agent API. |
| Photograph | The worker applies the step's calls and asks `shell.capture` to draw until the page settles, then writes a 2× PNG and collects the layout findings. A timeout keeps the last frame and records the work still pending. |
| Report | The tour reaps its child processes, writes contact sheets by area and theme, and saves `results.json` with timings, findings, errors and paths. A failed step leaves the rest of the queue available. |

```sh
cargo xtask studio-tour --studio target/debug/h2studio --disc disc/halo2.iso
```

Use a built Studio with the matching `level-view` next to it for World and BSP
captures. The workers use Studio's isolated serve mode. The game stays off,
and the Playlists editor uses the local fixture without a Live account.

| Option | Effect |
| --- | --- |
| `--disc PATH` | Read the person's local disc image. Default is `H2_DISC`, then `disc/halo2.iso` in the checkout. |
| `--jobs N` | Run up to N workers. Default is three. |
| `--only PATTERN` | Match step IDs with `*` and `?`. Plain text matches any ID containing it. Quote patterns such as `'bsp-*'` in the shell. |
| `--theme dark\|light\|both` | Default is both. A drawing recipe runs in its recorded theme. Other tour steps run in each requested theme. |
| `--level LEVEL` | Default is Coagulation. Steps that need a specific tag or BSP use the level in the manifest. |
| `--out DIR` | Put a fresh `tour-*` run directory here. Default is `studio-tour` under `RUSH_KEEP`, then under the [host cache](../../../runtime/vfs/storage.md#host-directories). Git checkouts and symlinks into them are refused. |
| `--drawings DIR` | Look for a PNG or JPEG named by the step's drawing stem, ID or page key. Search the area's subdirectory and DIR, trying a `-dark` or `-light` suffix first. Put the matched drawing to the right of the capture in the contact sheet and a separate comparison PNG. |

`crates/tools/xtask/src/studio-tour.json` holds the step IDs, their areas,
window sizes and the agent calls that open and clear each state. A
`$level` token in a call uses the step's fixed level or the command's
`--level`. Studio's coverage test checks registered pages and dialogs
against the manifest.

Lips opens with `tag.open {tab: "wave", view: "lips"}` before `lips.view`
sets its playhead and overlays. Effect recipes open tags from their
level's disc index. The empty recipe applies the Blank template to a
draft and undoes it after capture. The Lockout recipe shows the local
preview because In the game requires a paired game. The `effect-parts`
tour step opens the Battle Rifle's muzzle flash as a standalone particle.

The report's `settle_ms` is the capture's wait for the UI. The step's
`took_ms` includes opening and capturing the state. The command exits 1 if it records
a failed step, a layout finding or a contact-sheet error. The run directory
also contains each worker's Studio log.

## Studio match

`studio-match` reads the drawing recipes in the photo tour manifest.
Four workers replay independently by default. The run builds Canyon
night once with `tour.example` and gives each fresh isolated Studio a
private copy of the saved workspace. The run warms World and palettes
when the selected recipes use World. First-run recipes use empty data
so they can show the source picker. Chrome or Chromium draws the matching HTML at 2× scale. The
bundled browser helper uses Node.js on PATH and loads the drawings with
their local CSS, fonts and images.

```sh
cargo xtask studio-match --studio target/debug/h2studio --disc disc/halo2.iso --drawings /path/to/drawings
```

`--jobs N` controls concurrent Studios. The progress line gives each
recipe's elapsed time, startup, actions, capture and any pending work.
`--only PATTERN` selects drawing stems, `--theme dark|light|both` filters
their recorded appearances and defaults to both, and `--out DIR` sets the parent for a
fresh `match-*` directory. The default parent is `studio-match` under
`RUSH_KEEP`, then under the host cache. Outputs stay outside Git.
Use the Studio containing the paint capture API and its matching
`level-view` beside it for the World steps.

A page recipe's ID is its file stem in the drawings directory. Pages
use a 1440 × 900 point viewport. A contact sheet supplies individual
recipes with a `drawing` stem and `reference.crop`. Write a rectangle
as `[x,y,width,height]` in drawing points, or name a CSS `selector`,
zero-based `index`, and optional browser `viewport`. Set
`reference.studio_window` to crop the native frame to an exact window name
or a unique substring. Selector crops also accept `studio_window` inside
the crop object. The cropped pictures keep their point scale on a common canvas. `reference` also gives the theme,
known structural gaps, `no_disc` for an empty first-run state, and
`skip_example` to open the local disc without making the Canyon night project.

A recipe can declare `reference.omissions` for a held drag or a second
popup. Each omission names the transient state and the reason it is
omitted. A selector can hide the overlay in the drawing without
moving other elements. With `outline_only: true`, the target stays
visible and only its drag outline is suppressed. All other state
checks still apply, and the omission appears in the page report.

The ordered calls open the pictured tools and documents and select
real objects on the local disc. `$disc_dir` names the supplied disc's
parent folder. `$empty_disc_dir` names an empty folder in the isolated
worker so Home can finish its first scan with no games. `$tour_drive_frame` names a private PNG for the Warthog
model render that feeds the Drive grid. `$example_picture` names the painted source saved by
the example. The tour's `tour.select_placement` action
uses the scenario API to resolve a name or the nearest named example of
the same object kind. Capture poses locate named panes, rows and bands.
The [isolated stand-ins](../agent-api/agent-api-workspace.md#isolated-tour-stand-ins)
supply the fixture data that normally comes from another process. They feed
Studio’s device board, game readings, job list, recordings, catalogue and
conversation. Capture uses the page’s ordinary drawers and controls.
The game, device, generator and account can all be absent.

`tour.hud_compare` uses the real Halo 2 HUD and two local variants
as stand-ins for the other columns. The native Compare editor draws
the piece lists, controls and differences from those sessions.
Fixed progress is a settled state for its own fixture. A missing input,
such as a game picture or a page’s selected subtab, stays in
`reference.gaps` until the recipe can reproduce it.
Photo-only registry cases remain available through `studio-tour`.

A layout measurement requires comparable structure. The check uses the
tab count and positions of front and unsaved markers, panes and their
focus, bands and row kinds, selection kind, menus and popups, and
observed tools and modes. Levels, names, values, wording and pictures
can differ. The report lists
**NOT COMPARABLE** and the reasons for missing recipes, known recipe
gaps, failed replay calls and observed state mismatches. These pages
show available images side by side under the reasons. Geometry overlays
and scores require comparable state. System icon sheets are excluded.

| Measurement | Source and match |
| --- | --- |
| Captions | Chrome supplies computed font family, size, weight, ink and background plus text bounds. Studio supplies the kit's painted text runs. Captions pair by text when available, then by position and role. Different wording can still be measured for typography and ink. |
| Lists and forms | Comparable rows pair by label first and then by layout role and proximity. Measurements include row pitch, arrow, icon and name insets, the reserved gap at the right edge, label column width, field height and gaps around groups. Variable text pairs by role for typography and ink. |
| Boxes | Bands, fields and other named boxes pair by role and position. Unlabelled paint needs a close geometric match. The comparison measures position, width, height, fill, gradient ends where available, and line colour. |

Open `index.html` for repeated differences grouped by theme, role,
metric and measured delta. On comparable pages the drawing is above
the build at equal size. The third picture overlays the drawing's text
and box outlines on the build. Selecting a measurement highlights the
corresponding bounds. `results.json` has the state verdict, measurements
and acceptance status. The `drawings` and `measurements` folders hold the
raw records for comparable pages.

Each CSS pixel counts as one Studio point. Geometry and font sizes fail
above 1 point, and a colour fails when any RGBA channel differs by more
than 4 on the 0 to 255 scale. Font family and weight changes also fail
when both are known. The contrast ratio is a diagnostic where text and
background are available. Text runs and rectangles reflect each
renderer's measuring conventions. Unpaired items and unavailable
measurements appear in the report. An unavailable capture, a missing
reference or an unmatched required structure exits 1 along
with out-of-tolerance measurements. The paint probe sees kit controls
and common drawing primitives. Image content, arbitrary vector paths,
stock ImGui drawing outside those hooks and a separate window covering
a region have limited coverage.

Accepted differences live in
`crates/tools/xtask/src/studio_tour/matching/accepted.json`. An entry
names the exact `step`, `theme`, `role`, `metric` (the `key` in
`results.json`), `what`, `drawn` and `built` values and a non-empty
`reason`. The table keeps the measurement and shows the reason.
