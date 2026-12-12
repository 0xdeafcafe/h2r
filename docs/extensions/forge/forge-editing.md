# Forge editing: the monitor's controls, tools and properties

Status: Partly built. The Halo 3 button table, flying with thrust and fine movement, pick up and drop, manipulating a held object, movement and rotation snap, world or local axes, Coordinates with typing and nudging, hold to delete, undo and redo, the Tools picker with the Objects, Links and Nav tools, the object menu, a Properties page with Heading and the spawn, goal and item rows, Tool settings with Movement snap, Rotation snap and Axes, the Overlays page with the Markers, Other monitors, Axes and Nav problems overlays, **Generate nav** with the nav's sectors and links drawn in the game, the placed objects browser, the Map limits page, hold A to select, groups (Select, Group selection, Pivot in local sessions, Lock group, Ungroup), labels (Label, Label number, Clear label), prefabs (Save as prefab, the object menu's Prefabs row), the Map variants pages (Save, Save as, Load, rename, duplicate, delete), the AI and objectives page with **Build AI ground**, which reloads the running map onto the map it builds ([forge-map-variants.md](forge-map-variants.md), "AI ground"), and **Test waves**, and **Rebuild map**, which reloads the running map onto the document's build and keeps the session ([forge-design.md](forge-design.md), "Rebuild map"), exist. A picker of a script's declared labels and lights are design.
Code: `crates/extensions/forge/src/tool.rs` (`Tool`, `Action`, `Input`, `Command`), `crates/extensions/forge/src/session.rs` and `session/groups.rs` (`Session`), `crates/extensions/game-forge/src/forge_controls.rs` and `forge_controls/bindings.rs` (pad, keyboard and agent input; the bindings table), `crates/extensions/game-forge/src/forge_screens/sheet.rs` (the menus' tables), `crates/extensions/game-forge/src/forge_glue/editing.rs` (the host). Tests: `crates/extensions/forge/src/tool_tests.rs`, `link_tests.rs`, `props_tests.rs`, `group_tests.rs`, `tests.rs`; `forge_controls.rs`, `bindings.rs`, `forge_screens/tests.rs` and `forge_glue/editing/tests.rs` in `crates/extensions/game/src`.
Switch: `forge`, listed in [switches.md](../../runtime/switches.md). No switch of its own.

What a player can do as a monitor in a Forge session, and which button
does it. The behaviour takes after Halo 3's and Halo: Reach's Forge,
with the parts of Halo Infinite's that Halo 2's engine can carry. The
look is Halo 2's: every screen and HUD piece named here is drawn as
[forge-firefight-ui.md](forge-firefight-ui.md) says.

The architecture
under it (the document, the log, the kit, the network modes) is
[forge-design.md](forge-design.md). The rule that must hold: **every
edit is one op in the session's log**, made by `forge::Session` from a
`tool::Command`, so the pad, the keyboard, the agent API and a peer all
edit through the same path and undo the same way.

Evidence labels are those of [docs-style.md](../../meta/docs-style.md),
plus **C**: the retail games as publicly documented, with the source in
[notes/forge-prior-art.md](notes/forge-prior-art.md).

Choose **Forge Body** in **Settings** or **Game Setup**. If the map
lacks the preferred body, pick another for this session or use **Free
camera** locally. A bare local map opens directly in free camera.

Press **X** or **F** for the side panel and **Back** or **M** for the
Forge menu. Use left and right to change tabs.

## What it takes after

| From | Taken | Not taken |
|---|---|---|
| Halo 3 | the monitor and its buttons; the object menu by category with a count left; a budget that is a counter; spawn and goal objects edited under a chosen game type; item properties; teleporter channels; Forge as a lobby mode with split screen, System Link and Live; save as a map that plays in custom games; the session as a film (**C**) | Run-Time Minimum and Maximum (Halo 2's spawner respawns each entry on its own, **E**, [forge.md](forge.md) 1.2); Symmetry; Spare Clips, until an entry field for it is found |
| Halo: Reach | rotation snap; Coordinates with nudging; a fine mode; Normal, Fixed and Phased as one Physics choice; a structure palette of pieces; labels that give an object its part in a game type; boundaries as volumes (**C**) | Forge World as one large map: a session edits the map the disc has |
| Halo Infinite | movement snap; world or local axes; typed numbers; duplicate; groups and prefabs; a browser of placed objects; limits shown by kind; placed lights; logic as a graph; undo and redo, which here also work with other players (**C**) | free scale; welding; an editable pivot; light probes, reflection volumes and sky settings; hiding objects; a node canvas on a pad |

### The Infinite features, judged

"Fit" is against Halo 2's engine and our session: a document of ops,
objects that are guest truth, tool state that is presentation
([forge-design.md](forge-design.md), "Who owns state").

| Feature | Verdict | Fit | Cost |
|---|---|---|---|
| Undo and redo | built | An undo is the author's inverse op in the log, so it works in a shared session, where Infinite's does not (**C**). `Session::undo`, `Session::redo` | none |
| Movement and rotation snap | built | Tool state only: the frame is rounded before the op is made (`Tool::set_movement_step`, `Tool::set_rotation_step`) | none |
| World or local axes | built | Tool state: which basis the snap, the nudge and the gizmo use (`Tool::set_axes`); Local is the pickup's basis | none |
| Typed numbers, Coordinates | built | A frame is six `f32` values kept bit-exact in the document (`forge::Frame`), so a typed number is the number saved. Halo 3's variants quantise positions (**C**, [forge.md](forge.md) 1.1); ours do not. A typed or nudged value moves the held thing live, and closing writes one op (`Session::hold`, then `move_thing`) | none |
| Duplicate | built | One `Placement::Add` with the source's tag from the placeable palette, at the frame in front of the monitor. The tool holds the copy at once (`Session::duplicate`, `Tool::take_up`). In a kit session (`Session::duplicate_kit`) a spawner or starting point copies its editable fields, a teleporter keeps its role and takes the channel a new one takes, and a goal keeps its team and order with its own default area (a hill takes the next free hill); each is one undo step and takes a spare kit row, or is refused with the kit's sentence. A session without the kit refuses them ("Duplicating a goal needs a kit session."). | none |
| Placed-object browser | built | A picker over `Session::objects`; choosing a row flies the monitor to it (`sheet::placed_rows`, `Camera::toward`) | none |
| Limits by kind | built (P4) | **Map limits** on the Forge menu lists live object pool use and scenario block counts with their known engine limits ([forge-map-variants-ui.md](forge-map-variants-ui.md), "The budget") | none |
| Selection, groups, group pivot | built (P5) | A selection is tool state (`Tool::toggle_selected`). A group is a Forge-family op naming its members by endpoint (`forge_doc::Group`); moving one is a batch of entry sets in one undo step, as a delete of a linked machine is one step (`Session::move_thing`). The pivot, centre or first member, is a field of the op (`pivot_first`); the local Properties page sets it with `Session::set_group_pivot` | none; the document format is 4 (`FORMAT_GROUPS`) |
| Prefabs | built (P5) | A prefab is a small file: tag keys and frames relative to a pivot, no game bytes. Placing one checks every tag against this map's palette and refuses by name | sharing on Live rides F14 |
| Folders, lock | built | A group's name is the folder (the browser lists groups first); lock is a flag on the group (`Forge::GroupLock`) that the tool honours: it does not aim at a locked group's things | none |
| Placed lights | P6 | A kit piece of ours with a generated light tag; colour and size are tag field writes, which are Live ([forge-design.md](forge-design.md), "What the engine allows at runtime"). Halo 2 lights the level from a baked lightmap, so a placed light adds dynamic light only and casts no shadow (**S**: the engine's count of dynamic lights a frame, to be probed) | M, after F8's generators |
| Node graph | F7, [rules-engine.md](../../formats/rules/rules-engine.md) | The graph exists in the design as links between ports ([forge-features.md](forge-features.md), "Teleporters, buttons and triggers"), compiled to the rules IR. On a pad it is edited in the world with the Links tool, one link at a time; a canvas view belongs to the paired editor. Its caps are the validator's and the Forge step's budget of node visits a tick | L (F7), unchanged |
| Bots on an edited map | F9 | `bots::autonav` rebuilds the nav mesh off the game thread | M (F9), unchanged |
| AI ground for scripted games | built (GM3) | Labelled markers on the Objects tool's AI and objectives page, **Build AI ground** and **Test waves** on the Forge menu's Waves tab, and a save that builds first when the ground is stale ([forge-map-variants.md](forge-map-variants.md), "AI ground") | none |
| Test without leaving | built | D-pad Up swaps monitor and player in the same session, as in Halo 3 | none |
| Versions | F14 | A document is content-addressed, so every published save is a version | in F14 |
| Magnets | with F8, kit pieces only | Our generated pieces can carry snap points at face centres and corners. A retail object has none and gets none | S, in F8 |
| Scale | not adopted | Whether a placement's scale reaches collision and physics is not verified ([forge-design.md](forge-design.md), "Not verified"). Kit pieces come in a ladder of sizes instead | |
| Welding | not adopted | Parenting an arbitrary object to another needs an engine entry nobody has proven, and replication of the pair | |
| Editable pivot | not adopted | An object turns about its tag's origin. A group turns about its centre or its first member (P5), which covers the use | |
| Light probes, reflection volumes, sky | not adopted | The level's light is a lightmap in the map file; replacing it is the relighting work, a Rebuild, outside Forge | |
| Hiding objects | not adopted | A hidden guest object changes the sim; the browser's fly-to covers finding things | |

## Controls

One table binds every action: `forge_controls::bindings::BINDINGS`.
The pad gate, the keyboard map, the Controls page and the HUD's prompt
all read it, so none can disagree. The host pad's bumpers are the game's
Black and White buttons.

| Action | Controller | Keyboard and mouse |
|---|---|---|
| Monitor or player | D-pad Up | Tab |
| Fly | Left stick | W A S D |
| Look | Right stick | Mouse |
| Up, down | RB, LB | E, Q |
| Thrust | LT (hold) | Shift (hold) |
| Fine movement, on or off | Click the left stick | Left Ctrl |
| Pick up, drop, confirm | A | Left click, Space or Enter |
| Select or deselect a free object | Hold A for 450 ms in the Objects tool with nothing held | V |
| Turn a held object | Hold RT and use the right stick | Hold the right mouse button and move the mouse |
| Push away or pull in | Hold RT and move the left stick forward or back | Scroll the wheel, or hold the right mouse button and press W or S |
| Roll | Hold RT and move the left stick sideways | Hold the right mouse button and press A or D |
| Duplicate the aimed or held object | Hold RT and tap X | C |
| Object menu with nothing aimed at; Properties of the thing aimed at or held | X | F |
| Delete | Hold Y | Delete or Backspace |
| Cycle area shape in Edit area | Y | Y |
| Close and save a path | Start | Enter |
| Cancel a hold, link or draft, or clear selection | B | Escape |
| Tools | D-pad Right | T |
| Tool settings | D-pad Down | G |
| Overlays | Click the right stick | H |
| Undo, redo | D-pad Left, hold for redo | Z, Shift+Z (also Cmd+Z, Shift+Cmd+Z) |
| Forge menu, in the monitor | Back | M |
| Game menu | Start | Escape with nothing held |

- The layout follows Halo 3's table (**C**), with B as cancel.
  Hold A to select, the D-pad's other three directions, the stick
  clicks and Back's Forge menu are Forge controls. Reach puts its tools
  on B (**C**).
- Back opens the Forge menu only while the player flies the monitor
  ([forge-firefight-ui.md](forge-firefight-ui.md), "The screens"). In
  their own body Back is the game's, the scoreboard: the gate hands the
  game every button but the swap's (`forge_controls::handed`), as Halo 3
  keeps Forge's actions to edit mode (**C**).
- In the Links tool the same buttons mean the same things: A starts a
  link and makes it, X opens the Link question of the thing aimed at,
  hold Y removes its latest link, B cancels a started link.
- Start, and Escape with nothing to cancel, are the game's: they open
  its GAME MENU, whose rows are the game's own. The table's Start row
  does nothing of the session's (`Does::Game`).
- The pad gate reads the controller assigned to Xbox port 0 and queues
  D-pad Up on the press edge. The Forge tick consumes that action to
  request a body swap.
- The UI update publishes player one's screen focus even when the
  simulation is paused (`forge_screens::ui_up`). An active or pending
  screen on the shared or player-one channel takes the pad and keys.
  Up navigates GAME MENU. After closing it, release and press Up to
  swap bodies. A press that starts in the menu stays with the menu.
- Thrust triples flying while held; manipulating, it does not apply.
- Delete during a new placement cancels its preview and leaves the object
  behind it untouched.
- In a path draft, hold the left mouse button or Space to drag a vertex.
  Enter closes the path.
- The Controls page pairs related actions (`bindings::PAIRS`) to fit
  the in-game list's sixteen lines.
- `forge.input` takes each action by the name `Action::named` gives it
  ([agent-api.md](../agent/agent-api.md), "Local Forge session").

## Tools

A tool decides what the reticle aims at and what A does. D-pad Right
opens the Tools picker (`forge_screens::sheet::TOOLS`); the HUD names
the tool in use.

| Tool | Aims at | Slice |
|---|---|---|
| Objects | placed objects; the map's own objects, item spawners, starting points and goals ([forge-map-variants.md](forge-map-variants.md), "Things"); and, in a kit session, new spawns, goals, teleporters and item spawners | built (M5 to M9, P2) |
| Links | teleporter flags and machines, then every port | built (F6); F7 |
| Volumes | trigger volumes, boundaries, barriers | F7, F8 |
| Emitters | emitters | F7 |
| AI | drop zones, bases and cover; X opens a drop zone's squads or the waves ([forge-firefight-ui.md](forge-firefight-ui.md), "The AI tool") | built (FA7 of [forge-firefight.md](forge-firefight.md)); the markers are also placed from the Objects tool |
| Shape, Paint | faces, textures | F13 |
| Nav | nothing: it draws the generated sectors and links, A runs **Generate nav** ([forge-nav.md](../../tools/forge-nav/forge-nav.md), "The tool") | built (F9) |

A tool that is not built is absent from the picker.

## Overlays

An overlay is a drawing the monitor adds over the world. A click of the
right stick (H) opens
the Overlays page: a row for each overlay in `sheet::OVERLAYS`, showing
On or Off, A opening a picker on the two. Every overlay starts On.
Overlays are tool state, as the settings are: never in the document, the
log or the sim (`forge::tool::Overlay`, `Tool::overlays`).

| Overlay | Draws | Off |
|---|---|---|
| Markers | the game type markers: a spawn, flag, hill, teleporter, item spawner and ground label each (`markers_world`) | `Editor::marker_entries` is empty |
| Other monitors | a ring at each other seat's monitor (`Editor::monitor_markers`) | no rings; the seats' bodies stay |
| Axes | the axes and outline at the held or aimed object (`forge_glue::gizmo`) | no gizmo |
| Nav problems | a mark at each problem the last **Generate nav** found (`markers_world::nav_problems`, [forge-nav.md](../../tools/forge-nav/forge-nav.md)) | no marks |
| Block-out | block-out barriers and `Nodraw` faces in their family's colour (`forge_glue::pieces_world`, [forge-blockout.md](forge-blockout.md)); the same page's **Dev view** row is the setting `forge.blockout.dev_view`, not an overlay | no marks |

The sectors and links of the nav are in `forge.nav`'s `overlay`; the Nav
tool draws them in the game while the Nav overlay is on
(`forge_glue::nav_world`). `forge.status`
carries `overlays`, a map of each overlay's name to whether it is on;
`forge.input` takes `overlays` to open the page.

## How Forge things look

| Marker | What the monitor shows |
|---|---|
| Player spawn | The player biped stands on a team-coloured ring. Halo 2's layer 21 hologram shader draws the body. Two chevrons on the floor point along the spawn's facing. |
| Flag | A flag stand has a pennant above its ring. The low rim marks a flag return or bomb site in play. Its full scoring boundary and floor grid appear while editing. |
| Hill or territory | A wall fades towards its upper edge. In edit mode a square grid follows the footprint, including the recesses of a custom hill. The raised plate identifies the objective. |
| Teleporter | The sender has an amber portal and an upward arrow. The receiver has a cyan portal, a downward arrow and floor chevrons pointing along the exit. |
| Weapon spawn | A feathered ring marks the pickup and chevrons show its facing. The ring takes the team colour, or amber for an unassigned weapon. |
| Held marker or object | A carried marker keeps its colour and becomes translucent at the proposed position. A palette object's model follows the proposed position and rotation as a hologram. |

| View | Where to see it |
|---|---|
| Forge monitor and Studio's paired Game panel | The running game's object stage draws the biped and placement model. The marker pass draws the rings, grids and faces. |
| Studio map viewport and `view.snapshot` | The shared markers show the spawn pad, facing and icon. A loaded pickup model stands above its pad. Trigger volumes use the same fading walls and grid. |
| Studio `markers.render` | The contact sheet shows the authored marker shapes in edit and play forms. Use a top view for the grid and an angled view for the wall fade. |

On multiplayer maps without a layer 21 material, the object stage reads
`regret_holo` and its textures from the mounted `00a_introduction` map.
Marker dimensions, colours and opacities live in `game-markers/src/look.rs`.
The session's marker budget and selection order are in `markers_world`.
See [game type markers](../../formats/game-markers/gametype-markers-drawing.md).

## Precision

Tool settings are per player and are presentation: they are never in
the document or the log. They are settings of the profile's store
(`forge.*` in `setting_defs::ALL`, as Firefight's choices are), so they
persist and each has a picker.

| Setting | Values | Default |
|---|---|---|
| Movement snap | Off, 0.05, 0.1, 0.25, 0.5, 1, 2 world units | Off |
| Rotation snap | Off, 1, 5, 15, 30, 45, 90 degrees | 15 |
| Axes | World, Local | World |
| Fine movement | On, Off | Off |

- **Block-out grid** (`forge.blockout.grid`, 1 to 64 units in powers of two, 16 by default)
  takes the Movement snap's place while a block-out piece is held or
  resized ([forge-blockout.md](forge-blockout.md), "Units and the
  grid").
- **Movement snap.** With World axes the held object's position is
  rounded to the grid on each world axis. With Local axes the move since
  pickup is rounded along the object's own axes as they were at pickup.
- **Rotation snap.** The turn since pickup is rounded, so picking an
  object up never turns it (`Tool`, `initial_rotation`). With Local
  axes the right stick turns about the object's axes, with World about
  the world's.
- **Fine movement** scales flying, pushing and turning to a fifth.
  **Thrust** triples flying while held.
- **Manipulate.** With RT held the left stick's forward and back change
  the hold distance (`Tool`, `distance`, at `tool::PUSH_RATE`), from
  where the object shows: never past a nearer wall, nor nearer than its
  reach plus `tool::NEAR_GAP` (`Extent::near`). Its sideways axis rolls;
  the right stick yaws and pitches. A mouse wheel notch moves the object
  half a world unit, or a tenth in fine mode. Scrolling also works while
  flying and looking around.
- **Coordinates** is a screen opened from Properties: X, Y, Z, Yaw,
  Pitch and Roll, each with its value. A on a row opens the game's
  keyboard for a number. Left and right nudge the row by the snap in
  force, or by 0.01 world units and 1 degree with snap off; that is a
  shortcut, never the only way. The object moves as the values change.
  Closing the screen is the drop: one `Placement::Set` and one undo
  step, as a hold is. A number outside the map's bounds is refused by
  the validator's own rule, with its sentence as the HUD notice.
- **Reset orientation** (Properties) sets pitch and roll to zero and
  rounds yaw to the rotation snap.
- **Duplicate** in Properties, RT + X and C make the same copy. The copy
  keeps the source orientation, including any turn in the held preview,
  and starts at its own carry distance. The original stays where it was
  placed. A spawner, starting point, goal or teleporter requires a kit session.
- **The gizmo** draws the three axes of the basis in force at the held
  or aimed object ([forge-firefight-ui.md](forge-firefight-ui.md),
  "Markers in the world").

## The object menu

Press X with nothing aimed at. Pick a group, then an object. The AI tool
opens on **AI and objectives**.

**Recent** opens on the last pick and holds up to six distinct choices
for this session. It shows the current counts, leaves out choices the map
or game type no longer offers and follows saved prefabs by name. Each
group remembers its last recent pick.

The kit can append a larger palette or a block of flags to the
map. `forge_map::scenario_block` reads the active rows through the
scenario's address and count. Spare rows stay available for new entries.

Empty groups stay hidden. The monitor and Studio share group names,
order and tag labels in `forge::palette`. Objects with matching names
show the nearest distinct folder, then the full path if needed.

| Group | Lists | Made as | Slice |
|---|---|---|---|
| Weapons, Vehicles, Equipment | the map's item and vehicle tags | in a kit session a netgame equipment entry, which the game spawns and respawns (**E**, [forge.md](forge.md) 1.2), of one of the collections the map's own spawners name; otherwise a scenario placement made once | built (P2) |
| Scenery, Crates, Machines | the tags in the scenario's palettes (`forge::PaletteItem`) | a scenario placement | built |
| Teleporters | Sender, Receiver | netgame flags of the two teleporter types (kit session) | built (P2) |
| Spawns | Starting point, by team | a player starting location (kit session) | built (P2) |
| Goals | Hill, Territory and Siege site, those the session's game type reads | one centre flag and its default area | built (MK7, P2) |
| Structure | Block, Wall, Floor plate, Ramp, Wedge, Stairs, Cylinder, Arch and Barrier ([forge-blockout.md](forge-blockout.md), "In the monitor") | a crate placement with a definition | built (BO8; Barrier is BO12) |
| Natural | Boulder, Slab, Cliff, Terrain wedge and Spire, eight seeds each | the same | built (BO8) |
| Lights | the kit's lights | a generated kit tag | P6 |
| Prefabs | the player's saved prefabs whose every tag this map holds | the pieces as placements, their labels, and a group | built |
| My imports | the player's converted models | import slots | F12 |

- Each map object shows how many copies the variant has placed and how
  many more fit in both the session budget and the scenario block
  (`Session::budget_for`). For kit entries the remaining spare rows also
  limit the count.
- The budget is a count of objects, as Halo 3's is a counter (**C**).
  A cost per item is a design option of
  [forge-features.md](forge-features.md), "Objects".
- **Goal areas.** The Goals group lists the goals the session's game
  type reads (`Session::goals`): a Hill with King of the Hill, a
  Territory with Territories, and Siege site always. **Edit area** in
  Properties opens the draft circle, box, sphere or path
  editor on these goals, a flag return, a bomb goal and a siege goal
  ([gametype-markers.md](../../formats/game-markers/gametype-markers-drawing.md#forge)).
- **Kit sessions.** Spawns, teleporters and item entries are
  rows of scenario blocks that cannot grow in a loaded map. A game
  started from the lobby in Forge mode runs on the base map's empty draft
  materialised with the `forge_kit` recipe
  (`map_variant::pick_kit`, `lobby_mode::variant_hold`), whose spare rows
  make these Kit edits ([forge-design.md](forge-design.md), "The kit").
  `forge_map::open` reads the spare rows past each kit block's count
  (`forge::kit::room`) and gives the session the kit
  (`Session::with_kit`), which puts the `forge_kit` recipe in its
  document.
  - An add is one `Placement::Add` and one `World::kit_add`: the block's
    next spare row is written (a zeroed row with the add's fields, as the
    materialiser's new entry) and the block's count raised past it. A
    move or a field of an added row is `base_move` and `base_field` on
    it; a removal, or the undo of the add, is `World::kit_drop`, which
    writes the spare form back and lowers the count
    (`forge::session::entries::reconcile`, `agent::forge::base`).
  - An item spawner takes one of the collections the map's own spawners
    name (`Session::kit_items`, filed by `kit::item_group`: a vehicle
    collection under Vehicles, a path naming powerups or equipment under
    Equipment, any other under Weapons), for every game type.
  - A starting point is for a team of the Spawns picker. A teleporter
    sender takes the lowest channel no teleporter uses; a receiver takes
    the channel of the latest sender the session added that has no
    receiver, else a free one.
  - A block's room is its spare rows less the entries the document adds;
    the engine's count for the block (100 spawners) also binds. An add
    past either is refused with the block's name.
  - A map without the kit refuses the add as `forge_no_kit`: "This map
    has no kit, so it has no room for another ...". So does a document
    that adds these entries, loaded where there is no kit. A goal added
    where there is no kit stays in the document alone, as before; with
    the kit it takes a spare flag row.
  - A game with no map builder (`map_variant::install`) has no kit start:
    Forge runs on the map as it is.

## Studio palette

Open a Forge variant in Studio and choose a palette entry. Filter by
Weapons, Vehicles, Equipment, Scenery, Crates, Machines, Spawns, Goals,
Structure, Natural or Prefabs. **Structure** lists the starter sizes.
**Natural** uses the same five shapes and eight seeds per shape as the
monitor.

Search by label, name or tag path. **Refresh palette** reads
external changes to the library.

Click a surface in the map viewport or in the paired game's Forge view to
place the entry at the hit position. Ctrl-click or Command-click to keep
placing the same entry. Press Escape to cancel. A click into empty space
leaves the document alone.

Ctrl-click or Command-click object rows to extend the selection. The first
object is the pivot for **Save selection as prefab**.
Studio writes the relative poses to `<data>/forge/prefabs/*.h2prefab`.

Placing a prefab puts its pivot at the hit and adds its parts in one
document undo step. With the own game running in Forge, Studio sends
the whole placement in one `forge.propose` request. Document undo applies
to Studio's copy. See the [Studio calls](../../apps/studio/agent-api/agent-api-workspace.md#forge-variants-and-items).

## Properties

X on the thing aimed at or held. One list page whose rows come from its
doc's `props:` block by kind (`forge_screens::props::rows`,
[forge-map-variants-ui.md](forge-map-variants-ui.md), "The Properties
page"), so a slice adds rows and no screen. A value row
opens a picker; an action row acts and closes.

| Kind | Row | Writes | Class | Slice |
|---|---|---|---|---|
| any object | Coordinates... | position and rotation, `Placement::Set` | Live | P1 |
| any object | Reset orientation, Duplicate | as above; `Placement::Add` | Live | P1 |
| item entry | Respawn time | the entry's respawn time (`+0x0e`, **E**, [scenario-editor.md](../../tools/scenario-edit/scenario-editor.md) section 2) | Live, from the next spawn | built (P3) |
| item entry | Return time | the entry's abandon limit (`+0x10`, **E**, [scenario-editor.md](../../tools/scenario-edit/scenario-editor.md) section 2), typed as the engine counts it | Live | built (P3) |
| item entry | Game types | the entry's four game-type slots | Live, from the next spawn | built (P3) |
| item entry | Place at start | the document's `place_at_start` property: Yes, No; No holds the item back until its respawn time after each round reset (`World::place_at_start`, [forge-map-variants.md](forge-map-variants.md), "Properties without a retail field") | Live, from the next round | built (D5) |
| item entry whose collection holds a weapon | Spare clips | the document's `spare_clips` property; the game fills each weapon the entry makes, and the one it has out (`World::spare_clips`, [forge-map-variants.md](forge-map-variants.md), "Properties without a retail field") | Live, from the next spawn; a built variant's match from the Forge record | built (D5) |
| spawn | Weight | the document's `weight` property: Low, Normal, High; the game adds its bias to the spawn chooser's weight for the location (`World::spawn_weight`, [forge-map-variants.md](forge-map-variants.md), "Properties without a retail field") | Live, from the next spawn; a built variant's match from the Forge record | built (D5) |
| goal, spawn | Team | the flag's or location's team | built | P2 |
| goal | Role | the netgame flag's type | built | P2 |
| goal | Order | the flag's identifier, for hills and territories | built | P2 |
| teleporter | Channel | the flag's identifier, through a link (`forge_doc::Forge::Link`); a teleporter the session added has its channel from the add, and a link to it writes the channel to its kit row | Kit; built for the map's own flags and the session's | F6, P2 |
| scenery, crate, machine | Physics: Normal, Fixed | **S**: no placement field that pins a physical object is known | | after a probe |
| netgame flag | Show in play: On, Off | whether players see the flag's marker in a match: `EntryOp::Show`, a flag the document added on and a map's own flag off until set ([gametype-marker-forms.md](../../formats/game-markers/gametype-marker-forms.md), "When a form shows") | none: document data | built |
| any thing | Label, Label number, Clear label | a label and number in the document ([rules-engine.md](../../formats/rules/rules-engine.md#forge-labels)): `Forge::Label` | none: scripts read it | built |
| object the session placed | Save as prefab | `<data>/forge/prefabs/<name>.h2prefab` | none | built |
| any object | Select, Group selection | tool state; the group op | none | built |
| group member | Group, Lock group, Pivot, Ungroup | `Forge::GroupLock`, `Forge::Ungroup`, `Forge::Group` | none | built |
| light | Colour, Size, Brightness | fields of the light's generated tag | Live | P6 |

- **In a match.** A built variant carries the three properties the game
  acts on in its Forge record
  ([forge-map-variants.md](forge-map-variants.md), "The Forge record"),
  so a match with no session plays them as the session did.
- **The map's own entries.** Every row applies to an entry the base
  map has as it does to one the session added, through ops that name
  the entry by identity
  ([forge-map-variants.md](forge-map-variants.md), "The ops"). The rows
  by kind, with Game types, Spare clips, Weight, Place at start and Restore original,
  and the doc the page is built from, are in
  [forge-map-variants-ui.md](forge-map-variants-ui.md), "The Properties
  page"; where the two tables differ on a row that is not built, that
  page is the design.
- **Role and Label are Reach's labels, split in two.** A part in a
  retail game type is the netgame flag's type and team, which the
  retail engines already read. A part in a scripted game type is the
  document's label, which costs no scenario bytes.
- **Physics.** Forge never tests a drop against collision, so an object
  that does not simulate (scenery, a machine) already stays where it is
  put and may intersect anything: Reach's Fixed and Phased at once
  (**C**). The row matters only for kinds that do simulate.
- The built page has Coordinates... and Heading for any object, Team for
  starting points and goals, Role and Order for goals, and Respawn time,
  Return time, Game types, Team, Spare clips and Place at start (the document's properties) for item spawners, and Weight for starting points. Heading is Coordinates' Yaw; the rotation step is the
  Rotation snap setting, on Tool settings (`sheet::SETTINGS`). Team, Spare clips, Weight, Place at start, Role
  and Order open pickers; Respawn time and Return time open the game's
  keyboard. The keyboard sends the `return time` property to
  `Session::set_field`, which writes `abandon limit`. A spawner whose
  block has no abandon limit shows no Return time row.

## Selection, groups and prefabs

- **Select.** Properties of a thing has **Select**, which adds it to the
  selection (and **Deselect** takes it out), and, with two or more
  selected, **Group selection**. B with nothing held clears the
  selection. The selection is tool state: it never reaches the document,
  the log or the sim. A thing leaves the selection when it disappears or
  joins a group. In the Objects tool with empty hands, a tap of A picks
  up on release and a hold toggles selection of the free thing under the
  reticle. Drops and placements act on press.
- **Group.** **Group selection** makes a Forge-family op with a name
  ("Group 1", the first free) and the members' endpoints
  (`Session::group`). A on a member picks the group up, and a drop, a
  typed Coordinates frame or a heading moves every member in one undo
  step (`Session::move_thing`): the group turns rigidly about its centre,
  the mean of its members, or about its first member when the op says so,
  by the yaw the held member turns. Pitch and roll are the held member's
  alone. In a local session **Pivot** opens a picker for **Centre** or
  **First member**. Changing it replaces the group op in one undo step
  and keeps the name, member order and lock. In a shared session the
  group op sets the pivot when it creates the group. **Ungroup** ends
  the op. **Lock group** hides the group from the monitor's aim. An object
  is in one group, and a group has 2 to 256 members. Deleting a member leaves the others grouped, in the same
  undo step, and ends the group when one is left. The tool shows only the
  held member's ghost; the others move on the drop.
- **Label.** The **Label** row opens the game's keyboard on the label's
  text, which the session lowercases and checks as `forge_doc::Label`
  does (1 to 32 bytes of letters, digits, `_`, `-` and `.`); **Label
  number** types the number, empty taking it off; **Clear label** takes
  the label off. Each is one `Forge::Label` op (`Session::set_label`),
  and a thing has one label, so a later set replaces it. A label is
  document data with no scenario bytes. Deleting or removing a labelled
  thing clears its label in the same undo step, as it ends its links
  and its place in a group. The ground labels belong to the AI and
  objectives page: they are neither set nor replaced here. A script's
  declared labels are not offered as a picker, since a session does not
  know its script; the player types the name.
- **Prefab.** **Save as prefab** (an object the session placed) takes
  the object's group, else the selection when it holds the object with
  another, else the object alone, and asks for a name on the keyboard.
  It writes `<data>/forge/prefabs/<name>.h2prefab` (`forge_doc::Prefab`):
  canonical JSON of each piece's block, tag key, label, and position and
  rotation from the pivot, the first piece, as if the pivot faced yaw 0,
  read back with a bounded reader (128 KiB, 256 pieces). It holds nothing
  a document could not, and a name is 1 to 64 letters, digits, dashes and
  underscores. A name already saved is replaced and the notice says so. A
  map's own entries are not saved, since they name no tag of their own.
  Two or more pieces place as a group. A file that does not read, is not
  a regular file or holds another name than its own is named in a notice
  and left out.
- **Placing a prefab.** The object menu's **Prefabs** row lists the
  prefabs whose every tag this map's palette holds, each with its
  object count; choosing one places it with its pivot 3 world units in
  front of the monitor, facing as the monitor does
  (`Session::place_prefab`). It is one undo step: an add for each piece,
  a label for each piece that has one, and the group, whose pivot is the
  first piece. A prefab naming a tag the map lacks, or more objects than
  the budget has left, is refused by name (`Session::prefab_fits`) and
  nothing is placed or substituted.
- The browser (**Placed objects**, the row of the Forge menu's Objects tab)
  opens a picker over every object placed, named as the object menu names
  it and numbered when the map has more than one ("Beacon 2", in the
  order placed), listed by the object menu's groups and then by name.
  Each row's line says its group and position. A on a row flies the
  monitor to it: it stands 5 world units off, on the side it was on, and
  faces the object (`Camera::toward`), so the aim finds it. With nothing
  placed the row is a fact. The browser lists the groups first, each
  with its object count and lock; A on one flies to its centre, standing
  back by its spread. The monitor's view changes only: nothing reaches the
  document, the log or the sim.

## Starting in Forge

A game reaches Forge from a lobby's Mode row, or from the level boot,
which has no lobby and so is a Forge session on a local multiplayer map
([forge-firefight-ui.md](forge-firefight-ui.md#the-lobbies)). A tool
asks for it by name:

```text
h2 play <disc> --level ascension --editor --forge [--map-variant castle.h2mapvariant]
```

| Flag | Does | Refused when |
|---|---|---|
| `--forge` | sets the lobby's mode to Forge before the level boots (`play_cmd/editor.rs`, `start_in_forge`) | without `--editor`; a campaign level; `H2_FEATURES=-forge` |
| `--map-variant FILE` | reads the `.h2mapvariant` at start-up (`forge_glue::request_draft_file`); the session loads it as it opens, as it loads the lobby's Forge Map row (`Editor::load_draft_doc`) | without `--forge`; a file that is not a map variant; a variant of another map than `--level` |

A variant made on another build of the map is refused by the session's
load (`Session::load_variant` needs the session's base): the session
opens with no variant and says why in its notice strip. Studio starts its
own game this way ([game-view.md](../../apps/studio/game-view.md#forge-in-the-own-game)).

## Interfaces

- **`forge::tool`**: `Tool`, `Action`, `Input`, `Command`. The settings
  are `movement_step`, `rotation_step` and `axes`; `HoldThing` carries a
  frame without an op, `MoveThing` drops it, and `SetField` writes a
  decoded property.
- **Agent API**: `forge.status` adds `movement_snap`, `rotation_snap` and
  `axes` beside `fine`, the selection and the tool
  ([agent-api.md](../agent/agent-api.md), "Local Forge session"). No new
  method: input and state already carry them.
- **Document**: a document with a group op is format 4
  (`forge_doc::FORMAT_GROUPS`), since the format is one number and an
  older build refuses a newer document whole (`validate.rs`); one with no
  group op keeps its number. A prefab is a file with its own number
  (`forge_doc::PREFAB_FORMAT`, 1), and a placed prefab is the ordinary add,
  label and group ops, so a document that holds one needs no number of
  its own.
- **Agent API**: `forge.status` has `groups` (`{id, name, locked, pivot,
  members}`) and `selection`; a group is made, ended or locked through
  `forge.propose` with a `Forge::Group`, `Ungroup` or `GroupLock` op
  ([agent-api.md](../agent/agent-api.md), "Local Forge session").
- **Agent API**: `forge.status` has `labels` (`{thing, text, number}`) and
  `prefabs` (`{name, pieces, grouped, fits, reason}`, `reason` the sentence
  that refuses it on this map). A label is set or cleared through
  `forge.propose` with a `Forge::Label` op, and a prefab's pieces are
  placed through it with their own ops; the prefab file is the player's
  and no method reads or writes it.
- **`forge::Session`**: `label_of`, `labels`, `set_label`,
  `capture_prefab`, `save_prefab`, `prefab_fits` and `place_prefab`;
  `forge::load_prefabs` lists the files.

## Rules and limits

- A setting, a selection, a gizmo and a held object's frame before the
  drop never reach the document, the log or the sim.
- A choice opens a picker and a number opens the keyboard. A sideways
  step is only ever a shortcut.
- A property row exists only where its field is decoded and its write
  is proven. A row whose field is **S** is not shown.
- A prefab or group names tags by key. It is refused by name on a map
  that lacks one; nothing is substituted.
- Every action has one binding in `BINDINGS` and is reachable from the
  agent API by name.

## Evidence

- **Code** What is built: `tool.rs` (`Action`, `Tool`, the movement and
  rotation steps, world or local axes, the pickup offset and the push),
  `session.rs` (place, move, hold, property sets, delete, link, undo,
  redo, save, load), `forge_screens/sheet.rs` (Coordinates and the
  property tables), `forge_controls.rs` (the gate and `sample`),
  `forge_controls/bindings.rs` (the table).
- **Test** `tool_tests.rs`, `link_tests.rs`, `props_tests.rs` and
  `tests.rs` in `crates/extensions/forge/src`; `every_action_has_one_binding`,
  `the_gate_follows_halo_3s_buttons`, `the_controls_page_lists_the_bindings_table`
  and the Coordinates, nudge and property tests in
  `crates/extensions/game-forge/src/forge_screens` and `forge_glue/editing`.
  Labels and prefabs: `prefab_tests.rs` in `crates/extensions/forge/src`,
  `tests/prefab.rs` in `crates/formats/forge-doc/src`, and the label and
  prefab tests of `forge_screens/props_tests.rs` and `forge_glue/editing/tests.rs`.
- **E** The netgame equipment entry and its spawner: [forge.md](forge.md)
  1.2 and [scenario-editor.md](../../tools/scenario-edit/scenario-editor.md) section 2.
- **C** Every statement about Halo 3, Reach and Infinite:
  [notes/forge-prior-art.md](notes/forge-prior-art.md), which also marks
  what no fetched source confirms.
- **Design** The D-pad and stick-click bindings, the snap ladders, the
  split of Reach's labels, the prefab file.

## Not verified

- That a netgame equipment entry added in a kit's spare rows spawns in
  the round it is added, or only from the next.
- The game-type bytes and respawn modes of a netgame equipment entry.
- Which netgame flag types each retail engine reads, and that a flag
  added in a kit row is read without a new round.
- Any placement field or entry that holds a physical object still.
- How many dynamic lights the engine draws in a frame, and whether a
  generated light tag on a kit piece lights the level.
- That moving a group as a batch of object moves in one tick shows no
  tearing between members.
- That the left stick's click and both triggers reach the pad gate on
  every pad the host supports.

## Related

- [forge-design.md](forge-design.md): the document, the log, the kit, the slices.
- [forge-firefight-ui.md](forge-firefight-ui.md): how each screen and HUD piece is drawn.
- [forge-features.md](forge-features.md): each feature's mechanism.
- [forge-map-variants.md](forge-map-variants.md),
  [forge-map-variants-ui.md](forge-map-variants-ui.md): editing the
  map's own placements, map variants, and the readout, marks and
  screens for them.
- [forge.md](forge.md): what retail Halo 2 has.
- [notes/forge-prior-art.md](notes/forge-prior-art.md): the retail Forges, with sources.
- [rules-engine.md](../../formats/rules/rules-engine.md): labels and the graph's IR.
