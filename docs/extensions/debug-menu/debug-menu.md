# The debug menu

Status: Built. Unit tested: the model, navigation, gestures, input
swallowing, layout, drawing on a headless GPU, the cheats over a fake game.
Not seen in a running game; "Not verified" lists what only a run can show.
Code: `crates/apps/cli/src/play_cmd.rs` (the overlay is created in `h2 play` and
`h2 run`), `crates/extensions/agent/src/hostpads.rs`.
Switch: `H2_DEBUG_MENU` (on), listed in [switches.md](../../runtime/switches.md).

The retail game has no debug menu. This one is ours, drawn in the look of
the debug menu in Halo 2's internal debug build: numbered bars on a blue
panel ([Layout](#layout)). It is an overlay the host draws over the game
image, like the perf watermark, in the same 8x8 font.
It reads and changes the same registries `h2 agent` does.

Every row is an
agent answer, and every change is an agent call. A change made in the menu
shows in `h2 agent`, and a change made by `h2 agent` shows in the menu.

It is on in `h2 play` and `h2 run` windows unless `H2_DEBUG_MENU=0`.

## Controls

| | DualSense / DualShock 4 | Any pad | Keyboard |
|---|---|---|---|
| Open | touchpad click (or touchpad click + Options) | hold Back (View) + D-pad down for 0.5 s | `` ` `` (backquote) |
| Close | two-finger tap at the top, or touchpad click + Options | B or Back at the top, or Start (Menu) | `` ` ``, Escape at the top |
| Move the selection | swipe up / down on the touchpad | D-pad or left stick up / down (hold repeats), wraps at the ends | arrows up / down, wraps |
| Change a value | swipe left / right | D-pad or left stick left / right (hold repeats) | arrows left / right |
| Page up / down | | LB / RB | PageUp / PageDown |
| First / last row | | | Home / End |
| Select or enter | touchpad click | Cross / A | Enter, Space |
| Back | two-finger tap | Circle / B, or Back (View) | Escape, Backspace |
| Star or unstar the row | | Triangle / Y | F |
| Search every section | | | type, or `/` first |

Any pad can open and use the menu. The open chord is Back and D-pad down:
none of the layouts in [controller-layouts.md](../../platform/input/controller-layouts.md)
gives either an action in the table there, and nobody holds both for half
a second by accident. The game keeps the pair until the menu opens. After
that it is hidden from the game until both are let go, and the D-pad down
that was part of the chord does not move the cursor.

- **The click alone.** The game has no use for the touchpad click, so a
  click on a closed menu opens it. That press neither selects a row nor,
  with Options added, closes the menu again; the next click selects.
- **The chord.** A pad with a touchpad holds Options back for 80 ms
  (`debug_menu::gate::CHORD`) in case the click follows. If the click doesn't
  come, the game gets Options then. A press shorter than that still reaches
  the game, one sync late. Pads without a touchpad pass Options straight
  through. The Back + D-pad down hold (`debug_menu::gate::HOLD`, 0.5 s)
  works on every pad.
- **Hold-repeat.** A held D-pad direction moves once at the press, then
  repeats every 80 ms after 350 ms (`REPEAT_DELAY`, `REPEAT_EVERY` in
  `gate.rs`). The left stick pushed past half way (`STICK_PUSH`) along its
  longer axis is the same direction and repeats the same way. The
  keyboard repeats at the OS's key-repeat rate.
- **Back and Start.** Back (View; the Xbox 360's back arrow) goes back a
  level as B does, and closes the menu at the top. Start closes it on a
  pad without a touchpad; on a DualSense or DualShock 4 Options is half of
  the closing chord, so alone it does nothing while the menu is open.
  Either stays hidden from the game until let go: no pause, no
  scoreboard.
- **Player one's pad.** With the keyboard on, player one is the first pad
  merged with the keyboard through the guest's pad, whose face buttons
  and bumpers are pressures. `HostPadState::from_gamepad` carries them as
  bits too (from a pressure of 30/255, `input::host::ANALOG_PRESSED`), so
  A, B, Y and the bumpers reach the gate from an Xbox or generic pad as
  they do from a DualSense (test
  `a_and_b_on_player_ones_xbox_pad_drive_it_through_the_input_manager`).
- **Wrap and paging.** Up from the top goes to the last row, down from the
  bottom to the first. A page is 14 rows (`debug_menu::model::PAGE`) and
  stops at the ends.
- **Swipes.** A swipe is 0.4 of the touchpad's half-width (`SWIPE` in
  `input::touchpad`). Each 0.4 travelled is one step, so a long swipe moves
  several rows. A second finger is one back, and the rest of that touch does
  nothing.
- **Swallowing.** While the menu is open, the game sees every pad as neutral:
  no buttons, sticks centred, triggers released. Opening the menu releases
  whatever was held, so a player doesn't keep running or firing. After it
  closes, anything still held stays hidden until it is let go. The Circle
  that closed the menu never melees, and the Options from the chord never
  pauses the game.
- **Values.** A toggle flips with left, right or select. A number steps by
  a step scaled to its range (the range over 64, rounded to 1, 2, 5 or 10
  times a power of ten, and never finer than the row's own step) unless the
  row sets one, clamped to its range. Select on a number with a default puts
  it back. A choice cycles through its options. An action (reload, revert)
  runs on select. Greyed rows say why in the footer, and refuse to change.
- **Confirm.** A destructive row asks first: the first select shows
  "press again to <label>", and a second within 2 s makes the call.
- **Results.** A change's result shows in the menu for 3 s, above the
  controls: the row's own text for its result (`Row::on_ok`), else
  "<label>: done" for an action and "<label>: <value>" for an edit. Errors
  show the same way, in orange. The overlay also draws the result for those
  3 s after the menu closes, on a small plate of its own (see
  [Layout](#layout)).
- **Footer.** The last line teaches the controls of the device last used
  (keyboard, a touchpad pad's touchpad, or a pad's buttons), split by
  dots. Above it are the selected row's description and the call it
  makes, as the agent API would send it, so the menu shows the matching
  `h2 agent` call.
- **Header.** `Menu::set_header` pins a section above every page, right
  under the title bar. Its rows are drawn as `label value` pairs split by
  dots on up to two lines, listed every second while the menu is open.
- **Favourites and Recent.** Star the selected row with Triangle / Y or F.
  The first page lists starred rows under Favourites and the last five
  actions or edits under Recent, above the sections. A row is keyed by its
  section's id and its label. They live in memory, for the run.
- **Search.** With the menu open, a letter, digit or `/ - .` starts a
  search over every section's rows; the list becomes the matching rows,
  labelled "Section > row". `f` stars a row and Space selects until the
  search has started; `/` starts it without a letter, so `f` can be the
  first one. Escape clears the search, and only then goes back. Backspace
  erases a letter, and goes back with none. Modifier and function keys are
  not the menu's.

## Keyboard

The keys are the Keyboard column of the table above, mapped by
`debug_menu::Key` (`crates/extensions/debug-menu/src/lib.rs`, from
`keymap::menu_key` in `crates/apps/app/src/keymap.rs`). While the menu is
open the arrows, PageUp/PageDown, Home/End, Enter, Space, Escape and
Backspace act on it, and letters, digits and `/ - .` go to its search. Modifier
keys and F1 to F12 are not the menu's and pass as before; every other key is
swallowed.

## Layout

`debug_menu::layout` turns the menu into lines. Each line has its text, a
tone and, for a row, the row itself (`Line::row`, a `RowInfo`); the title
line also carries the page's look (`Line::look`, a `Look`).
`crates/apps/app/src/menu_overlay.rs` draws them in the look of the
original debug menu in Halo 2's internal debug build: a blue panel of
numbered bars, in the watermark's 8x8 font.

There are two looks, chosen from the page's section id
(`layout::Look::of`), never from its title:

| | `Look::Classic` | `Look::Standard` |
|---|---|---|
| Pages | the Cheats page (`cheats`, `layout::CLASSIC_PAGE`) and every page under it (`cheats/...`) | every other page, the first page, and a search's results |
| Line | 40 characters (`CLASSIC_COLS`), bars 320 font px: the original's 400 | 64 characters (`COLS`), bars 532 font px |
| Value | 16 characters at most (`CLASSIC_VALUE_COLS`) | 40 (`VALUE_COLS`) |
| Title | `DEBUG MENU > Cheats > ...`; when that is too long, the last two pages (`Drop Objects > Human Weapons`), else the last, cut | the breadcrumb, cut at its end |
| Help, or why a row is greyed | wrapped on phrases, up to three lines | up to two lines |
| The selected row's agent call | not shown | `agent: cheat.set {...}` under the help |
| Controls | `layout::short_controls`, 40 characters at most | `layout::controls` |

```text
 the Cheats page (Look::Classic), rows 4 to 7 left out
 panel tv_blue: 56 + 320 + 8 font px wide, 16 a line, 8 a rule
 +---------------------------------------------------+
 |        [DEBUG MENU > Cheats                     ] |  title: grey bar, magenta
 |        [campaign · tick 5412 · 60 fps           ] |  status: grey bar, tv_white
 |                                                   |  rule: a half-row gap
 |        [ 1   teleport to camera                 ] |  command: orange
 | [ on ] [ 2   deathless player              < >  ] |  selected: pulsing dark bar
 | [ off] [ 3   infinite ammo                      ] |  global: grey, value in the box
 |          8   active camouflage                    |  greyed: no bar, dimmed
 |        [ 9   Drop Objects                       ] |  page: green
 |        [  Other cheats                          ] |  heading: grey bar, magenta, no number
 |        [ 10  active camouflage off              ] |  the next row reads 10
 |                                                   |
 |        [the local players take no damage        ] |  help, wrapped to 40
 |                                                   |
 |        [arrows · Enter · Esc · F star · / search] |  short controls
 +---------------------------------------------------+
  |<-56->||<------------- bars, 320 -------------->|
   value    number at 6, name at 32
```

| Part | The original (640x480, from its point (120, 120)) | Here (font px: the original's units x 0.8) |
|---|---|---|
| Panel | `tv_blue`, 70 left of the point to 410 right, a 20-high row a line | `TV_BLUE`, 56 + the bars + 8 wide, a 16-high row a line |
| Title | `grey` bar 400 wide, 2 to 16 down its row; `tv_magenta` text, black shadow | the same bar the bars' width; the title by the look |
| Item bar | `tv_white`; the selected one pulsing from black towards `tv_white`; none on a disabled item | the same, but a selected greyed row keeps its bar |
| Number | `index + 1`, 7 right of the point | `RowInfo::number`, 6 right of the bars' left; headings take none; a third digit moves left, a cell clear of the name |
| Name | 25 right of the point; `tv_green` a page, `tv_orange` a command, `grey` a global, black a disabled item | 32 right (two digits and a cell's gap); the same colours by `RowKind`; a selected global `tv_white`, a greyed row `DISABLED` |
| Value | a 60-wide box left of the point, with the item's bar | a value of 5 characters or fewer in that box; a longer one right-aligned at the bar's end; `< >` there on a row that steps |
| Caption | a row like the title, under the items | every other line: status, search, help, call, results, notices, controls |

- **Colours.** The original's, opaque (its rectangle call takes an alpha
  and never uses it): `tv_blue` (0.2, 0.2, 0.45), `grey` (0.3, 0.42,
  0.33), `tv_white` (0.8, 0.8, 0.75), `tv_magenta` (0.7, 0.05, 0.7),
  `tv_orange` (1, 0.5, 0), `tv_green` (0.05, 0.65, 0.05), `white` (0.9, 0.9,
  0.8), and a black shadow one font pixel down and right.
- **The pulse.** The selected bar is `tv_white` x f, f going 0.05 to 0.45
  and back over 80 steps of the menu's clock (milliseconds x 0.03), about
  2.7 s a cycle (`menu_overlay::glow`). The panel is rasterised again at
  each step while a row is selected.
- **Rows are typed.** `RowInfo` carries the row's place in the list shown
  (`index`: a heading takes a place), its number as drawn (`number`:
  headings take none, so on the Cheats page the row after Other cheats
  reads 10), its whole label, its kind (`Page`, `Command`, `Value`), its
  value uncut and without `< >`, and whether it steps, is selected, greyed
  or starred. The overlay draws from it and never reads the text back.
  The text keeps the plain layout (`> label ..... < on >`, the chevron,
  `... 16 more`) at the look's width, for search, tests and agents. A star
  is drawn after the name.
- **Everything fits.** A name is cut (`..`) to the room its value, its
  `< >` and its star leave; a long value keeps the look's value width, a
  path its ends (`layout::fit_value`); a caption is cut to its bar. A
  look's panel is the same width page to page.
- **Rules.** The parts (status, rows, help, controls) are split by
  `Tone::Rule` lines, drawn as half a row of panel.
- **Help.** The selected row's description, or why it is greyed, broken
  after a phrase (`,` `;` `:` `.`) when one ends at least half a line in,
  else at a space (`layout::wrap_phrases`), on up to the look's lines.
  Section descriptions fit one line (a test checks every section).
- **Place and scale.** The panel sits where the original's did on the
  4:3 frame centred in the game image (the whole height of a widescreen
  image): the bars' left at 120/640 of the frame's width, the title at
  120/480 of its height. A font pixel is `frame height x 5 / 1920` image
  pixels, whole (2 at 1080p, 3 at 1440p, 5 at 2160p), smaller until the
  panel fits with a 6 font pixel margin, and the panel is then kept inside
  the image (`menu_overlay::place`, `scale_in`).
- **The window's notices.** While the menu is open, the window's banner
  (the full-speed build, an update) and the paired editor's status
  ("Editor · edits blocked") are captions inside the panel above the
  controls, wrapped to the look's width, in the menu's tones
  (`layout::lines_with`, `menu_overlay::notice_tone`), up to three lines
  each. Nothing is drawn over the open menu. While it is closed they are
  their own plates (the banner top left, the editor's top right), in the
  panel's dark colour with a strip in their tone down the left edge
  (`app::overlay`). The menu's lone result is then a plate of captions
  fitted to its text, in the top left, below any plate it would cover.

Where it differs from the original, and why:

| Here | The original | Why |
|---|---|---|
| A selected greyed row keeps its pulsing bar | no bar on a disabled item | the cursor is always seen |
| Greyed text `DISABLED` (`tv_white` x 0.75) | black | black is lost on `tv_blue` |
| A selected global's text `tv_white` | `grey` | `grey` is lost on the dark bar |
| Help, status, call and controls `tv_white`; results `white`, failures `tv_orange` | captions `tv_magenta` | magenta on `grey` is hard to read at length; the title and headings keep it |
| Long values at the bar's end | the value box only | paths and names don't fit 5 characters |
| `< >`, stars, status, search, help, controls; the call on ours | none | our controls, kept from the text layout; a classic page keeps its 40 columns for the rows |
| Ours 532 wide | 400 | 64 columns for long labels, values and the call; classic pages keep 400 |
| The name 32 right | 25 right of the point (20 here) | two digits of this font and a cell between them and the name |
| A heading takes no number | the original has no headings | the rows below it number on from the rows above |

## Sections

The first page is organised by what you are doing, not by agent namespace:
Player, World, Game, Time, View, Perf, Settings, Dev. Each is a
`debug_menu::Section`: the agent calls it makes, and a function from their
answers to rows (`crates/extensions/debug-menu/src/sources/`, one file a
section). A page reached from another (a weapon picker, the Video settings)
is a sub-page: its id has a `/` (`player/give`), a row of its parent opens
it, and `sources::is_page` tells the two apart. The menu re-asks every
second while a page is open, and right after any change.

Rows read as a person would say them: a human label with its unit
(`Range (world units)`, `Frame time p99 (ms)`), never a JSON key or a hex
id. A tag is named by the last part of its path (`Battle Rifle`). A row
that can't act is greyed with the reason, and a row that changes the game
for good (load, restart, quit, revert all) asks twice. What a change did
shows as a one-line result.

A pinned line over every page (`sources::header`, from `session.status`,
`sim.view` and `sim.session`) says where you are:
`coagulation · tick 5412 · 30 fps · pos 36.7 -80.8 1.7 · offline`.

Writes to the simulation (give, spawn, teleport, load, restart) are host
writes: `sim.session` refuses them in a co-op session and on a multiplayer
client. Those rows are greyed with its reason, which the session gives in
its own words.

| Section | Calls | Rows |
|---|---|---|
| Cheats | `cheat.list`, `cheat.set`, `sim.session`, `session.status`, `sim.spawn` | The debug build's Cheats menu in its order: teleport to camera, deathless player, infinite ammo, bottomless clip, bump possession, jetpack, medusa, active camouflage, then Drop Objects >. Under an Other cheats divider: active camouflage off, reflexive damage, `cheat_all_weapons`, `cheat_all_vehicles`, `cheat_all_powerups`, then `cheat_valhalla`, `cheat_chevy`, `cheat_omnipotent` and `cheat_super_jump`, each shown only when the game lists the cheat. A one-shot is an action row; a switch a toggle. A cheat the game does not list keeps its row greyed ("this game does not offer this cheat"), except the last four. |
| Cheats > Drop Objects | `sim.session`, `cheat.list`, `session.status`, `edit.tags`, `sim.view`, `sim.spawn` | its seven submenus; each item drops the tag the debug build dropped in front of the local player only (never another player's), when the loaded map has it; a networked host follows the simulation policy ([Cheats](cheats.md#differences-from-the-debug-builds-cheats-menu) has the rule that greys them) |
| Player | `cheat.list`, `cheat.set`, `sim.session`, `session.status`, `player.mark`, `player.recall` | God mode, Infinite ammo, Bottomless clip, Fly, Noclip, Give weapon >, Teleport >, Mark position, Recall position, Appearance >, Hide HUD, then any cheat no page lists. At the main menu every cheat says no game is running instead of looking accepted, and there is no player to mark or put back; Appearance stays open there. |
| Player > Give weapon | `edit.tags {group: "weap"}`, `sim.view`, `sim.give` | the map's weapons by name; select one to put it in the local player's hands (it replaces what they hold). The result reads `gave <name>`. |
| Player > Teleport | `sim.view`, `sim.state.set` | each other player by name; select one to move beside them, facing the way they do. Mark position and Recall position sit beside it on the Player page: Mark keeps the local player's position and facing in the default slot (`quick`), Recall teleports back to it: a host write, greyed with the session's reason in co-op; an empty slot is the call's error. |
| Player > Appearance | `settings.list {prefix: "appearance."}`, `settings.set`, `player.appearance`, `sim.session` | the seven `appearance.*` settings with retail's labels, in its Appearance screen's order (Player Model, the two player colours, the two emblem colours, Emblem Foreground, Emblem Background) as choices with retail's names, saved in `settings.toml`; each row's text says whether the player changes at once or (the model) at the next spawn. Profile: whose slot holds the look and whether the game has the settings yet. A co-op session greys the settings with its reason ([player-appearance.md](../game/player-appearance.md)). |
| World | `sim.session`, `cheat.list`, `session.status`, `render.sun` | Spawn vehicle >, Spawn object >, Switch BSP >, Time of day, Day cycle, AI off, Hidden from AI. Time of day steps through the map's own, Midnight, Dawn, Sunrise, Morning, Noon, Afternoon, Golden hour, Sunset, Dusk and Night (`render.sun {time}` in clock hours, `null` for the map's own; `world::TIMES`); Day cycle runs the clock on from it: stopped, or a day in 10 minutes, 2 minutes, 30 seconds or 10 seconds (`render.sun {speed}`, `world::CYCLES`), greyed until a time is picked. A running clock shows as `HH:MM`. Both move the sun of Dynamic lighting and the 3D sky, are a private render override (a co-op session keeps them) and are greyed at the main menu. |
| World > Switch BSP | `sim.bsps`, `sim.bsp.switch`, `sim.session` | each structure BSP of the scenario, the loaded one marked `(loaded)`; select one to switch to it as HaloScript's `switch_bsp` does (a host write) |
| World > Spawn vehicle, Spawn object > (Weapons, Equipment, Scenery, Crates, Machines, Creatures) | `edit.tags {group}`, `sim.view`, `sim.spawn` | the map's tags of that kind by name; select one to make it 5 world units (vehicles) or 3 (objects) in front of the local player, half a unit up, facing the way the player does. |
| Game | `state.list`, `sim.session`, `session.status`, `state.save`, `state.load`, `map.reload`, `cinematic.skip`, `game.menu` | Quick save, the checkpoint (`state.save {name: "quick", replace: true}`), Quick load, the revert (confirm; greyed until a `quick` snapshot exists), Snapshots >, Restart map (confirm), Skip cutscene (`cinematic.skip`, as A skips it), Load level >, Test maps >, Lightmaps >, Quit to main menu (confirm), Game code >. A save or load that finds the machine busy fails with the agent's BUSY message, which names what is live. |
| Game > Snapshots | `state.list`, `state.load` | each snapshot of this build, with its map, tick and size; select one twice to load it |
| Game > Load level | `game.levels`, `game.load`, `sim.session` | the disc's campaign missions and multiplayer maps by name, under Campaign and Multiplayer headings; select one twice to load it (a mission on Normal, a map as a local Slayer game (`game.load {scenario}`)). Campaign on Easy >, on Heroic > and on Legendary > list the missions again on that difficulty (`game.load {scenario, difficulty}`). A co-op or networked session greys every row with its reason, as `game.load` refuses it. Works from the main menu too. |
| Game > Lightmaps | `lighting.state` | the loaded map, then each loaded BSP: where its lightmaps come from (retail, or for a custom map `current` or `stale`), with why |
| Game > Test maps | `maps.test.list`, `maps.test.load` | each test map; a ready one loads (confirm), one being built or that failed is greyed with why |
| Game > Game code | `game.code`, `game.code.restart` | Running (full speed, or the slower start on the fast tier), Full-speed build (building with minutes in and about how many left, ready, failed or not needed), the build log's last step and path, the module and its stamp, and Restart at full speed (confirm), greyed with why until the full-speed build is ready |
| Time | `cheat.list`, `cheat.set`, `host.pause`, `host.step` | Game speed, over the speeds the cheat lists; Pause, the window's own pause (Cmd+P's): `host.pause {}` reads it, `{"on"}` sets it; Step one tick (`host.step {ticks: 1}`), greyed until paused. A headless game has no window, so both carry the method's refusal. |
| View | `debug.views`, `debug.view`, `render.flycam`, `render.toggle`, `render.mode`, `sim.view`, `sim.session`, `sim.state.set`, `host.screenshot` | Free camera (`render.flycam {on}`, read with `{}`: your own pad or keys fly the view and the unit stands still, see [Free camera](#free-camera); greyed with the method's refusal, such as no loaded scenario); Camera speed (0.25x to 16x, `render.flycam {speed}`); Teleport to camera (`sim.state.set` to the camera's eye, yaw and pitch: a host write, greyed until the camera is on); First-person weapon, Sky, Fog (the renderer's `pass.first_person`, `pass.sky`, `pass.fog` switches); Draw mode (`render.mode`: lit, flat, wireframe, normals, depth, overdraw, the lightmap views; a mode the renderer refuses is left out); then under Debug views the world debug views below, each with its own switch, Range (world units, steps of 8, default 48) and Trace lifetime (ticks); Take screenshot (`host.screenshot {}`: the window's newest frame as a PNG in the game's screenshots directory, the result names the file); Render passes >; Graphics settings > (the Video page of Settings) |
| View > Render passes | `render.toggle`, `render.param` | the renderer's switches and parameters (a parameter steps by a tenth of its default; the all-overrides switch is under Dev) |
| Perf | `perf.overlay`, `profile.counters`, `profile.capture` | Overlay (F3), FPS, frame time p50 and p99 (ms), slowest frame, the five biggest phases by name (frame pacing left out), and Capture 10 s (`profile.capture {ms: 10000}`, which says how many frames it saw and the p99) |
| Settings | `settings.list {}` | every setting, grouped by prefix into Video, Controls, Co-op, Skulls, Theater, Superbounce, Sandbox, Game modes, Appearance and Other (a key no group owns), each a sub-page `settings/<group>` that keeps its own keys. A setting that applies after a restart is greyed with "takes effect on restart"; one locked for this run by a flag or env var says what locked it. |
| Settings > Sandbox | `settings.list {}`, `sim.session`, `session.status`, `session.methods`, `sandbox.apply` | Apply to this game (reloads the level) (confirm), then the sandbox settings (`game.sandbox`, its axes, `halo1.*`). See [Sandbox](#sandbox). |
| Dev | `edit.changes` | Shader overrides >, Tag edits >, Features >, Render stats > |
| Dev > Shader overrides | `render.overrides`, `render.reload`, `render.toggle {name: "overrides"}` | the all-overrides switch, Reload, the directory, each override by file name and its state; a rejected one is greyed with its error |
| Dev > Tag edits | `edit.changes`, `edit.revert` | each live tag edit (tag, field, old -> new); select one to revert it, or Revert all (confirm) |
| Dev > Features | `features.list` | each feature, on or off with the reason it is off (read-only). The rows come from the answer's structured `features` array when it has one, else from the `feature <id>: on` and `feature <id>: off (<reason>)` lines of the plan text (`Plan::text`, `crates/hooking/hooks/src/plan.rs`); the plan's `warning:` lines show as greyed rows. |
| Dev > Render stats | `render.stats` | every counter as a read-only row named by its path |

The Player and Time pages are the cheats below; the same `cheat.list`
answer also gives the cheat line in the watermark.

### Free camera

View > Free camera is `render.flycam`
([agent-api-render-checks.md](../agent/agent-api-render-checks.md)). Close the
menu and fly:

| | Pad | Keyboard and mouse |
|---|---|---|
| Move | left stick | W A S D |
| Look | right stick | mouse |
| Up, down | right and left trigger, A and the left stick's click | Space, Ctrl |
| Boost (4x) | either bumper | F or R |
| Speed x2, x0.5 | D-pad up, down | arrow up, down |
| Leave it | B | the key bound to B |

The game sees neutral pads while it flies. Teleport to camera, from the
menu, puts the player where the camera is; switch the camera off to play
from there. The menu's open chord and backquote still work while flying:
the menu's gate sees the pads first.

### Classic Halo debug options

Where each lives, and what it calls:

| Option | Where | Call |
|---|---|---|
| God mode, infinite ammo, bottomless clip, fly, noclip | Player | `cheat.set` |
| Toggle HUD | Player > Hide HUD | `cheat.set {name: "hide_hud"}` |
| AI off, hidden from AI | World | `cheat.set {name: "ai_off" \| "hidden"}` |
| Game speed, pause, one tick | Time | `cheat.set {name: "game_speed"}`, `host.pause`, `host.step` |
| Checkpoint save and revert | Game > Quick save, Quick load | `state.save`, `state.load` |
| Skip cutscene | Game | `cinematic.skip` |
| Difficulty | Game > Load level > Campaign on ... | `game.load {difficulty}` |
| BSP switch | World > Switch BSP | `sim.bsp.switch` |
| Spawn weapon or vehicle | Player > Give weapon, World > Spawn | `sim.give`, `sim.spawn` |
| Teleport to camera | View (menu), cheat `teleport_to_camera` | `sim.state.set`, `cheat.set` |
| Bump possession, jetpack, medusa, reflexive damage, super jump, valhalla, chevy, omnipotent | Player (the classic cheats) | `cheat.set {name: "bump_possession" \| "jetpack" \| "medusa" \| "reflexive_damage_effects" \| "super_jump" \| "valhalla" \| "chevy" \| "omnipotent"}` |
| Active camouflage, all weapons, all vehicles, all powerups | Player (the classic cheats) | `cheat.set {name: "active_camouflage" \| "all_weapons" \| "all_vehicles" \| "all_powerups", value: true}` |
| First-person weapon, sky, fog | View | `render.toggle` |
| Wireframe and other draw modes | View > Draw mode | `render.mode` |
| Every render pass | View > Render passes | `render.toggle`, `render.param` |
| Frame rate and stats | Perf | `perf.overlay`, `profile.counters` |

Not offered: `ai_erase` and kill all enemies (the only delete,
`world.object.delete`, frees an object without telling the AI that owns
it).

### Cheat line

While the menu is closed, a small line at the bottom left of the game image
lists the cheats that are on and a game speed other than 1x
(`cheats: God mode, Fly, 0.5x`). It shows with the perf overlay off, so a
forgotten god mode is never invisible. `app::Watermark::set_cheats` takes
the list; `debug_menu::sources::active_cheats` makes it from a `cheat.list`
answer (`crates/apps/app/src/watermark.rs`, `shell.rs`).

### Sandbox

The Sandbox page (`settings/sandbox`, `sources/settings.rs`) changes the
sandbox of the game in play:

```
Settings > Sandbox
  Apply to this game (reloads the level)   <- sandbox.apply {} (confirm)
  All         Native | Halo 1 | Halo 2 | Halo 3 | Custom
  HUD, Weapons, Vehicles, Player, AI Characters, Gameplay, campaign settings, halo1.*
```

| Step | What happens |
|---|---|
| change a row | `settings.set` saves it and puts the sandbox in force for the level's next load; the running level is untouched |
| Apply, Apply | `sandbox.apply {}`: the game builds the level for the sandbox in force, then reloads it through retail's options queue (the same map, mode, game variant, difficulty and players) |
| the store can't build it | the call fails with the store's reason, shown as the toast; nothing is queued and the game goes on as it was |

A row change does not reload by itself. A multiplayer preset moves six axes at once
and stepping through a choice passes the values between, so a reload per
change would load the level several times; the one action reloads once,
after the choices are made. The action is greyed with the reason at the
main menu, in a session that takes no host writes (co-op), and when the
game does not list `sandbox.apply` in `session.methods` (no store levels,
or a film plays or records). The reload, its checks and refusals:
[Sandbox reload](../agent/agent-api-sandbox.md#sandbox-reload).

### Debug views

All switches start off. Each enabled view contributes up to 2,048 lines to a
genuine image, shared across its split-screen views. Range is 1–512 world
units (default 48).

Capture measures distance from local listeners, falling
back to player unit positions when available. Without either reference it
takes a bounded sample. The overlay projects those lines with each view's
camera. Hidden edges draw at full strength.

| View | Geometry and source |
|---|---|
| Geometry edges (blue) | Triangle edges from drawn sections of the active structure BSP, including placed geometry instances at their world transforms. |
| Trigger volumes (green) | Oriented boxes from scenario trigger origins, forward/up axes and full extents. |
| Kill / death volumes (red) | The subset of trigger boxes referenced by the scenario's kill-trigger list. |
| Invisible barriers (pink) | BSP collision edges bordering a surface with the invisible flag, including instance collision. |
| Collision geometry (orange) | Edges of the active BSP's collision surfaces and its placed instance collision surfaces. |
| Hitboxes (violet) | Selected object collision permutations transformed by their current node matrices, plus supported live rigid-body shapes. The physics outlines cover boxes, spheres, pills, convex hulls and the active biped capsule. |
| Traces (yellow) | The start and requested endpoint of each completed world collision query, with a three-axis cross at the engine's returned hit. Misses draw a dashed line. |
| Spawn points (cyan) | Each scenario starting location: a diamond on the ground, a post and an arrow along its facing (`map::scenario_layout`'s `starting_locations`). |
| Netgame flags (gold) | Each scenario netgame flag: a pole with a pennant towards its facing, whatever its type (`netgame_flags`). |
| Nav (mint) | One line per AI pathfinding link of the active BSP: its sectors' outlines (`tags::pathfinding`). A BSP with no pathfinding data, as on the multiplayer maps, says so in the row's reason. |

The host caches static geometry by map and BSP. Each static layer stores up
to 131,072 lines. Object-attached trigger volumes need the live marker's
world transform and are omitted. Hitboxes skip unrecognized physics shapes
and collision nodes without a matching pose.

The trace history holds the newest 512 queries from the owning simulation
executor. Trace colours fade over 1–300 guest ticks (default 30). The traces
row gives a reason if the query entry is unavailable or lockstep, film
recording or film playback is active.

Repeated images retain their sampled
lines. See [Drawing world-space lines over the frame](../agent/agent-api-edit.md#drawing-world-space-lines-over-the-frame).

## Cheats

| Page | Holds |
|---|---|
| [cheats.md](cheats.md) | every cheat and what it does, how a switch or action acts, fly and noclip, who may cheat, the differences from the debug build's Cheats menu |

The menu's Cheats, Player and Time pages are rows over `cheat.list` and
`cheat.set`; the cheats themselves are in `crates/extensions/game-core/src/cheats.rs`.

## Adding an item

Rows are not hand-coded. They come from a registry through an agent method,
so an item belongs to one of these:

1. **An entry in an existing registry.** A `hot_render::Hub` toggle or
   parameter (`hub.declare_toggle` / `declare_param`) shows up under View >
   Render passes, a `settings::Def` under Settings (a prefix no group owns
   lands in Other), a cheat under Player or Time, a feature under Dev >
   Features: all with no menu code.
2. **A new row kind in an existing section.** Change that section's rows
   function in `sources/<section>.rs`, using `Row::toggle`, `int`, `float`,
   `choice`, `action`, `open` or `info`, with a `Setter` naming the agent
   method and parameter that changes it. Mark it `.disabled(reason)` when it
   can't change, `.about(text)` for the footer, `.confirm()` when it can't be
   undone, and `.on_ok(fmt)` for the line that says what it did.
3. **A new section.** Add the host methods to the agent
   (`agent.add_method`, on the game's thread), then a `Section { id, title,
   about, calls, rows }` in a file of `sources/`, and list it in
   `sources::all()`. A page reached from another takes an id with a `/` and
   a `Row::open` on its parent. A section for one mode goes in with
   `Shared::add_section` at run time.

Test new rows in the file's own `tests` module over `sources/fake.rs`, a
fake game that answers each method in the format the host returns (read it
from the method's implementation, not its doc).

## How it is wired

- `crates/platform/input`: the DualSense and DualShock 4 touchpad
  (`HostPadState::touchpad`, read in `game_controller/apple.rs`, never mapped
  to the guest), gestures (`touchpad.rs`), and `InputManager::set_gate`. A
  `PadGate` sees each pad between polling and conversion.
- `crates/extensions/debug-menu`: the model (`model.rs`), sections (`sources/`), layout
  (`layout.rs`), the gate (`gate.rs`) and `Shared`, the handle the window,
  the input layer and the agent connection share.
- `crates/extensions/agent/src/menu.rs`: the menu's in-process agent connection, plus
  `settings.list`/`settings.set` and `perf.overlay`.
- `crates/extensions/game-core/src/debug_menu_glue.rs`: installs those methods. A game
  without `H2_AGENT` still gets a socketless agent for the menu. Its shader
  overrides are not loaded or watched until asked.
- `crates/apps/app/src/menu_overlay.rs`: the drawing ([Layout](#layout)).
  `keymap.rs` has the backquote key, and `shell.rs` routes keys, redraws,
  and hands the menu the window's notices while it is open.
- `crates/apps/cli/src/play_cmd.rs`: makes the menu, sets the gate, hands it to
  the window and the game.
- With the keyboard on (the default), player one is
  `input::backend::fallback::KeyboardFallback`: the first pad merged with the
  keyboard through the guest's pad. The merge carries the pad's touchpad
  across, so the gate sees its click and the menu opens from player one's
  DualShock 4 or DualSense (test
  `a_touchpad_click_on_player_ones_pad_opens_it_through_the_input_manager`).

## When a pad doesn't open it

Hold Back and D-pad down for half a second; that works on any pad. If it
doesn't, `h2 agent hostpads` (`input.host`,
[agent-api.md](../agent/agent-api-input.md#inputhost-the-host-controllers)) shows each
controller three ways. Run it while the buttons are held:

- `devices`: the controller as GameController reads it. Back must show as
  held. For the touchpad, `profile` must be `dualsense` or `dualshock4`;
  `extended` means the framework gave it a plain profile, so there is no
  touchpad to read, and `touchpad.click` should be `true` while the pad is
  held.
- `pads`: what the gate is handed. Player one's buttons and touchpad should
  match the one under `devices`.
- `gate`: `open`, and per pad `touchpad`, `click`, `chord`, and
  `chord_pending` (Start waiting for the click).

`notes` says in words where the touchpad goes missing.

## Not verified

- The chord opens and closes the menu on a DualSense and on a DualShock 4,
  and Options alone still pauses the game.
- The DualShock 4's Options is GameController's menu button. If it isn't,
  the chord won't fire.
- Swipe direction: GameController reports +y up. If up swipes move the
  selection down, flip the sign in `input::touchpad`.
- A lifted finger reads (0, 0) and makes no stray swipe.
- Opening the menu while running and firing stops both. Closing it with
  Circle doesn't melee.
- God mode, infinite ammo, bottomless clip and each game speed in a campaign
  level. Game speed during a cutscene, where scripts ramp it, and on the next
  map.
- Fly: a crouch press on the ground takes off (if it does nothing, the
  ground physics drops our velocity); the stick flies along the view, and
  stick left goes left (the throttle is read as forward, left); jump
  climbs, crouch sinks; sinking onto a floor with crouch held lands.
- Noclip: through a wall and out the other side; off in the open falls;
  off inside a wall puts you back on the last floor after half a second;
  no damage meanwhile.
- Hidden: actors stop shooting at the player and keep fighting each other.
- Hide HUD, and that a cutscene's own HUD switch is kept after it is off.
- The cheats are refused in a co-op session, and on Live for any gamertag
  but afr.
- The perf overlay switch matches F3.
- Shader overrides reload from the default directory.
- Give weapon, Teleport and Spawn in a campaign and a multiplayer level: that
  the weapon is held, the vehicle lands on the ground in front of the
  player, and the player stands clear of the one they teleported to.
- Quick save and Quick load in a level with something live that a snapshot
  can't carry: the failure names it.
- Pause and Step one tick: Pause stops the window as Cmd+P does and the row
  shows it; a step runs one tick and the game holds again.
- Load level, from a running game and from the main menu: the mission or
  map starts, and in a co-op session every row is greyed with the reason.
- Mark position and Recall position: a recall lands back on the marked
  spot facing the marked way, and a recall with no mark fails with the
  empty slot.
- Take screenshot: the PNG lands in the screenshots directory and is the
  frame on screen.
- On an Xbox pad: A selects, B and Back go back, Start closes, the left
  stick moves; nothing reaches the game while the menu is open.
- Free camera on a pad and on keys: D-pad speed steps, B leaves without a
  melee; Teleport to camera lands the player there.
- Rebake: the game keeps running at its frame rate, the baked BSP draws
  retail lightmaps with the page's percent moving, and the new bundle
  swaps in at the end; Cancel puts the old one back.
- Switch BSP, Skip cutscene, Draw mode and the pass switches in a
  campaign level.
- The cheat line at the bottom left, with the perf overlay off.
- The menu's look in a running game: the font against the original's
  (its metrics, shadow offset and blending were not read), the place and
  scale at 1080p, 1440p and in a narrow window, and that every row, value
  and caption reads on its bar while the selected bar pulses.
