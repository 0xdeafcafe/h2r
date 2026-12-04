# The frame: Content, Chain, Bench

Status: built. The window is one fixed frame: the global bar, the chain row, Here (the level's World, or the Repository's tag tree) and the Bench either side of one divider, and the Drawer. The chain, the chip, the peek, the edit strip, `chain.*`, `node.peek`, the Links column, the Library, the Live lens, the Timeline, scoped patches, the World's Game or Draft source and the Engine bench work as below. Not built: the Forge variant as a Bench lens (it is still an editor of its own, drawn in the Bench).
Code: `crates/apps/studio/src/app/frame.rs`, `app/frame/sync.rs`, `app/places.rs`, `api/chain.rs`, `api/nodes.rs` (`node.peek`), `api/bench.rs`, `app/world.rs`, `api/world.rs`, `play/engine.rs`, `ui/frame.rs`, `ui/frame/stage_lens.rs`, `ui/library.rs`, `ui/tag_tree.rs`, `app/graph.rs`, `ui/engine.rs`, `ui/bench.rs`, `ui/chain_row.rs`, `ui/bar.rs`, `ui/controls.rs`, `ui/outliner.rs`, `app/shortcuts.rs`.
Tests: `app::graph::tests` (`a_tag_in_three_maps_is_one_row_with_two_variants`, `files_that_are_one_asset_are_one_variant`), `api::tests::nodes_tests` (the Library and the graph list a tag once with its variants), `app::frame::tests`, `api::tests::chain_tests`, `api::tests::bench_tests`, `app::bench_stage::tests`, `api::bench_compare::tests`, `api::preview::tests` (the stage switch), `api::tests::world_tests` (the drag included), `app::world::tests`, `play::engine::tests`, `ui::tag_tree::tests` (the path split, the folder counts), `headless::frame_shots` (each screen below drawn to a PNG in `<temp>/studio-frame-shots/`, each checked against "Controls"; `the_repository_is_a_tree_with_the_tags_fields_and_links` draws the three columns, `the_levels_picker_is_grouped_and_keys_maps_by_game` the chain chip), `headless::gate::ui_gate_every_control_looks_like_its_kind_and_no_two_share_a_name`, `ui::controls::tests`, `ui::outliner::tests`, `headless::tests::the_library_lists_the_tree_and_a_click_hops_to_a_row` (the search opens the folders of its hit), `headless::tests::the_map_grid_opens_a_named_map` (a picked level's scenario is the tree's selection).
Switch: none.

