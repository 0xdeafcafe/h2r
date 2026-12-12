# The frame: Content, Chain, Bench

Studio opens at Home on the first launch. Choose **Tags**, **Content Packages**, or **Maps**. Maps shows the disc folder's sources by game, installs them and opens their maps ([home.md](home.md)), or starts a new map from a starter. **Workspace → Home** brings the page forward while the map and its edits remain open.

An open workspace has a global bar, a viewport or tag browser, the **Chain**
of links, the **Bench** for the selected item, and the **Drawer** for
supporting tools. A hop adds a link without closing documents.

The words, one each across the window and the guide:

| Word | Means |
|---|---|
| Content | everything the Tags home holds: the tags of every map |
| Package | a set of edits or new content that goes in a map pack (the write target) |
| Tag | one file of the tree, by path and type |
| Scenario | a level's `scnr` tag, the root of the level |
| Resources | cache data that no tag owns |

| Part | Scope | State |
|---|---|---|
| Global bar | global | **Workspace**, **Content**, **Engine**, **Account**, **Package** (named for the write target), reload status, **Search** (⌘K), and at the right the active game and its session menu. `chain.get` reports the write target, the waiting count and the game under `global`. |
| Documents | the two homes, then open editors | one row: the **World** \| **Tags** switch between the two homes at its left ([studio-redesign.md](studio-redesign.md#two-homes)), a divider, then the tag and tool tabs. The home shown and the document in front are raised with an accent rule. The Scenarios picker is in the bar's Content menu |
| Chain | your path | breadcrumbs for followed links at the right end of the document row (`ui/chain_row.rs`, drawn by `ui/document_tabs.rs`). The level tab represents the root scenario |
| Here | the Scenario home, or the Tags home | the scenario viewport, or the tag tree of every map and package |
| Bench | one asset | the active editor. A tag of the open level stands beside the [Scenario tags column](#map-tags-column); tag forms include the edit line with its scope chip, a preview, Links and the fields |
| Drawer | work waiting or running | Jobs (the edits not yet in the game, and generation), Problems, Console, Imports (Halo 1 and 3 conversions, [imports.md](imports.md)) |

## The window

```text
 +-------------------------------------+-------------------------------------+
 | Workspace ▾ Content ▾ Engine ▾ Account ▾ Package ▾   Search ⌘K     • game ▾ |
 | World  Tags  Scripts  Cinematics   ascension  |  warthog   hud All scenarios |
 +-------------------------------------+-------------------------------------+
 | World      More ▾  Camera ▾  View ▾ | Outliner                      › | ▣ |
 |                                     +-------------------------------------+
 |          Scenario viewport          | Level size · BSPs · faces           |
 |                                     | Scripts · cinematics                |
 |                                     |   ▸ Weapons                      12 |
 |                                     | Properties                          |
 | [▶] |▒▒░░☀░░▒▒| 14:20  …  ☁ 40%     | ▸ Placement tool                    |
 | Pointer · Camera · Speed · Sel · px  |                                     |
 +-------------------------------------+-------------------------------------+
 | Jobs   Problems   Console                                                 |
 +---------------------------------------------------------------------------+
```

**Workspace** and **Window** control the layout ([Docking](#docking)): the
panels sit where the user puts them, a layout is kept per workspace, and the
lock keeps the arrangement as it is. While the layout is editable, drag a
divider to size the two places it parts; the Scenario tags column beside a tag
has a grip of its own.

### Where each kind of item goes

The header is the global bar and the document row; each kind of item has one
place, and none is listed in two (`document_tabs.rs`, a test in
`headless.rs`):

| Item | Place |
|---|---|
| Menus (Workspace, Content, Engine, Package, the game's session) | the global bar, and nothing else |
| The two homes, **World** and **Tags** | the switch at the left of the document row; the dock has no tab for either where both share a place |
| Open maps and documents (a tag, a script, a session, a package) | the document row, after the switch, in open order |
| Documents that do not fit | the **+n** menu at the end of the tabs; no tab is drawn past the window's edge |
| Chain links | the right end of the document row, when the row is 640 points or wider |
| A Map home tool | its icon on the place's rail, or a tab where the place has no rail ([Docking](#docking)) |
| Drawer panels, the Inspector | tabs of the dock's places |
| The viewport's own controls | the World toolbar, inside the World panel |


### Docking

A tag document with only Inspector above it and a tool rail uses the
whole panel. The rail menu keeps Float, Dock and Close available.

Every panel is a tab of a place in the window's dock (`app::dock`, drawn by
`ui/frame/docking.rs`): World, Tags (the tag tree), Inspector (the Bench),
the Map home's tools (Outliner, Scenario tags, Environment, Geometry,
Encounters, Firefight, Siege, Playtests and Simulations, Scripts, Cinematics) and the drawer's
Console, Problems, Jobs and Imports. A place is a strip of tabs over the front panel;
places are split side by side or one over the other.

| Do | Result |
|---|---|
| Drag a tab over the middle of a place, or its strip | The panel becomes a tab of that place |
| Drag a tab over a side of a place | The panel splits beside it, on that side |
| Drag a tab along the window's left, right or bottom edge | The panel takes a place along the whole edge |
| Drag a tab outside the dock (the bar, the drawer row) | The panel floats there |
| Right-click a tab | **Float**, **Close**, **Dock left**, **Dock right**, **Dock at the bottom** |
| Close a tab (the cross at the strip's right) | The panel hides and keeps its place |
| A floating panel's title | Drag to move, the corner to size, the layers button to dock it back, the cross to close it |

A place with two or more of the Map home's tools shows them as a **rail**
(`rail_tools`, `rail_rect` in `ui/frame/docking.rs`):

| Rail | Rule |
|---|---|
| Look | A strip of icon buttons, one a tool, along the place's outer edge; the front tool's icon is lit and a tooltip names the tool |
| Click | Brings the tool to the front of its place and picks it for the map (`choose_level_tab`, so the shortcuts and `chain.layout {level_tab}` agree) |
| Drag, right-click | Move the tool like a tab; the tab menu |
| Side | The edge of the place nearer the window's edge, so the rail follows the place to the left or the right |
| Strip | None where a rail is: the tool's name heads its body; another panel of the place (the Inspector) is a tab in a strip over it |
| Moving | A tool dragged to another place leaves this rail and joins that place's rail, or is a tab there while it is the only tool |

A drag shows where the panel would land: the place or the half of it is
filled, and let go at once. A place with more tabs than fit shows the
rest under `+n`. A divider drags the share of the two places it parts; a
double-click gives the share back to the window. A place with no panel that
can show now (no level open, the Inspector hidden by the tools) takes no room.

The layout starts as one of three presets (Workspace → Layouts, Window →
Default, Mapping, Content layout): **Default** keeps the viewport at the left, the
Inspector and the tools in one place at the right and the drawer under them;
**Mapping** makes the viewport large with the Outliner and Scenario tags in two
places at its right; **Content** puts the tag tree large with the Inspector
beside it. **Reset layout** is Default. Every panel is a row of the Workspace
menu's Panels group and of the Window menu, checked while open; a row shows or
closes it, a tool's row also picks the tool.

| Part | Rule |
|---|---|
| Two homes | The [workspace switch](studio-redesign.md#the-document-strip) groups **World**, **Tags**, **Scripts** and **Cinematics** ahead of documents. The viewport and tag tree share a place by default. In separate places both show |
| The front tab | The tool or document in front (`chain.open`, a click in the viewport, a lens that names a tool) brings its tab forward |
| Width | The main divider follows the window until a drag pins it: a quarter of the room between 340 and 420 points for the tools in front, the share the Bench asks for (` and `chain.layout {here}` let go of a pinned share) |
| Drawer | The row's tabs open and close Console, Problems, Jobs and Imports; the row stays at the window's foot with its note. A page with no dock (Home, a full-width editor) keeps the drawer under it |
| Kept | One dock for the repository and one for the map, with the floats and the closed panels, in the session (`Frame::docks`, `app/restore.rs`); a panel a session did not know sits beside the Inspector |
| Lock | **Lock layout** stops the drags, the menu rows and `layout.set` |

`layout.get` and `layout.set` read and move the dock
([agent-api-workspace.md](agent-api/agent-api-workspace.md#layout)).

While a tag of an open level is on the Bench, the World and the tag tree take
no room (`ui/frame.rs` `parks_home`): the editor has the width, with the
[Scenario tags column](#map-tags-column) as its navigator. The game, the camera
and the selection are untouched, so going back to the level finds them as they
were, and a parked World releases captured input.

The tag head's **World
beside** switch shows it next to the tag to compare. A floating World or tag
tree stays. A share set for the class in front (below) also shows the World.

The viewport's share follows what is in front of the Bench
(`app::bench_share`); a share the user sets beats it, per class.

| Class | In front | Here | Bench |
|---|---|---|---|
| World | Here, a placement, the level's scenario or structure, a brush, a cinematic | 75 % | 25 %, at least 360 pt |
| Form | a tag with no editor of its own, a string table, the Fields, Bytes, Live and Patches lens of any tag | 50 % | 50 % |
| Editor | the primary lens of a bitmap, material, model, sound, animation, HUD or screen; a package, the game | 20 %, hidden under 260 pt | 80 % |

The backtick key and `chain.layout {here}` set the share for the class in
front, and let go of a share a divider drag pinned ([Docking](#docking)).
**Reset layout** resets every class. The session keeps each choice in
`"split": {"world": 75, "form": 50, "editor": 20}`.

The Bench keeps 360 pt when both panes fit. The default level editor column
takes at least 440 pt when there is room for a 260 pt preview. A divider
choice uses the normal split and floors.

The level editor keeps its preview beside it at narrow splits. Other
editors hide Here below 260 pt.

The standalone Textures, UI Screens, HUD and variant editors and the package
stack use the full work area. The Drawer uses the space above its row when it is open.

| Bench shows | When |
|---|---|
| the link's editor | the chain has a link in front (`bench_of`) |
| an editor with no address yet (variants, playlists, screens, HUD, textures, voice, Forge, a source asset, a package) | it is the document in front; the chain goes back to Here (`sync::off_chain`), except when the bench in front opened it: a HUD link's HUD tool, a screen link's UI Screens (`sync::brought_by`) |
| the Scenario home's tools, each a panel of the dock beside the viewport (Outliner, Scenario tags, Environment, Geometry, Playtests and Simulations, Scripts, Cinematics) | at Here, the scenario, or a placement in a level; Environment is [light-lens.md](light-lens.md) |
| a bench of [benches.md](benches.md) (design) | its destination's link is in front |
| how to fill it | nothing open |

**Content → Scenario tags** shows the tags of the current map: the Scenario tags
column beside a tag on the Bench, else the Scenario home's **Scenario tags** tool
([Scenario tags](#map-tags), `ui::frame::show_map_tags`). **Content → Tags**
or the **Tags** tab opens the Tags home while the map stays open; the
**Scenario** tab or **Workspace → Return to scenario** goes back to the scenario.
In a map Cmd+L shows or hides the Scenario tags column beside a tag, and
switches the Scenario home between **Scenario tags** and **Outliner** elsewhere;
outside a map it opens the Tags home.

The chain and the app stay in step (`App::sync_bench`, once a frame): one
placement picked in Here is a hop to `place:` from Here; clearing the pick
takes a placement's bench back to Here; a tag link shows the open level's
copy, else the first map in reach, read only.

`chain.layout {here?: 75|50|20, home?: "map"|"tags", level_tab?: "outliner"|"tags"|"environment"|"geometry"|"playtest"|"scripts"|"cinematics", drawer?: "console"|"problems"|"jobs"|"imports"|"", tags?: {types?, text?, uses?}}`
sets the divider, the home, the Scenario home's tool, the drawer and the [Scenario tags](#map-tags) filters; `chain.get`
answers them as `layout`, with `here_by: "user" | "kind"` saying who set the
share.

## Controls

Bar controls use one helper per kind. The standard specifies their colours, states and dimensions. [Studio design standards](design-standards.md)

| Kind | Meaning | Helper in `ui/controls.rs` |
|---|---|---|
| Breadcrumb, tab, segmented control | Follow the editor path, switch documents or choose a view | `breadcrumb`, `crumb_separator`, `document_tab`, `tab`, `segmented` |
| Action | Perform the named verb immediately | `ghost` on bars, `primary_action_off` for the scenario run command, `action` in forms |
| Menu | Open a list | `menu`, `status_menu`, `field_menu` for inspector values |
| Rich menu | A menu of commands, settings and options, each row with its icon, title, explainer and shortcut ([Menus](design-standards.md#menus)) | `rich_menu`, `rich_rows`, `rich_row`, `rich_tiles` |
| Menu bar | The menus of the global bar and of the World toolbar act as one bar: hover to switch, Left and Right to step ([Menus](design-standards.md#menus)) | `controls::Bar` (`ui/controls/menu_bar.rs`) |
| Picker | Open a dialog or placement chooser | `picker` |
| Status | Read the current state | `readout` |
| Toggle | Turn a setting on or off | `toggle`, `switch` |
| Tool | Select a viewport editing tool | `named_tool`, `tool` |

A label cut to fit ends in **…** (`controls::fit_text`), with the whole
text as its tooltip; the gate reads it as cut, not as a picker.

| Rule | |
|---|---|
| One lens | a segmented control of one option is not drawn (`controls::segmented`): a lone lens is no tab bar |
| Off actions | an action that cannot be done now is greyed with its reason in a one-line tooltip (`controls::action_off`), as **Duplicate** and **Delete** in the placement picker with nothing picked |
| Say it once | the map tab names the level. The Scenario tab names its job and Properties identifies the selection. A level's own node says `this level` without its origin `level` (`place_facts`) |
| World text | overlay text stays inside the picture and clears adjacent labels. Scale guides stack their labels with leader lines |
| Off options | a segmented option that cannot be picked is greyed and says why in a one-line tooltip (`segmented_off`, `Some(reason)` per option) |
| Row menus | a row with many commands has one **Filter v** or ellipsis menu, not a run of inline words: the field panel's filters are one **Filter** menu beside its search, and a list's commands one ellipsis menu on its hovered line ([tag-editing.md](tag-editing.md#lists-blocks)) |
| Names | fixed controls have distinct names. Breadcrumb labels come from the project and their position gives them context |
| Actions | keep commands out of navigation groups. The **Documents** overflow menu follows the document tabs; the Maps picker is in the bar's **Content** menu |
| Global bar | left to right: **Workspace ▾** (**Home**, then below a rule the layout items); **Content ▾** in five groups, each under a heading and each row with an id `shell.menus` lists and `shell.menu` runs: **Scenario** (**Scenarios**, **New map...**, **Scenario tags**, **Sky** and **Water** (the open level's [3D sky](light-lens.md#original-sky-or-3d-sky) and the [Water tool](water.md)), **Lightmaps**, which opens the [Lightmaps window](light-lens.md#lightmaps): each BSP's lightmap, the shading views and Bake behind a confirm); **Game types & modes** (**Game types & modes...**, the window that lists every mode, rule and variant ([game-setup.md](game-setup.md#game-types--modes)); **Firefight** and **Siege**, always listed, which open their Map home editor on a multiplayer map and else the window with how to open one; **Forge** (the open level as a map variant)); **Rules & variants** (**Game type scripts** (rules scripts), **Game variants** (a game type's settings as a form), **Playlists**, **Skulls**, **Campaigns**); **Library** (**Tags**, **All** (the Tags browser with its search, type, origin and map filters cleared), **Strings**, **Fonts**, **Films & Screenshots**, **Games**); and **Imports** (**Imports**, the [Imports](imports.md) tab of the bottom drawer); **Engine ▾** (**VR**, **UI**, **HUD**, **Session**, **Rendering**, **Objects**, **Simulations**, **Benchmarking**, **Patches**; UI and HUD leave Home, the repository and the open link for their own pages, and Session, Rendering and Objects open the running game's Session, Render and Objects lenses). Playlists brings the playlist document forward even while a script tab is in front (the rows that need no scenario open, **Scenario tags**, **Simulations** and **Patches** among them, say so in their tooltip when none is); **Package ▾**, named for where edits go, **Search** (⌘K), and at the right the active game ▾. The game's menu holds **End** and **Pause** or **Resume** at the top, then below a rule the Engine bench, patches, step and aim selection. The session menu holds the engine's controls, aim selection and sending edits, and under them at most one quiet line per problem in the editor's words (a build that lacks live-edit calls, an engine that didn't answer with **Retry**; rows the build can't offer are hidden, [Editor words](design-standards.md#editor-words)); the Engine bench and patches are in the **Engine** menu |
| Chain row | shares the document row. A hairline precedes the breadcrumbs when any are shown. The current breadcrumb is underlined |
| Document strip | the **Scenario** \| **Tags** switch, a divider, then the tag and tool tabs, with **Documents** if they overflow. **Scenario** is on the switch while a map is open; a click on it is the way back to the level from any tag |
| Bench header | view tabs, with a picker at narrow widths. A tag's title band groups name and actions, path and edit destination above its lenses ([tag-editing.md](tag-editing.md#the-tag-sheet)) |
| Drawer row | its tabs, the status read-out at the right and a blue strip across the bottom |
| Chips | a chip in a list says only what the row's place does not: inside a group of one type there is no type chip (`controls::row_chip`, `check_chips`). The placement picker, the Library with a Type chosen and command-bar results of one kind leave it out |
| Folded rows | one tag placed many times is one placement row, `frag_grenade ×8` (`outliner::folds`); it opens to the numbered placements, and a click on it selects them all |

The UI gate and frame shots run `controls::check` and `controls::check_chips`.
They check that labelled chrome uses a control kind, follows that kind's
marks, and has a distinct name. Type chips must add information to their group.

The gate also fails World overlay text that overlaps other text or runs off
the picture (`controls::check_overlay`), and a kind listed with nothing in
it (`  (0)`) while **Show empty kinds** is off (`controls::check_empty_kinds`).
It fails a duplicate ID too: Dear ImGui's count of items sharing the hovered
item's ID (`Headless::id_conflicts`, `controls::check_id_conflicts`). Players
run with `io.ConfigDebugHighlightIdConflicts` off, so the gate is the check.
A map's ID is its source and name (`here-h1-beavercreek`, `here-ce-3fa2-mymap`), as two games share names.

**Content → Scenarios** (`chain_row::maps_popup`, opened by `ui/bar.rs` under the
Content button) opens the level picker (`ui/chain_row.rs`), built from
`App::level_catalog` (`app/level_catalog.rs`). The VR workspace's scene
control opens the same picker (`chain_row::scene_popup`, `Use::Scene`): the
Halo 2 tab only, no import cards or shared maps, the chosen level marked, and
**Content stage** where **Close level** is.

```text
+-----------------------------------------------------------------------+
| [Search levels]   Halo 1   Halo 2   Halo 3   Content   Close level    |
|                                                                       |
| XBOX                                                                  |
| +-----------+                                                         |
| | + Import  |   a source detected and not yet imported                |
| +-----------+                                                         |
| XBOX · CAMPAIGN                                                       |
| +-----------+ +-----------+ +-----------+ +-----------+               |
| | picture   | | picture   | | picture   | | glyph     |               |
| | Armory    | | Cairo     | | Outskirts | | Metropolis|               |
| | 01a.map · | | 01b.map · | | 03a.map · | | 03b.map · |               |
| +-----------+ +-----------+ +-----------+ +-----------+               |
| XBOX · MULTIPLAYER      MAP PACK · MULTIPLAYER      PC                |
+-----------------------------------------------------------------------+
```

| Part | What it does |
|---|---|
| Tabs | **Halo 1**, **Halo 2**, **Halo 3** and **Content**, in that order. A tab is drawn only when it has a card: a game's tab when one of its sources is detected or opened, **Content** when a package exists. One tab alone draws no bar. The open level's game is the tab the picker starts on |
| Groups | in a game's tab, each source's edition (**Xbox**, **Xbox 360**, **Map pack**, **Xbox DLC**, **PC**, **Custom Edition**, in `level_sources::EDITIONS` order) then **Campaign**, **Multiplayer** and **Shared / UI** under it, as `Edition · Kind`. A source the user opened by hand that the disc folder does not hold lists as **Opened · Kind**. **Content** lists the packages under `<data>/maps` (yours, edits of disc maps and converted Halo 1 maps) |
| One row per level | a level is one card per game and file stem, however many sources hold it: the disc and its installed copy, the Map Pack and the disc, Halo PC and Custom Edition, a source opened by hand and the scanned one. The card opens the best source (installed, then the disc folder, then the opened map; a level Studio cannot read comes last), takes a picture from the others when its own has none, and its tooltip ends `also on: <editions>` (`Tab::merge_duplicates`, `level_catalog::judge`). Cmd+K lists the same one row per level (`app::commands::levels`, detail `also on: ...`), and Recent resolves a level opened from a folded source to the kept card. A package never folds into a disc map |
| Search | filters every tab by title, file name and a package's map and directory; a tab with no match is not drawn; Enter opens the first card shown |
| Cards | 168 pt wide, four to a line: the map's picture from its card (a package's `[package] image`) or its kind's tinted glyph, its name, then its file and kind. The open level or package has the accent border. A description is the card's tooltip |
| Source card | a source detected in the disc folder that is **not imported** (or out of date) is one card, **Import** (**Update**), whose click starts the install job (`Action::InstallContent`, as Home's). A source Studio opens (a Halo 2 disc, a Halo 1 Xbox disc, a Custom Edition folder, the Map Pack, DLC maps) lists its levels as well. A source Studio cannot read lists its levels dimmed once installed (the card's tooltip says why), and one nothing imports (Halo 2 PC maps) is one dimmed card saying so. A **Halo 3** level opens from the imported store (`app::store_levels`: the Halo 2 map the game builds for it, read-only in the sense that Save writes a new package); one the store lacks reads `import to open` and its click imports the disc, then opens it; while that runs it is dimmed and reads `importing` ([Halo 3 in Studio](../../games/h3/import.md#in-studio)) |
| Close level | closes the level and stands in Content |

The sources are the disc folder's (`app::content_sources`, Home's folder),
named by each game's finder through the registry
([Level sources](../../dev/multi-game.md#level-sources)); a level's name
comes from its game's cards once its source is the open one, else it
shows its file name, and its picture from its game's finder
(`Finder::picture`), else the open source's card, else the kind's glyph. Campaigns sort in play order, the rest by title.

A click on the open level goes back to its scenario; another card opens its
level (`Action::OpenContent`, `Action::SelectMap`, `Action::SelectHalo1Map`)
or its package (`Action::OpenPackageEntry`) and selects its scenario in the
tag tree.

A card's ID is its source and map (`here-ce-3fa2-mymap`; an opened
source's `here-h2-02_pier`), as two sources share names. The picker is as tall
as its cards need, up to 80 % of the window, then scrolls.

## Opening a level

The scenario viewport frames the open map and takes the full height of its pane.
The initial split gives it 75 percent of the editing width.

Select, Move, Rotate and Add placement share its toolbar. The menus at its
right are rich menus ([Menus](design-standards.md#menus), `ui/toolbar.rs`,
`ui/layers.rs`):

| Menu | Holds |
|---|---|
| **Camera** | Frame scenario (Home) and Frame selection (F); the fly speed; the mode (Free, Follow player, Player's eyes, Game camera) as segments |
| **View** | Shading as segments; the layer presets; Block-out settings (construction grid, edges, scale guides, plan, grid step) while Block-out is on; X-ray and All labels; then every layer as a switch row in its type's ink with its count, by group. Right-click a placement or volume layer to Solo it; a placement dragged onto a layer's row moves it there |
| **More** | Find and add (Find placements and BSPs in a narrow pane, Add placement, Add map text, New scenario tag), then the tools the strip had no room for under Block-out, Select and transform, Precision, Edit and View. A tool's row shows its state (its key, a switch, or its value); Snap, Tool options, Add placement, View, Camera and Brush open their lists over More |
| **Add placement** | a tile menu of the placeable kinds in their type glyphs; a refused kind fades with its reason |
| **Snap** and **Options** | switch rows for grid and angle snap with their steps; Options' nudge steps, handles, placing and display switches, slope limit and random turns |

**Walk here** or **Launch** plays the level ([editor-play.md](editor-play.md#walk-here-and-launch)). The session
menu in the global bar carries pause, resume and stop controls across tabs.

A multiplayer level with authored [camera points](cinematics.md#camera-points)
opens on the first point's pose (`cinematics::opening_camera`). The viewport
keeps the authored pose on resize and switches to free controls on camera input.
Other levels open on the play space (`Session::opening_bounds`,
`Camera::frame_play_clear`).

| | Opening a level | **Frame all**, **Frame scenario** (Home) |
|---|---|---|
| Bounds | the box the starting locations, netgame flags and netgame equipment mark (every placement when there are under 4 of those), less the 4 % at each end of each axis, padded 4 units across and 1 up and down: the rock, sky and backdrop round a level do not widen it | `Session::play_bounds`: the whole structure; the placements' box when it is over 2 times narrower |
| Fewer than 4 placements | the structure's vertices less the 1 % at each end of each axis | the placements' |
| Angle | 25 degrees down (the top of the picture is 5 degrees above the horizon, so the sky shows), looking along the shorter side turned 15 degrees: the longer side runs across the picture | yaw 45 degrees, 35 degrees down |
| Fill | the box's side corners to 1.5 of the half-width (past the edges), its height to the half-height, whichever first | its corners to 0.92 of the picture |
| Code | `App::fit_level_camera` | `App::frame_level_camera`, `camera::fit_bounds` |

Both fits use `Camera::fit_view`, which bisects the distance. The automatic
opening view first tries four sides at 25 and 37 degrees down, with eyes
capped at 10 units above the play bounds. It keeps the first view that shows
at least three quarters of the placements.

When structure hides the play space, `Camera::frame_play_interior` samples
eyes inside its bounds at several heights and beside clusters of placements.
Each eye looks across the level toward the in-bounds placements' centroid
with a 75-degree vertical field of view. The search ranks views by the
fraction of placements visible in the picture, with rays across each
marker's width to count partial visibility. For equal coverage it
favours pitches from 15 to 40 degrees down, closest to 25 degrees.

A candidate needs clearance around the eye and an unbroken ray to an
in-bounds placement in the picture. This connects the eye to playable air
even if the centroid lies inside a tower. Both faces of opaque structure
triangles block rays. A level without in-bounds placements uses the centre of
the bounds as its sightline target.

An interior view takes precedence when it matches or improves the best low
orbit's coverage. If neither search finds a usable view, the
camera tries steeper fitted orbits, then steps across surfaces towards the
centre. The last fallback starts above the placement nearest the centre.

The automatic opening view fits again when the structure arrives after the
placements and when the picture changes shape, until the camera is moved. Around the level the backdrop is the
map's fog colour when it has fog ([editor-scenario.md](editor-scenario.md),
"The map's sun and fog"). The
picture runs flush to the pane's left, right and bottom edges under a 34 pt
strip (8 pt in, 4 pt above and below its row).

**Find placements** or Cmd/Ctrl+F opens the searchable list of placements and
volumes over the viewport, in the menus' popup look. The BSP menu lists each
BSP as a rich row under **Switch BSP** (its clusters and faces, the open one
current) and **Draw BSP switch volume…**, then the area picker. Double-click
a BSP row or a surface to enter geometry editing.

**New tag…** in the Tags home creates a tag source scoped to all maps.
**New scenario tag…** in the viewport’s **More** menu scopes it to the open Halo 2
map. **New screen tag…** in UI Screens offers screen groups for the main menu.
**New HUD tag…** offers HUD groups for the map open in the HUD editor. All four
open the same type and path picker (`ui/new_tag.rs`). Studio writes a tag source
with schema defaults into the selected package and opens its source tab.
Choose a package when no edit target is set. Add any required references and
assets in the package before building it into a map.

The Scenario home keeps the viewport beside the map's tools
(`ui/frame/level_panel.rs`, `app::level_tab::LevelTab`): each tool is a
panel of the dock, tabs of one place at the viewport's right until the user
drags them elsewhere ([Docking](#docking)). Studio saves the last tool for
each level in the session.

| Part | Rule |
|---|---|
| Width | A quarter of the room between 340 and 420 points; the viewport keeps 260 (`level_panel::width`) |
| Resize | Drag the divider. A share asked for (`chain.layout {here}`, the backtick key) replaces a dragged width |
| Kept | The session keeps the dock, with the Scenario tags column's width and the tag sheet's aside (`Frame::widths`, `app/restore.rs`) |

| Tool | In the column |
|---|---|
| Outliner | The map's header: its picture, name and description (the package's card, else the source's), then its scenario path, file size, header checksum, BSP count and game types (`App::map_facts`, read from the map and its markers). Then level dimensions, face total, script and cinematic counts, then the placements by kind. Expand a kind for instance names, types and teams. Unnamed instances show their type or palette name in dim text with a small index suffix. Pick an instance to select and frame it. **Properties** edits the selection. **Placement tool** groups nudge, snap, gizmo and creation settings |
| Scenario tags | Every tag the map holds, by type ([Scenario tags](#map-tags)) |
| Environment | Time and weather, sky, lighting and bake ([light-lens.md](light-lens.md)) |
| Geometry | Structure areas by BSP, cluster and instance, face counts and the selected area's mesh tools |
| Playtests and Simulations | The test's start, its checks and results |
| Scripts | The map’s scripts in a central document with an outline and source |
| Cinematics | Cutscenes, timelines, camera points and playback. **Drafts** opens shot authoring |

The central document strip keeps the level available beside open tags.
Scripts and Cinematics use the document area. World returns to the level
outliner.

Opening a tag from Scenario tags or a reference brings its editor to
the Bench. Selecting a block-out brush or plan mark in the viewport
shows its properties in the column until the selection changes.

### Map tags

The **Scenario tags** tool lists every tag the open map holds
(`ui/sidebar_tags.rs` `map_tags_tool`, `app/map_tags.rs`). The scenario
tag is one row of it.

| Part | Behaviour |
|---|---|
| Arrangement | **Type**, **Path**, **Related** or **Similar** (`map_tags::Arrange`), shared by the tool and the column. The chips, filter and Find uses apply to all four |
| Type | One group per tag group, with its toned-down type glyph, plural name and count, in name order. A group the registry and kinds don't name is called by its file kind in words (**Planar fog**), never its raw code (`sidebar_tags.rs` `group_title`). The type shows in the header only; a row has the name and the size. The first opens on first use; a path filter opens every group with a match |
| Path | The tags' folders as a collapsible tree with a count on each (`ui/tag_tree.rs`). A filter opens every folder with a match; one closed under a filter opens again when the words change. A newly active tag has its folders opened and is scrolled to; **Reveal current** does it again |
| Related | **Uses** and **Used by** of the anchor, direct references only, each with the field that holds it (`map_tags::neighbors::related`) |
| Similar | Up to 100 tags of the anchor's type that share name words, folders or dependencies, best first, each with why (`neighbors::similar`). Never the anchor. A word or dependency held by most of the type is not counted |
| Anchor | The tag Related and Similar list. Coming from Type or Path it is the active tag (in front, else on the chain, else last clicked). It stays while neighbours are opened; **Centre on** the active tag, or **Show Related/Similar to this** on a row's menu, moves it |
| Chips | One row: **All**, then the types the map holds, Weapon, Vehicle, Biped, Bitmap and Model first, then Shader, Equipment, Projectile, Scenery, Effect, Particle, Sound, Animation, Collision and Structure. The ones that don't fit are behind **+N**, a picker with a search box over every type; chips that are on take the row's room first, and **+N** counts any still hidden. Chips are multi-select; none on is All |
| Filter | Every word is in the tag's path (either slash) or names its type (group code, kind or file extension). While words filter, each group leads with exact names, then name prefixes, then name parts, then folder matches |
| Count | While the list is narrowed it says how many of the map's tags show (`map_tags::count_text`) |
| Row | The path's last part, the size, then one mark: **uses it** or **used by it** against the tag hovered or in front, else **Edited** for a tag changed in this session or in a package, else **This scenario only** for a tag no other map holds. A list under 400 points wide (the column) drops **This scenario only** and Path's group code, so the name has the room. A read-only tag's name is dim; an unmarked converted tag says its game (`h3`). Hover shows the [tag hover card](#tag-hover-card) with the full path, type, size and how far the tag reaches (**This scenario only**, **shared by 4 maps**) |
| Hover | The rows that use the tag and the rows it uses are marked, and its placements are outlined in the viewport |
| Click | Opens the tag in its editor on the Bench (`library::open_editor`) in the preview tab ([Opening tags](#opening-tags)); the scenario tag shows its fields. A double-click keeps the tab, Cmd/Ctrl-click opens a tab beside the front one, Alt-click or **Open as Fields** on the row's menu shows the fields |
| Drag | Onto a reference field, a list's bar, the viewport or a palette ([studio-redesign.md](studio-redesign.md#drag-and-drop)) |
| Right-click | **Open as Fields**, **Show Related to this**, **Show Similar to this**, **Copy path**, **Open in Tags** (the Tags home at the tag, its scope All maps), **Find uses** |
| Find uses | Lists only the tags that reach the tag (`tag_api::uses`) and outlines the placements that use it in the viewport. **Show all tags** ends it |
| Selection | The tags of the placements selected in the view are marked, and their groups open |

`chain.layout {level_tab: "tags", tags}` shows the tool and sets the
filters, and answers the groups
([agent-api-workspace.md](agent-api/agent-api-workspace.md)).

### Map tags column

While a tag of the open level (not its scenario) is on the Bench, the same
list stands at the Bench's left, 260 points wide (`ui/sidebar_tags.rs`
`map_tags_column`, the window `bench-map-tags`): **Scenario tags** and the count,
the path filter, the row of type chips and the groups, sharing the Scenario tags tool's
filters. The tag in front is its selected row. The column narrows, down to
180 points, to keep 420 points for the tag beside it, and shows while the
Bench has room for both; its close button or Cmd+L hides it, and
Cmd+L or **Content → Scenario tags** shows it again.

### Tag hover card

Use `h1` or `h3` at the start of a search in Scenario tags or the Library
to inspect a converted store. Pick a donor level and check the dependency
list against the open map before writing a take. A blocker prevents the
write. The picker for an existing reference lists tags available in the
current map.

The Scenario tags list, the tag tree and its search results, the tags gallery
and reference fields share one card (`ui/tag_preview.rs` `Card`). A row calls
`preview::offer` (or `offer_keyboard` for a list's own cursor) and the command
bar's draw, which runs after the windows each frame, shows it beside the row. It
takes no focus or clicks.

| When | The card shows |
|---|---|
| At once | Name, type, game, literal path, whether the shown map holds the tag and how many maps do |
| After 0.27 s (`PEEK_DELAY`) | The draft bitmap or a framed model, a silent waveform, a tinted decal or a particle render for `effe` and `prt3`. A shader or legacy particle can show a labelled source bitmap |
| Space on a sound | Plays or stops it (and does not peek). Leaving the row stops it. Space typed into a search box does not audition |
| Mouse button down, or Esc | No card |

### Opening tags

A tag of the open map opens in a document tab (`app/shell.rs`), as in
VS Code:

| Gesture | Tab |
|---|---|
| Click in a tag list (Scenario tags, the Scenario tags column, the Tags home, a Links row) | The **preview** tab: its name faint with a dotted rule; the next preview takes its place (`App::frame.tab_open`, `Tabs::open_tag`) |
| Double-click, **Keep open** on the tab's menu, a double-click on the tab, an edit of the tag | The tab is kept: the next preview opens a tab of its own (`App::pin_doc`) |
| Cmd/Ctrl-click, middle-click (a list row, a Links row, a reference's **Open**) | A kept tab just after the front one; the front stays (`App::open_tag_beside`, `Action::OpenTagBeside`) |

Several tags open as several tabs. A tag's tab carries its type glyph and its
scope chip, **This scenario** or **All scenarios** (`App::tab_scope`), the scope its
bench edits with ([tag-editing.md](tag-editing.md#the-tag-sheet)). `shell.tabs`
answers `preview` and `scope` per tag tab, and `shell.open {tag, preview}`
opens a tag in the preview tab ([agent-api.md](agent-api/agent-api.md)).

Raw Halo 1 maps open as read-only references. Their tabs list the source
placements and assets available for that job. Shared bitmap data and BSPs
without editable geometry expose their tag fields.

The viewport status line shows the pointer's world hit, camera coordinates,
fly speed, selection count and viewport dimensions. An absent hit shows a dash.
**Placement tool** and the toolbar options share the same settings.

Open **BSPs → Draw BSP switch volume…** and draw the trigger in the viewport.
In the selected volume's Inspector, use **Link BSPs** to choose the source
and destination in scenario order.

Adding the link is one undo step. See
[trigger volumes](editor-scenario.md) and
[`volume.link_bsp`](agent-api/agent-api-pairing.md).

## Surfaces and controls

The global bar groups workspace and content menus at the left. The search
button expands into the free space between the menus and game status.
Narrow windows keep the shortcut and shorten the status to **Game**.

Long package names use up to 180 points. Hover for the full name.
A blue selection fill distinguishes the active tool from neutral hover. [Studio design standards](design-standards.md)

| Size | Value |
|---|---|
| Type | Inter: caption 12, body 13, body strong Medium 13 (the primary button, the selected tab and row, form section labels, card titles), head SemiBold 13, title SemiBold 16, hero SemiBold 22 (one per screen); JetBrains Mono 12 for code, 13 for the terminal. |
| Icons | Lucide outline (`assets/fonts/lucide-subset.ttf`), merged into Inter at 13 for text; `Fonts.icons` through `theme::icon_size` at 16 (icon buttons, toasts); one glyph per meaning in `theme::icon` |
| Controls and rows | 26 high comfortable, 22 compact (`theme::control_h`, `theme::row_h`); form rows 30 or 24 apart; the global bar with its breadcrumbs 32 (`BAR`), document strip the height of one control, viewport strip and bench head rows 34 (`STRIP_H`), drawer row 30 (`DRAWER_ROW`), status bar 22, their ends padded 10 |
| Radius | 4 controls, tabs, chips, wells, child wells and the focus ring (`CONTROL_R`), 3 checkboxes and slider grabs, 6 popups, menus, combo lists and tooltips (`POPUP_R`), 5 scrollbars; panes and full-width list rows stay square |
| Spacing, comfortable | item [6, 4], inner [6, 4], window [10, 8], indent 16, section gap 14, toolbar pad x 8, raised command pad x 10 |
| Spacing, compact | item [6, 2], inner [4, 2], window [8, 6], indent 14, section gap 8, toolbar pad x 6, raised command pad x 8 |
| Other spacing | every popup, menu, combo list, context menu and tooltip [10, 8] (`POPUP_PADDING`), compact table cells [5, 2] |

Two densities, chosen by the surface and never by a setting.
`theme::density(ui, Density::Compact)` returns a guard that pushes the
compact spacing and makes `control_h`, `row_h` and the primitives follow
it. The field sheet (the Fields, Bytes, Live and Patches lenses and the
placement inspector), the Library's tag tree and results, tables and the
Problems list are compact; bars, panels, popups, dialogs and settings are
comfortable.

Wells and raised controls have a 1 pt border that brightens under the pointer; focus is a 1 pt accent outline inside the control ([control states](design-standards.md#control-states)). A bar that pushes its own padding gives it back to its popups and tooltips (`theme::popup_padding`), and `theme::float_shadows` shades every floating surface after the frame's last window.

The terminal font is JetBrains Mono, which draws box drawing, blocks,
arrows and geometric shapes, with the Symbols Nerd Font cut merged in for
the private-use rows (`theme::TERMINAL_SYMBOLS`).

`theme.rs` holds the primitives the controls draw through; marks are
strokes (`theme::chevron`), never filled triangles or `>` and `v` text.

| Primitive | Look |
|---|---|
| `button` | `Primary` is the brighter raised face with Medium text, `Secondary` and `Danger` are raised and bordered, `Ghost` is a bare toolbar verb |
| `icon_button` | `control_h` square, dim glyph at rest, bright glyph on a grey fill when selected |
| `combo`, `field_button` | raised and bordered, text left at 8, a chevron at the right edge less 12; no arrow square. An open combo keeps its bright border. A combo's name is its preview (`All types`) |
| `checkbox` | a 16 pt box, a dark tick on a bright fill when on (brighter under the pointer, darker held), the label 8 after |
| `paint_face` | the one surface painter of every custom control: `Face::Bare`, `Raised`, `Primary` or `Well` in its `Press` state |
| `search` | the well with the search glyph, a ghost × while it has text |
| `number_f32`, `number_i64`, `number_hex`, `number_row_f32` | the well, the value left at 8; drag to change, Ctrl+click to type; a vector's fields carry X/Y/Z/W stripes |
| `tree_node`, `tree_row`, `fold`, `fold_count` | a chevron in a 16 pt gutter, the label at gutter + 4; hover and selection lifts |
| `group_header` | SemiBold text, then a hairline to the right edge |
| `empty_state`, `empty_state_action` | centred in the pane: a faint glyph, the title, a dim hint wrapped at 280, one secondary button; no card |
| `kv`, `kv_link`, `key_hint` | label and value rows; key caps |
| `popup_style` | the popup fill, the strong border, `POPUP_R` and `POPUP_PADDING`, pushed around a popup's Begin |

Breadcrumbs and toolbar menus sit directly on their surface and gain a
fill on hover. Property values have their own surface inside the inspector.
The selected object's name leads the sheet, followed by labelled values
and expandable details. Inspector tabs collapse to a view picker when
space is tight.

The viewport groups test, placement, and editing controls on a single rail
at wide widths. This takes its direction from [Prometheus's live map and
placement workflow](https://connortumbleson.com/2025/02/03/halo-2-map-editor-prometheus/).
The tag browser and inline inspection draw on [Baboon](https://github.com/Zoephie/Baboon).

## Content

### Content menu

Open **Game types & modes** to choose a map editor, rule script or
variant. **Firefight**, **Siege** and **Forge** also have direct entries.
When no compatible map is open, the mode explains how to choose one.

### Drawer

The bottom row toggles Jobs, Problems, Console and Imports. Open Jobs
from the tag’s delivery menu to inspect a pending edit or reload.

### Tag browser

The Tags home's tag tree (`ui/library.rs`, the tree in `ui/tag_tree.rs`): every
tag of every map, by path, as a file tree. The unit is the tag path: a tag that
14 maps hold is one tag. A path splits on `\` and `/` into folders
(`scenarios > multi > lockout > lockout`), each folder with the count of the
tags under it.

A leaf has a coloured type glyph and a dim type suffix. A filter that already
names its type takes the place of the suffix. Writable tags in the open level
have brighter names. **Edited** marks changes to tag bytes. The Tags home
also marks tags edited or supplied by enabled packages.

Only the open folders' rows are listed, and a list
clipper draws the ones on view, so 24 000 tags cost a screenful. A click opens
or closes a folder.

The rows are the Index's (`api::bench::library_tags`, the
filters of `library.list`).

The Tags home lays out from the top left: the heading, the search and its
filters, then the rows, with no centred block (an index still building or
failed is a heading and a wrapped line from the same corner). **View by**
(Folders or Type) groups the rows by the tag path's folders, or under each
tag type's word. The **Map filter** is a row of chips, one per picked map
(a click drops it), and a picker that adds one; with maps picked, **Only in**
keeps the tags those maps hold and no other map does, and **Shared by** keeps
the tags every picked map holds. Both read the Index's reach and are kept in
`App::frame.tags_home`, which `chain.layout` sets
([agent-api-workspace.md](agent-api/agent-api-workspace.md)). The search box
reads tokens: `bipd:` (a tag group and a colon) keeps that group, and
`map:name` keeps the tags that map holds (it may repeat); the rest is the name
search.

Search ranks matches (`ui/library.rs` `ranked`): exact names, then exact paths
and name prefixes, then the named type, then where in the path the words are,
then tags the open level holds. It reads group codes, type words, pasted paths
(`path.vehicle`, `tag:vehi:path`) and ignores `halo 2`/`h2`.

The line above the results counts matches against the tags
searched. Each result has its group and folder under the name. Up and Down move the selection, Enter opens it, and
Reveal in tree opens its folders.

A click, double-click or Enter opens a tag in its editor
(`library::open_editor`), which is the field form for a type with no other;
with Alt it opens the fields (`library::open_fields`). Bitmap and model
previews are on the [tag hover card](#tag-hover-card) and at the top of the tag
form. Links sits beside the form. The fields are editable at
once; the sheet's edit line says whether edits go inside this map or to
every map that uses the tag, and a click on its scope chip switches it.

**Content → Text** searches **Localized strings** in the open or browsed map
using `strings.list`. Choose a language, then click a row to edit its text
in that language (`ui/text.rs`):

```text
+-----------------------------------------------------------------+
| [Find words or a string name]                              [en] |
| 212 matches · lockout                                           |
| Name              Text                                          |
| a_button_prompt   Press (A) to start                            |
| flag_taken        Taken by the enemy             edited         |
| ...                                                             |
|-----------------------------------------------------------------|
| flag_taken · ui\mp_messages · edited                            |
| [Taken by the enemy___________________________________]        |
| Taken by the enemy                                              |
| [Save] [Revert] [Use game text] [Icons...] [Copy]               |
+-----------------------------------------------------------------+
```

| Part | What it does |
|---|---|
| Table | Name and Text. A click selects a row. An overridden row's text is in the accent colour with **edited** at its right, and its tooltip gives the game's own text |
| Field | the selected row's text in the language shown. Icons are `‹E123›` tokens in it (its font has no glyph for them) |
| Preview line | the field's text as the game draws it, each icon as the game font's glyph picture |
| **Save** | `strings.set`: writes the text as a line of the write target's `strings/<map>.yaml` (`scratch` when none is chosen). Off, "Nothing changed", while the field says what the row shows. The game shows it after a map reload, which the bar counts and offers |
| **Revert** | puts the field back to the row's text. Off while nothing changed |
| **Use game text** | `strings.reset`: takes the override out. Drawn on overridden rows only |
| **Icons…** | a picker of every private-use glyph the game font has, each drawn as the game's own glyph (`app::glyph_set`, from `font_edit::OpenFont::glyph_rgba`). Hover gives its code and, for the Xbox buttons, its name; a click inserts it at the field's cursor |
| **Copy** | puts the field's text on the clipboard |

The table draws the same glyph pictures in place of `‹E123›`. The glyphs are
read from the open source's fonts folder (the font with the most icons); with
no fonts the table and preview show the tokens and the picker says why.

**Content → Fonts** opens the Font editor on the open source's `maps/fonts`
([fonts.md](fonts.md)).

**Content → Films & Screenshots** opens the browser of the owner's films and
screenshots, the film player and the screenshot viewer ([films.md](films.md)).

To place editor text, choose **More → Add map text…** in the map viewport
and click a surface. Text opens **Map annotations** with that position. Save
the label to show it in the editor viewport. Search the annotations and select
one to edit it.

Studio keeps annotations per source map or authored map package in its local
data under `studio/map-text` (`app/map_text.rs`).

**Engine** is one flat menu in two groups: **Parts** (VR, UI screens, HUD) and
**Running engine** (the Engine bench, `Action::OpenEngineBench`, and Patches), the
latter off with no level open. Go to includes the parts' destinations,
the Text workspace, and New map and New cinematic.

A tag that maps hold in different contents is one tag with variants; a variant
is one asset of the store's catalogue, so files that differ only in what ties
them to their map are one variant (`app/graph.rs`, `Index::copies`); without a
current catalogue it is one file. Browsing by type is the Type filter. It is
Here on the Tags home. A tag row drags onto the Scenario tab, which opens the
map to drop it there.

A tag's data lives in its Bench: the Fields lens (the header with its path, the
export and import bar, the fields and a **Resources** list), the Bytes lens (the
selected row's details, its element's bytes and the **Data and resources**
fold with each data and raw resource's size) and, in the sheet, the size row
(size) and **Links** (**Uses** and **Used by** with their fields). There is
no panel of tags by type and none of data and bytes (`Panel::Tags` and
`Panel::Bytes` are gone with their window ids `tags` and `tag-bytes`; the Bytes
lens is the window `bench-bytes`).

## Types and destinations

A node has one type and one destination, whatever address names it
(`NodeType::of`). A tag group the table does not list is Tag data.

| Mark | Type | Groups | Opens in |
|---|---|---|---|
| `L` | Level | `scnr`, `sbsp`, a map | World |
| `L` | Light | `ltmp`, `sky `, `fog `, `fpch`, `ligh` | Light |
| `P` | Placement | `place:` | World |
| `T` | Tag data | every other group | Fields |
| `M` | Model | `hlmt`, `mode`, `coll`, `phmo` | Model |
| `H` | Material | `shad`, `stem`, `spas` | Material |
| `B` | Bitmap | `bitm` | Pixels |
| `S` | Sound | `snd!`, `lsnd`, `udlg` | Wave |
| `A` | Animation | `jmad` | Motion |
| `F` | Effect | `effe`, `prt3`, `PRTM`, `pmov`, `cont`, `deca`, `lens`, `MGS2`, `tdtl`, `egor` | Effect |
| `C` | Cinematic | `cine:` | Timeline |
| `U` | HUD | `nhdt`, `hudg`, `hud:` | HUD |
| `U` | Screen | `wgit`, `wgtz`, `wigl`, `skin`, `unic`, `screen:` | Screen |
| `R` | Script, rules | `script:`, `rules:` | Script |
| `K` | Package, patch | `pkg:`, `patch:` | Packages |
| `G` | Game, live object | `game:` | Engine |
| `X` | Raw resource | `raw:` | Bytes |

A tag also has the lenses `fields`, `bytes`, `live` and `patches` after its
`primary` lens, and a type its own (`own_lenses`, `lens_ok`): `mouth` on a
`snd!` or `udlg`, `rig` on a `mode`, `hlmt` or `jmad`, `light` on a map and on
the Light groups. `hud:<package>/<name>` and `screen:<package>/<name>` are
addresses of a package's own content, so it has a chain link; the chip says
`in its package` and its origin is `package`. A group with a space in it
(`sky `) is written as its eight hex digits by `fourcc_text`; `of_group` reads
both forms.

The bodies of the HUD, Screen, Timeline, Motion and Effect destinations, a
sound's Mouth lens and a level's Environment tool are designed in
[benches.md](benches.md), with the groups each takes. What every one of them
stands on is built: the registry above, the stage's Draft, Game and Diff
switch (`bench.stage`, `bench.compare`, `app::bench_stage`) and the reloads
of the game's host sources (`ui.reload`, `hud.kit.reload`).

## The chip

A reference in the window shows its type glyph and name. The API describes the same link as `[B] crate_diffuse > Pixels  23 maps  disc  changed by: none`.
Type and name, destination, reach (maps holding it, from the Index), origin
(`disc`, `map pack`, or both) and the packages that patch it. Reach is
`reach not read yet` while the Index builds and `not in the tree` for a
node it lacks. `changed by` is always none until scoped patches exist.

## The chain

`Chain` holds links and a cursor. A link is an address, the bench's lens and
selection when it was left, and the edit scope. The cursor is the link whose
bench shows; none is Here alone.

| Move | Does |
|---|---|
| open (`chain.open`) | replaces the links with that one (a pick in the Tags home, Scenario tags, Cmd+K, Go to, a Problems row); `follow: true` hops instead |
| hop (`chain.open {follow}`, `Chain::hop`) | a click inside the bench (a reference's Open, a Links chip, a References row): adds a link after the cursor and drops the links past it. An address at or before the cursor moves the cursor back to it, its lens updated, and adds nothing. The chain keeps 12 links, the oldest dropping |
| back (`chain.back`) | the cursor to the link before, or to `to`; no link closes |
| forward (`chain.forward`) | the cursor one link on, until a hop drops what lay ahead |
| a click on a link | the cursor to that link |
| close (`chain.close`, `Chain::close`) | a middle-click or right-click Close on a link: drops it and the links past it; a cursor on or past it moves to the link before, or to Here |

## Peek and edit strip

`node.peek` reads what a click would open without moving the chain: type,
path, destination, reach and variants, whether the open level holds the node
(`here`), who changes it, the actions (`place` only for placeable groups),
and the edit strip. A hover on a chain link shows the same card
(`peek_text`).

The edit strip marks level-only edits with a leading dot
(`This level: lockout  1 of 23`). A tag reached from the repository edits
every map that has it. A hop from a level-scoped bench keeps that scope.
Use `scope: repository` on `chain.open` to override it.

The strip names `scratch` when no package is chosen.

The bar draws up to three breadcrumbs (`app::crumbs::shown`). Older links
collapse into one `…` menu before the parent and current links. Each crumb
leads with its type's glyph and adds its kind word when the name matches
the preceding breadcrumb or level (`battle_rifle Bitmap`).

The drawn path ends at the underlined current link. Back and Forward walk
the full chain.

## Keys

| Key | Does (`shortcuts::TABLE`, everywhere) |
|---|---|
| Space | peek: the card of the chip the mouse is over (the bench in front's when none is); Space again or Esc closes it. The chain does not move |
| Cmd+[ , Cmd+], mouse buttons 4 and 5, the tag head's two arrows | Back and Forward through what the Bench showed (`ui::frame::step`): along the chain first (`Chain::back`, `Chain::forward`), else through the tags visited in the open map (`NavAction::Back`, `NavAction::Forward`); nothing closes |

The chain row's links are the chips Space reaches today (`Frame::hovered`).

## Command bar

Cmd/Ctrl+K opens Go to anything (`ui::palette`; its rows come from
`command.list`, see [studio-redesign.md](studio-redesign.md)): a
modal panel centred a little above the middle of the window, no title bar,
at most 980 by 540 points.

```
+----------------------------------------------------------+
| (search) big field                                       |
| All  > Commands  # Tags  @ Objects ...      map › tab    |
+------------------------------+---------------------------+
| TAGS                      3  | [glyph] name              |
| [g] name  …\folder  [Shader] | Shader · shad             |
| COMMANDS                  2  | full\path\of\the\tag      |
| [z] name  detail      [Cmd+S]| Map, Size, Used by        |
|                              | [ picture / waveform ]    |
|                              | [Open] [New tab] [Reveal] |
+------------------------------+---------------------------+
| Enter open  Cmd+Enter new tab  ...  Tab section  Esc     |
+----------------------------------------------------------+
```

| Part | Is |
|---|---|
| Keys | The field has keyboard focus from the frame the bar opens (the request repeats until the field is active, because a window that is still sizing drops one), and again after a click or Tab, with the caret at the end so typing adds to the query (`keys::CaretEnd`). Esc closes from anywhere in the bar (in an argument form it steps back to the list); Cmd/Ctrl+K again closes; a click outside closes. Up, Down, Page Up, Page Down, Home and End move; Enter opens; Tab jumps a section. For a tag, Cmd/Ctrl+Enter opens it in a new tab, Cmd/Ctrl+Shift+E reveals it in Tags, Cmd/Ctrl+Shift+C copies its path and, for a sound, Cmd/Ctrl+Y plays or stops it (`keys::shortcut`). `verdict` and `Focus` hold the rules |
| Rows | `theme::ROW_H` high: the type glyph in its colour (`theme::type_glyph`), the name with the matched letters in the accent colour, and at the right a chip with the type in words (`type_name`: a tag group's name as `kinds::group_word` writes it, else the Guerilla name, else the four letters; a level, project or place says so) or, for a command, its shortcut on a key cap. After the name, dim: a tag's folder, cut from the front so its end stays (`identity::elide_front`), with its map first when that is not the open one; any other row's detail. The selected row is filled |
| Filters | A chip for each prefix of `command.list` (`>` commands, `#` tags, `@` objects, `:` places, `=` values; **All**, or **Go to** in Quick open): the one the query starts with is lit, and clicking another swaps the prefix and keeps the words (`keys::Filter`). At the right of the strip, the open map and the front tab's name |
| Sections | A small dim header with the row count: Fields, Commands, Tags, Levels and projects, Places, Objects. A section next to others shows five rows and an `N more` row |
| Footer | Key hints (`theme::key_hint`) for open, close and section, then the selected tag's action keys, or move for any other row |
| Preview | The right 42% of the panel, for the selected row, read once the selection has held 0.15 s so typing and arrowing never wait on it. A tag: its name, type in words and group, full path, map, size, the maps that use it (`Index::reach`), and, by `tag_preview::peek_kind` as on the [tag hover card](#tag-hover-card), a picture (bitmaps, render models, objects; the bitmap an effect, decal or shader uses) or the sound's play toggle and waveform (`tag_preview::Sound`, which shows its length). A voice (`palette_pane::VoiceInfo`): its state, what is left to set up, the dataset's clips and minutes, and a few of its lines with their length. A package item (`palette_pane::ItemInfo`): its kind and, for a PNG bitmap, its picture. A level: its card's thumbnail and description, and `Open now` when it is the open one. A command: its description and shortcut. A picture or sound that is not read yet shows `Loading preview` for a frame, then reads (on the UI thread, once per row; the pane keeps the last one). The tag's size, picture and sound need the tag open in the shown map; a tag from another map shows its path, type and users, with a prompt to open that level for its preview |
| Actions | Under the preview, a rule and buttons for the kind, wrapping to the pane's width (`controls::action_off`, ids `palette-*`), each one Studio already does: **Open** (Enter's action; **Set up voice** for a voice with no dataset, **Open level**, **Run**, **Go to**, **Go to field** by kind), and for a tag **Open in new tab** (`Action::OpenTagBeside`, off until the tag is in the shown map), **Reveal in Tags** (`frame::open_in_tags`), **Copy path** and, for a sound, **Play sound** / **Stop sound** (`Sound::toggle`). **Open in new tab** and **Reveal in Tags** close the bar; the others keep it open |

## The test, read-only

Placements, cutscenes and live objects are nodes beside tags
(`app/places.rs`): `place:<map>/<list>/<index>` and `cine:<map>/<name>` from
the open level (its palettes, object names and the Cinematics tool's rows),
`game:object/<handle>` from the paired game's stream. Their chips read
`this level` or `live` for reach, and `level` or `game` for origin.

| Part | Reads | Method |
|---|---|---|
| Links column | the Index's edges, the open level's placements, the stream's objects, the cutscenes' calls | `node.column` |
| Content (the tag tree) | every tag path once, with reach (maps, variants and the maps per variant) and origin | `library.list` |
| Live lens | the paired game's object of a placement, a tag's objects, a level's counts | `bench.live` |
| Timeline | one cutscene's calls by track, a placement's calls lit | `bench.timeline` |

The Links column's edges are the table in the agent API's "The test,
read-only" ([agent-api-workspace.md](agent-api/agent-api-workspace.md#the-test-read-only)).
`library.list` offers `place` on a row the open level holds and `bring` on one
it lacks; neither acts yet. A tag's Bench head offers **New from this** and
**Bring into** (`ui/bring.rs`), two buttons that each open a popover: a path or
a donor map, **Count**, which counts the closure each map would get and what
blocks it, and **Write**, offered only when nothing blocks it (`tag.new_from`,
`tag.take`). The count reads as one status line (**Ready to write**, or the
first blocker), the whole count on hover; a write's result is a status-bar
line. The head keeps its two rows. The Live
lens has no acts either, and names what the stream lacks (an AI state, a
bitmap's binding, a sound's instances) as a method the game's agent API would
need.

J1 (one object to everything about it, and back) runs as socket calls in
`api::tests::bench_tests`: a placement's column, its tag, the tag's bitmap,
back along the chain, the cutscene with the placement's call lit, the Live
lens on the placement, the live object's own column, then Here. A hop from a
bench drops the links ahead of it (`Chain::hop`), so the walked branch is in
Back and Forward only until the next hop.

## Scoped patches

The edit strip reads `EDITED IN  package [x]  maps [..]  <summary>` and
`N changes  a live, b needs reload`; the chip's `changed by` reads
`pkg (maps)` (`frame::Edited`). A change made from the repository applies to
every map that has the tag; one made from a level, to that level, marked with a leading dot. The Patches window (`ui/patches.rs`) lists the write
target's patches with an on box, the op, the effect, the count over the
maps, a maps picker that shows the counts of each scope before one is
chosen, and Revert. The patch model is in
[tag-workspace.md](../../tools/workspace/tag-workspace.md#patches).

## The package stack

The global bar (`ui/package_bar.rs`) carries the package part of the frame:

| Control | Does |
|---|---|
| **Package ▾**, labelled with the package every edit is written to (**Unsaved content package** while none is chosen: the local package `scratch`, made on the first write; nothing asks first) | the menu lists **Scratch**, the other local packages, **New package…** and **Enabled packages…** (with how many are on), which opens the Packages bench (`[K]`) |
| Packages bench | the stack in load order: a box per package (`core` and `ui` are always on), Up and Down, Export, how many of its patches are on, and which fields it overrides or is overridden in (the later package wins). **Import…** reads a `.h2pkg` |
| N changes wait on a reload | a package or patch turned on or off, or a patch whose op is `reload`, is not in the running game until its map is read again. **Reload map** reads it again and clears the count; it is off with no paired game |
| Import dialog | the archive's preflight, before anything is written: patches that apply, are skipped by their guard or lack their tag over this tree's maps, what it requires that is missing, and whether it replaces a package. **Import** writes it off in the set; it runs once ticked |

A toggle rebuilds only the maps the package's patches reach
(`App::changed_package`). `package.stack`, `package.move`,
`package.import.check` and `package.import` do the same without the window;
see [agent-api-workspace.md](agent-api/agent-api-workspace.md#packages).
The state is `app/package_stack.rs`; a patch toggle made in the Patches
window waits the same way (`App::patches_write`).

## One World

The World is one view that edits and plays, and it is always the game's
own picture: the open map's game, at rest while editing
(`Play::drive_rest`, its simulation unmounted) and running in Play. Studio
draws no picture of the level. **Play**, **Walk here** and **Launch** mount
the simulation in the same game; **Stop** unmounts it and the World stays
the game's picture at the same camera (`Play::back_to_map`). **Play here**
in Block-out brings the test forward at the camera's ground point.

The World has one draw path, `ViewportView::draw` (`viewport.rs`): the
game's frame is the backdrop (`ui/game_view.rs`), and with the editor
camera's pose (`play::camera::Pose::camera`, the camera the game drew the
frame from) it draws every overlay and runs every tool on it:

| Over the game's picture | Where |
|---|---|
| Markers, volumes and captions, hidden behind the level | `viewport/picture_marks.rs`, depth from `viewport/picture_depth.rs` |
| Gizmo, G / R / S, the selection's bracket and label | `ViewportView::gizmo`, `viewport/modal.rs` |
| Add (Shift+A) and pie (Q, middle click) menus | `viewport/menus.rs`, `ui/viewport_menus.rs` |
| Tags dropped from the Browser, placed where the cursor meets the level | `ui::interact::drop_target` |
| Picks, Alt-click cycling, cluster and dot picks, double-click focus, sky hover | `viewport/tools.rs`, `ViewportView::focus_at` |
| Place, label, map text and volume tools; Encounters; Scatter and launchers | `viewport/tools.rs`, `viewport/encounters.rs`, `viewport/place_tools.rs` |
| Block-out: grid, built edges, gauges, picked brush and its tools | `viewport/blockout.rs` |
| BSP areas, edit mode, sculpt, the whole BSP | `viewport/bsp_area.rs`, `viewport/mesh_tool.rs`, `viewport/sculpt.rs`, `viewport/bsp_whole.rs` |
| Time-of-day bar and the sun's handle | `viewport/daylight.rs` |
| The editing mode's palette with Done / Esc | `viewport/palette.rs` |
| Layer overlays: live players, cinematics, decals, readiness, spots, encounters, game setup | `viewport/{mirror,cinematics,decals,readiness,spots_overlay,encounters,game_setup}.rs` |

Everything is drawn on the CPU through ImGui's draw list; Studio holds no
GPU picture of the level. The World edits while the game does not hold the
input and Studio sent the pose: the Free cam (Editor) and the Placed cam.
Only the Free cam flies: right button and WASD/QE, the wheel, middle-drag
pan, Alt-drag orbit; the moved pose goes to the game each frame it changes
(`Play::drive_camera`). The Spartan's view has no pose to aim tools from:
it shows the picture only, bar a Forge palette item placed by the game's
own camera sample.

Until the game's first frame of this level (booting, an exit, the restart,
a game on another level) the pane is empty under one quiet line,
`Starting the game...` (`PlayUi::world_loading`); an exit or a failed start
says why along the picture's foot, with **Restart** after a failure
(`PlayUi::world_note`, [game-view.md](game-view.md#when-the-game-exits)).
`world.get` and `view.stats`' `world` answer `source: draft` with the
`why`.

**The foot of the picture** is one stack with no overlap
(`viewport/status_rows.rs`): the time-of-day bar lowest, the status line
(the BSP editor's "Editing BSP: ..." or the selection) above it. Each is
one row; text that does not fit is cut with an ellipsis and whole in its
tooltip.

**Editing modes** (the BSP editor, Block-out, an armed placement tool) show
a floating tool palette over the picture (`viewport/palette.rs`): the mode's
name, its tools as large icons (the active one lit, its key in the tooltip)
and an exit button marked Esc. Drag it by the title; it stays inside the
picture and keeps its place. The BSP editor is the Geometry tool of the Map
home: its exit, and **Esc** with no area picked (an armed tool, an edit
mode, the selection and a picked area go first), return to the tool before
it, else the Outliner, and put the pointer back to Select
(`App::leave_geometry`, `Action::LeaveGeometry`, `App::step_out`).
Esc in a text field drops its focus first; a second Esc leaves the mode.

With `game.settings {live_world: false}` (tests) no game starts at rest;
the World is the empty pane until a game is started.

**One editor camera.** Studio's viewport camera is the only editor
camera. The game is sent its pose and lens every frame it changes (outside Play it is the only camera: no
picker, [game-view.md](game-view.md#follow-the-open-map), "Cameras").
Flying over the game's picture moves this camera. Play and Stop do not
move it: after Stop the World is where the camera was before Play.

**One home per control.** The World's strip holds the editing tools,
**Walk here** and **Launch**; nothing under it repeats a menu.

| Control | Its one home |
|---|---|
| Shading (Game, Flat, Lightmap, Collision), Presets, layers | **View** |
| Bake, Lightmaps..., Lighting (Retail, Dynamic), Dynamic's bake line and the sun | the **Environment** tool (`ui::light`, `ui::light_bake`, `ui::light_env`) |
| Framing, fly speed, lens; in Play, Spartan or Free cam | **Camera** (`ui::toolbar::camera_body`) |
| Start mode, the game's own overlays, session, bots, player, VR bench | the Jobs drawer's **Game** fold (`PlayUi::game_details`) |
| Taking control of the Spartan | a click on his picture; Escape gives it back |

The Lighting looks are the game renderer's own views, applied to whichever
picture the World shows (`scenario_edit::native_view::Lighting::debug_mode`, put in force
for the frame by `level_frame::Look::debug`):

| Look | What draws the level | Debug mode |
|---|---|---|
| **Game** | the world's programs, layers 1, 5, 7, 8, 15, 20 | `lit` |
| **Flat** | the same world, base colour unlit (`world.wgsl`, `level_world::encode_debug`) | `flat` |
| **Lightmap only** | the same world, lightmap alone | `lightmap` |
| **Texel density** | the same world as a colour ramp of lightmap texels a world unit | `lightmap_density` |
| **Collision** | the collision BSP (`level_frame::collision::CollisionStage`, the game's model pass) in place of the world | `lit` |

The choice also reaches the running game (`play::shading`), each time it
changes and again to each game Studio pairs: Game is `render.mode lit`, Flat
`flat`, Lightmap only `lightmap`, Texel density `lightmap_density`. A new game starts lit and is sent nothing
for Game. The game has no mode that draws the collision BSP's surfaces, so
Collision there is `lit` with every structure layer hidden
(`render.toggle structure.layer<N>`) and the Collision geometry overlay on
(`debug.view`), the BSP's edges as world lines; leaving it shows the layers and
turns off an overlay Collision turned on.

Shading is the only source of the
game's `render.mode`. The Light/Sky panel's 3D sky (with its bodies) and edited
clouds reach it as `render.environment` (`play::env_sync`): the whole cloud
layer, not only the moved fields, since a map with no `clds` tag has no layer
for a `clouds.<field>` param. The 3D sky draws under every Lighting and
choosing it leaves the Lighting as it is; only Dynamic relights the level from
the live sun. Under Retail the level keeps its baked light and the
bodies are lit by the sky tag's sun at the level's own time
(`sky_draw::Volumes::encode_sky`). The Clouds row (`graphics.clouds`) is put
on with a layer in force (`env_sync::Sync::step_clouds_row`).

Neither the Draft nor the game at rest runs the simulation: the level, its placements and objects
stand at rest, with no AI, physics or scripts, until Play
([game-view.md](game-view.md#play-and-the-warm-game)).

Edit's picture is the game's own renderer's: with a native world, the world,
the collision, the placed objects and the sky model are stages of a
`level_frame::LevelFrame`, which `native_render::Renderer` draws on the UI's
own `wgpu` device (`viewport/level.rs`, `LevelView::applies`): layer 1 and
the world (or the collision) in the Opaque slot, the objects after them,
the later layers (5, 8, 20, 7, 15) in AfterLights, then the sky model, and
the graph's sun, clouds, volumes, sky bodies, shadows and post around them.

The sky model is the game's sky stage with no game
(game-render `native_objects_glue::host::HostSky`, a
`level_frame::SceneLayer`): the scenario's first sky, loaded once per map
with the game's loader and planned by its planner, its rows made from the
tags and the executable's constants in place of guest memory
([the sky with no guest](../../engine/native-render/objects/native-objects-sky-host.md)).
It shows while the Sky layer is on. The sky and the placed objects load
on a thread of their own (`viewport/level.rs`, `Loading`): the map reads
and the programs' compiles never hold the window, which keeps drawing
until they are in, as it does while their pipelines compile.

In the Game
look the world is the game's own layer 3: its material programs compiled
as the game compiles them, our lightmap bundle and its live bounce when
the BSP has one (else the sky groups with the sun the level's sky names),
the cascades with the structure's cutout casters
([level-world.md](../../engine/native-render/world/level-world.md)). One
upload serves every look: a look change uploads nothing.

The bake is the game's choice for the BSP (`level_light::relight::level_bake`
from the store's checkout and the data root); a finished background bake
re-reads it (`Session::retake_bakes`; nothing is held to re-read until the
native art is read, which takes the bake as it stands) and the world uploads
again, with the game's no-bake fade. `view.stats` gives each BSP's `bake`
once the native art is read (`native.loaded`); before that it says
`loaded: false` and reads nothing. A BSP with no
bake of ours draws the no-bake path (the sky's own sun, live) at once, with
no wait on a bake.

Nothing else draws the level. What the game's renderer cannot draw is a
gap, never a stand-in, written `part: reason`.

Studio's offscreen pictures (`view.snapshot` with a camera of its own)
list every reason in `view.stats` (`native.gaps`, each BSP's `gap`); no
banner is drawn over the World, which is the game's picture.

| Part | Why | What is missing |
|---|---|---|
| world | a BSP in the Game look: the game's world compiles no material of it (`NativeWorld::gap`) | the material's templates |
| sky model | its load or its plan refused (no sky in the scenario, the executable's constants or stream formats did not read, a part's pipeline, a Halo 3 sky's family parts) | what the reason names |
| objects | a definition did not load, a part has no layer-3 program, or the sorted layer's parts (transparents) are left out | what the reason names |
| object lighting | the game's lightmap sample under each object runs on its memory: the objects take the game's default lighting and cast straight down at full strength | a tag-fed sample ([native-objects-host.md](../../engine/native-render/objects/native-objects-host.md)) |
| collision | the level's collision BSP did not read | |

In the Game look the placed objects are the game's object stage
(`HostObjects`, [native-objects-host.md](../../engine/native-render/objects/native-objects-host.md)):
each at rest in the frame's scene, its layer-3 parts planned by the game's
planner and drawn by its objects stage after the world, lit by the live sun
and its cascades under Dynamic. The game's shadow list picks which of them
cast, and the world's sun frame casts them into the cascades. In Flat, Lightmap only and Collision they
draw through the game's model pass (`model_gpu::GpuModels`) in the frame's
debug mode.

The sun is the Environment's time of day (`Sun::Hour`, or `Sun::Angles` off
the day's path), read each frame, so dragging the sun or the time of day
moves the light, the sky and the clouds on the next frame. The clouds are
the layer in force (`sky_clouds::get`), the Lighting the paired game's
choice (the game's own, Retail, until one is chosen: `Engine::lighting_shown`), the fog the sky tag's. The map's sky
choice (**Original sky** or **3D sky**, the Environment tool) is in force in
the same process (`app::sky3d::put`), so the 3D sky's ring, planet and moon
draw in this frame under Dynamic, lit by the live sun, at the authored sun
as well as a moved one, and a sun behind the arch dims the level's direct
light and its shadows as in the game (`sky_bodies::eclipse` in the sun
block the world stage writes)
([the 3D sky](../../engine/native-render/notes/2026-12-07-3d-sky.md)).

The picture stays in the renderer's targets
(`Renderer::draw_hosted`) and `Viewport::render_over` copies its colour and
depth, GPU to GPU, under the edit view's glyphs, markers, selection,
overlays and gizmos.

The camera flies (right mouse, WASD) and the sun's
handle drags over this picture in every state: there is one view, Studio's
own, and Play is not needed for either. It is drawn at the pane's pixel size
(the pane's points times the display scale), the lens fitted to that aspect
(`level_frame::fit_aspect`), so nothing stretches. The lens is the Camera
menu's **Field of view**, 70 degrees across 4:3 by default, the measure
the game's `render.view` takes ([game-view.md](game-view.md#follow-the-open-map)).

A map with no native world draws no level, only the edit view's overlays.
The popped-out Game window draws through the main window's
`gfx::GfxContext`, the same frame. Lights, decals, decorators, water and the
HUD-side post are not drawn: the spike's table of what remains is in
[the level frame spike](../../engine/native-render/notes/2026-12-07-level-frame-spike.md).

Studio's picture beside the game's at one camera, by the agent API:

```sh
h2-editor call view.camera '{"target": [x, y, z], "yaw": 30, "pitch": 15, "distance": 12}'
h2-editor call view.snapshot '{"out": "/tmp/studio.png", "size": [1280, 720]}'   # picture.game, picture.sky, picture.view, picture.gaps
h2-editor call game.camera '{"mode": "editor"}'                                  # the game's view on the editor camera
h2-editor call game.snapshot '{"out": "/tmp/game.png"}'
h2-editor call bench.compare '{"draft": "/tmp/studio.png", "game": "/tmp/game.png", "out": "/tmp/diff.png"}'
```

The local viewport smooths 3D edges with SMAA before drawing controls, labels,
and editing handles (`scenario_edit::render::Viewport::antialiased`). **Walk here** or
**Launch** starts simulation. Projection and lighting options affect the
picture. A launch failure preserves the editor camera and selection and puts
retry and details next to the run action. The trace and render comparison
remain under Controls.

The agent API can request a particular source using `world.source`. A gizmo
drag goes through `world.move` either way and writes the placement's position
to the open scenario in the selected package, or scratch when no package is
selected.

Block-out, the World's toolbar mode for grey-boxing a level with brushes
and terrain, is a design: [blockout.md](blockout.md).

## The game (Engine bench)

`play/engine.rs` holds what the paired game answered and
`ui/engine.rs` shows it in the Bench window (`ui/bench.rs`), beside Render passes, which keeps the pass tree:

| Rows | Read from the game | Shown |
|---|---|---|
| Pass groups | `render.passes` (`passes`: id, requested, scheduled) | a box each; a change is `render.pass.set` (`on` releases it), the game's private view override |
| Perf | `profile.capture {ticks: 30}` | `frame`, `busy`, then each phase (`cpu`, `submit`, `gpu-wait`, `render`, ...) as mean, p95 and max ms |

The rows are the game's answers, not Studio's measures, so they are the
numbers `h2 agent render.passes` and `h2 agent profile.capture` print. They
are read about every two seconds while the bench is drawn or `bench.engine`
is read, and the agent API's switches wait for the link's next frame.
Memory, sim and gpu rows of the concept's table need game methods whose
shape is not fixed yet; the bench shows the phases the capture names.