One window shape for every asset: a global bar, **Here** (the level you
stand in, or the Repository), the **Chain** of hops from Here outward, the
**Bench** (the editor of the chain's last link) and the **Drawer**. A hop
adds a link; nothing closes.

The words, one each across the window and the guide:

| Word | Means |
|---|---|
| Content | everything the Repository holds: the tags of every map |
| Package | a set of edits or new content that goes in a map pack (the write target) |
| Tag | one file of the tree, by path and type |
| Scenario | a level's `scnr` tag, the root of the level |
| Resources | cache data that no tag owns |

| Part | Scope | State |
|---|---|---|
| Global bar | global | **Go to…** (the command bar, Cmd+K), **Writes to ▾** (the write target and the package stack), the changes that wait on a reload and the game pill; `chain.get` `global` names the write target, the waiting count and the game. Nothing on it is needed to start editing a level |
| Chain | your path | one chip, the open scenario's name (**Content** when none is open) with ▾, which is the level picker; then the links opened after it (`ui/chain_row.rs`); navigation only |
| Here | the level, or the Repository | the World with the Outline; on the Repository, the tag tree (see "Content") |
| Bench | one asset | the editor of the chain's link in front: a header (type, name, reach, origin, the edit strip, the lenses), the body, the Links column when there is room |
| Drawer | global | Library, Patches, Problems, Generate, Console |

## The window

```
+---------------------------------------------------------------+
| File Edit View Help                                           |
| Go to… | Writes to scratch ▾             • game ▾  > || Edit |
| example ▾ > [P] scenery #0 > [T] blaster                       |
+-------------------------+---+---------------------------------+
| Game Draft  tools       | | | [T] TAG DATA blaster   reach    |
| World                   | | | EDITS GO TO ...                 |
|                         | | | New from this  Bring into       |
|                         | | | Fields VR poses Bytes Live ...  |
+-------------------------+ | +----------------------+----------+
| OUTLINE                 | | | body                 | LINKS    |
+-------------------------+---+----------------------+----------+
| (the open drawer tab)                                         |
| Library  All patches (0)  Problems (0)  Generate  Console     |
+---------------------------------------------------------------+
```

Every part is a window pinned to its rectangle (`ui::frame::regions`,
`frame::pinned`): nothing docks, moves or saves a layout. Here takes 75,
50 or 20 % of the width (`Split`); a click on the divider or ` steps it, a
drag stops at the nearest. At 75 % the Outline sits beside the World,
narrower under it.

| Bench shows | When |
|---|---|
| the link's editor | the chain has a link in front (`bench_of`) |
| an editor with no address yet (variants, playlists, screens, HUD, textures, voice, Forge, a source asset, a package) | it is the document in front; the chain goes back to Here (`sync::off_chain`) |
| the level's lenses (Playtest, Cinematics, Scripts, Live) | at Here on a level |
| a bench of [benches.md](benches.md) (design) | its destination's link is in front |
| how to fill it | nothing open |

With no store, no source and no map, the first start (`workspace::first_start`)
fills Here and the Bench until a tool or a link asks for the Bench.

The chain and the app stay in step (`App::sync_bench`, once a frame): one
placement picked in Here is a hop to `place:` from Here; clearing the pick
takes a placement's bench back to Here; a tag link shows the open level's
copy, else the first map in reach, read only.

`chain.layout {here?: 75|50|20, drawer?: "library"|"patches"|"problems"|"generate"|"console"|""}`
sets the divider and the drawer; `chain.get` answers them as `layout`.

## Controls

Every control of a bar, a header, a strip or the drawer row is one of
these kinds, drawn by its helper in `ui/controls.rs`. One kind has one look
and one meaning; nothing else on those rows is clickable.

| Kind | Looks like | Means | Helper |
|---|---|---|---|
| Navigation tab, segmented control | no frame; the selected one filled and underlined | go to a place, pick a view | `tab`, `segmented` (a chain link: `tab_coloured`, its type's colour) |
| Action | a framed button with a verb, no mark | do it now | `action` |
| Menu, dropdown | ends in **▾** | opens a list | `menu` (a status pill that opens a list: `menu_pill`) |
| Picker | ends in **…** | opens a dialog; never `< x >` arrow rows | `picker` |
| Status read-out | text, no frame; not clickable. One that opens something is a menu | says a state | `readout` |
| Toggle | a checkbox or a switch | on or off | `toggle`, `switch` |
| Tool | an icon, its name in the tooltip; filled when on; a corner mark when it opens a list | the World's tool strip only | `tool` |

| Rule | |
|---|---|
| One lens | a segmented control of one option is not drawn (`controls::segmented`): a lone lens is no tab bar |
| Off actions | an action that cannot be done now is greyed with its reason in a one-line tooltip (`controls::action_off`), as the Outline's **Duplicate** and **Delete** with nothing picked |
| Say it once | a header names each fact once: the kind after an id only when it differs from it, and a level's own node says `this level` without its origin `level` (`place_facts`) |
| World text | text the World's overlay draws (gauge labels, the block-out hint) overlaps no other and stays inside the picture: gauge labels stack with a leader line, the hint sits over the readout line, cut with `controls::fit_text` and whole in its tooltip |
| Off options | a segmented option that cannot be picked is greyed and says why in a one-line tooltip (`segmented_off`, `Some(reason)` per option); a click on it picks nothing. The stage strips (Draft, Game, Diff) turn Game and Diff off while no game is paired |
| Names | no two controls on screen share a name (the text without its mark or count, any case): the drawer's **All patches** is not the Bench's **Patches** lens |
| Actions | never in the middle of a navigation row: a row of tabs holds tabs only |
| Global bar | left: **Go to…**, **Writes to ▾**, then the reload read-out and **Reload map**; right: the game pill (a menu: pair, the Engine bench, the patches that wait), the transport actions and the **Aim** and **Edit** switches |
| Chain row | navigation only: the one chip (a menu: the open scenario's name, or **Content**), then the links opened after it (tabs). The edit strip is the Bench header's |
| Bench header | line 1 and 2 read-outs (type, name, reach and origin when the Index knows them; where edits go; the level is `LEVEL <map>`, named as Here names it), then, for a tag (never a level's scenario), the actions (**New from this**, **Bring into**), then the lenses as one segmented control on a line of their own |
| Drawer row | its tabs, then the status read-out at the right |
| Chips | a chip in a list says only what the row's place does not: inside a group of one type there is no type chip (`controls::row_chip`, `check_chips`). The Outline, the Library with a Type chosen and command-bar results of one kind leave it out |
| Folded rows | one tag placed many times is one Outline row, `frag_grenade ×8` (`outliner::folds`); it opens to the numbered placements, and a click on it selects them all |

The UI gate (`headless::gate`, every fixture and workspace) and each frame
shot run `controls::check` and `controls::check_chips`: a labelled widget
of the global bar, the chain row, the Bench header or the drawer row drawn
without a kind, a control whose look is not its kind's (a ▾ off a menu, a
… off a picker, ASCII `...`, `< x >`), two controls with one name, or a
chip equal to its group's type fails them.
The gate also fails World overlay text that overlaps other text or runs off
the picture (`controls::check_overlay`), and a kind listed with nothing in
it (`  (0)`) while **Show empty kinds** is off (`controls::check_empty_kinds`).
It fails a duplicate ID too: Dear ImGui's count of items sharing the hovered
item's ID (`Headless::id_conflicts`, `controls::check_id_conflicts`). Players
run with `io.ConfigDebugHighlightIdConflicts` off, so the gate is the check.
A map's ID is its game and name (`here-h1-beavercreek`), as two games share names.

The chain's chip (`ui/chain_row.rs`) is the level picker. It names the open scenario, or **Content** when no level is open, and its menu lists **Content**, then every level.

It groups the levels under Halo 2
campaign (in play order), Halo 2 multiplayer, Halo 1 campaign, Halo 1
multiplayer and Shared / UI, the title as the text and the file name dimmed. It
is 420 points wide and as tall as its rows need, up to 80 % of the window, then
scrolls. The level's scenario is the chip itself, so the row does not repeat it as a link; a click on the open level in the menu goes back to its scenario. Picking a level opens it, and the scenario, the root of the level, is the tag the tree selects.

## Opening a level

Opening a level is the way in to editing it (`App::open_level`,
`app/frame/sync.rs`): Here is the whole map, the camera framed on the
level's structure bounds (the trimmed placements when it has none) from above at an angle (`Session::frame_all`, the moment the level is open, before its scenario is known), and the
chain's first link is the level's scenario (`scnr`) on the Bench. Its
**Scenario** lens says what the Outline does not: spawns and objectives
in a line, the scripts and cinematics counts, the level's size and its
BSPs, each row opening its thing (the Outline lists every placement by
kind, and hides the kinds with none, Volumes and AI and objectives included, behind **Show empty kinds**); **Scripts** and **Cinematics** are its
next lenses, then the tag's own. A click on anything in the picture or the
Outline is a hop from the scenario; clearing the pick, or Back, returns to
it.

The empty states say what each part is for, one line each: Here: the map.
Bench: what you opened. Content: every tag.

## Content

The Repository's tag tree (`ui/library.rs`, the tree in `ui/tag_tree.rs`): every
tag of every map, by path, as a file tree. The unit is the tag path: a tag that
14 maps hold is one tag. A path splits on `\` and `/` into folders
(`scenarios > multi > lockout > lockout`), each folder with the count of the
tags under it, each tag with its type as a dim suffix (not when a Type is
chosen: every row is of it).

Only the open folders' rows are listed, and a list
clipper draws the ones on view, so 24 000 tags cost a screenful. A click opens
or closes a folder.

The rows are the Index's (`api::bench::library_tags`, the
filters of `library.list`).

The search narrows the tree and opens the folders of its hits (up to 1 500
hits; a wider search leaves the folders to you). The Type and Origin filters
stay. The tree follows the chain: the tag in front of it is the one selected,
its folders open and scrolled to (`LibraryUi::follow`, once a frame). A level's
scenario is therefore selected the moment its level is picked.

On the Repository (no level open) Here is three columns, the tree at 28 % of
the width (260 to 440 points) and the Bench beside it:

```text
+--------------------+---------------------------+------------------+
| CONTENT            | [T] TAG DATA blaster      | LINKS            |
| Search the path    | Fields  Bytes  Live       | in maps  1       |
| objects         1  +---------------------------+ [L] example      |
|  v test         1  | the tag's fields          | uses  ...        |
|     blaster weap   | (the Fields lens)         | used by  ...     |
| scenarios       1  |                           |                  |
+--------------------+---------------------------+------------------+
```

A click on a tag is a hop to it from nothing (the chain restarts at it; the
Fields lens for a tag, the Fields lens too for a typed tag whose own lens is a
preview). The middle column is the Bench's body, the right column the Links
column (what it references, what references it, the maps that hold it), each
item a click that selects that tag in the tree. A render, a model or a sound
preview is a lens of the Bench, where it is today, and not a column. Nothing
selected shows one line in the middle. In the Drawer the tree is one column: a
click selects, Enter or a double-click opens the tag from Here, and a level
open keeps its World.

A tag that maps hold in different contents is one tag with variants; a variant
is one asset of the store's catalogue, so files that differ only in what ties
them to their map are one variant (`app/graph.rs`, `Index::copies`); without a
current catalogue it is one file. Browsing by type is the Type filter. It is
Here on the Repository and the Drawer's first tab (**Library**, Cmd+L).

A tag's data lives in its Bench: the Fields lens (the header with its path, the
export and import bar, the fields and a **Resources** list), the Bytes lens (the
selected row's details, its element's bytes and the **Data and resources**
fold with each data and raw resource's size) and, in the inspector, the
**About this tag** fold (map, path, size, **Uses** and **Used by**). There is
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
sound's Mouth lens and a level's Light lens are designed in
[benches.md](benches.md), with the groups each takes. What every one of them
stands on is built: the registry above, the stage's Draft, Game and Diff
switch (`bench.stage`, `bench.compare`, `app::bench_stage`) and the reloads
of the game's host sources (`ui.reload`, `hud.kit.reload`).

## The chip

One line for any reference: `[B] crate_diffuse > Pixels  23 maps  disc  changed by: none`.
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
| hop (`chain.open`) | adds a link after the cursor and drops the links past it; the same address as the bench updates its lens and selection |
| back (`chain.back`) | the cursor to the link before, or to `to`; no link closes |
| forward (`chain.forward`) | the cursor one link on, until a hop drops what lay ahead |
| a click on a link | the cursor to that link |

## Peek and edit strip

`node.peek` reads what a click would open without moving the chain: type,
path, destination, reach and variants, whether the open level holds the node
(`here`), who changes it, the actions (`place` only for placeable groups),
and the edit strip. A hover on a chain link shows the same card
(`peek_text`).

The edit strip's scope is unmistakable (`Scope`): a tag reached from an open
level edits that level only (`This level: lockout  1 of 23`), and the row
draws it in the warning colour; a tag reached from the repository edits
every map that has it. A hop from a level-scoped bench stays level-scoped;
`scope: repository` on `chain.open` overrides. With no package chosen the
strip names `scratch`.

## Keys

| Key | Does (`shortcuts::TABLE`, everywhere) |
|---|---|
| Space | peek: the card of the chip the mouse is over (the bench in front's when none is); Space again or Esc closes it. The chain does not move |
| Cmd+[ , Cmd+] | back and forward along the chain (`Chain::back`, `Chain::forward`); nothing closes |

The chain row's links are the chips Space reaches today (`Frame::hovered`).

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
it lacks; neither acts yet. The edit strip of a tag offers **New from this** and
**Bring into** (`ui/bring.rs`): a path or a donor map, **Count**, which lists
the closure each map would get and what blocks it, and **Write**, offered only
when nothing blocks it (`tag.new_from`, `tag.take`). The Live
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
every map that has the tag; one made from a level, to that level, drawn in
the warning colour. The Patches window (`ui/patches.rs`) lists the write
target's patches with an on box, the op, the effect, the count over the
maps, a maps picker that shows the counts of each scope before one is
chosen, and Revert. The patch model is in
[tag-workspace.md](../../tools/workspace/tag-workspace.md#patches).

## The package stack

The global bar (`ui/package_bar.rs`) carries the package part of the frame:

| Control | Does |
|---|---|
| **Writes to `<package>` ▾** | names the package every edit is written to. With none chosen it is the local package `scratch`, made on the first write; nothing asks first. The menu lists the local packages, `scratch (default)`, **New package…** and **Package stack: n of m on** (the menu is as wide as its longest row), which opens the Packages bench (`[K]`) |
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

World draws the level Here from one of two sources (`app::world::Source`):
the paired game's own frames, or Studio's Draft render. The choice is
`asked` and defaults to Game; what is drawn follows from where the game is
(`shown`).

| Asked | Game | Drawn | Says |
|---|---|---|---|
| Game | on the level Here | Game | |
| Game | none paired | Draft | `No game is paired` |
| Game | on another level | Draft | `Game is on <map>`; **Bring the game here** is offered only when Studio started the game (`rights.stop`) |
| Draft | any | Draft | |

The **Game** and **Draft** segmented control at the head of the World window
(`PlayUi::level_view_switch`, `ui/play.rs`) and `world.source` set it; `world.get` reads it with `why`, `bring` and the
game's map.

A gizmo drag of a placement ends in `App::world_drag_ended`, which makes the
same `world.move` call (the viewport's Translate gizmo, on the Draft or on the
game's picture). A gizmo move of a placement writes the same patch the edit strip does:
`world.move {address, to}` sets `<list>[<index>].position` of the level's
scenario over that level only, through `patches.add`, in the write target
(else `scratch`). The same placement moved again updates its patch; a
placement of another level is refused. The Draft and the Game source take
the same gizmo, so both write this patch.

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
