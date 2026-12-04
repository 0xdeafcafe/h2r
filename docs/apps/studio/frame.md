# The frame: Here, Chain, Bench

Status: built. The window is one fixed frame: the global bar, the chain row, Here and the Bench either side of one divider, and the Drawer. The chain, the chip, the peek, the edit strip, `chain.*`, `node.peek`, the Links column, the Library, the Live lens, the Timeline, scoped patches, the World's Game or Draft source and the Engine bench work as below. Not built: the Forge variant as a Bench lens (it is still an editor of its own, drawn in the Bench).
Code: `crates/apps/studio/src/app/frame.rs`, `app/frame/sync.rs`, `app/places.rs`, `api/chain.rs`, `api/nodes.rs` (`node.peek`), `api/bench.rs`, `app/world.rs`, `api/world.rs`, `play/engine.rs`, `ui/frame.rs`, `ui/library.rs`, `app/graph.rs`, `ui/engine.rs`, `ui/bench.rs`, `ui/chain_row.rs`, `ui/bar.rs`, `app/shortcuts.rs`.
Tests: `app::graph::tests` (`a_tag_in_three_maps_is_one_row_with_two_variants`, `files_that_are_one_asset_are_one_variant`), `api::tests::nodes_tests` (the Library and the graph list a tag once with its variants), `app::frame::tests`, `api::tests::chain_tests`, `api::tests::bench_tests`, `app::bench_stage::tests`, `api::bench_compare::tests`, `api::preview::tests` (the stage switch), `api::tests::world_tests` (the drag included), `app::world::tests`, `play::engine::tests`, `headless::frame_shots` (each screen below drawn to a PNG in `<temp>/studio-frame-shots/`), `headless::tests::the_library_lists_the_tree_and_a_double_click_hops_to_a_row`.
Switch: none.

One window shape for every asset: a global bar, **Here** (the level you
stand in, or the repository), the **Chain** of hops from Here outward, the
**Bench** (the editor of the chain's last link) and the **Drawer**. A hop
adds a link; nothing closes.

| Part | Scope | State |
|---|---|---|
| Global bar | global | **Studio** (the palette, Cmd+K), **Packages**, **Writes to**, the changes that wait on a reload and the game pill; `chain.get` `global` names the write target, the waiting count and the game |
| Chain | your path | **Here** and its level menu, then the links (`ui/chain_row.rs`) |
| Here | the level, or the repository | the World with the Outline; on the Repository, the Library |
| Bench | one asset | the editor of the chain's link in front: a header (type, name, reach, origin, the edit strip, the lenses), the body, the Links column when there is room |
| Drawer | global | Library, Patches, Problems, Generate, Console |

## The window

```
+---------------------------------------------------------------+
| File Edit View Help                                           |
| Studio Cmd+K | PACKAGES 11/11 on | WRITES TO scratch   game > |
| HERE example v  > [P] scenery #0 > [T] blaster   EDITS GO TO  |
+-------------------------+---+---------------------------------+
| World                   | | | [T] TAG DATA blaster   reach    |
|                         | | | EDITS GO TO ...                 |
|                         | | | Fields Bytes Live Patches       |
+-------------------------+ | +----------------------+----------+
| OUTLINE                 | | | body                 | LINKS    |
+-------------------------+---+----------------------+----------+
| (the open drawer tab)                                         |
| Library | Patches (0) | Problems (0) | Generate | Console     |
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

## Library

Every tag of the repository as one list, with no roots (`ui/library.rs`, rows
from `library.list`). The unit is the tag path: a tag that 14 maps hold is
one row, not 14. A row carries type, name, the bench it opens in, how many
maps hold it ("14 maps"), origin and who changes it. Where the maps hold
different contents of the path the row says "3 maps, 2 variants", and the
selected row lists its variants beneath it (variant A, B, ...), each with
the maps that share it (`copies`: `label`, `hash`, `count`, `maps`).

A variant is one asset of the store's catalogue, so files that differ only in
what ties them to their map are one variant (`app/graph.rs`, `Index::copies`);
without a current catalogue it is one file. A search box and the Type and
Origin filters narrow it; browsing by type is the Type filter. Enter or a
double-click opens a row from Here in the all-maps scope (a tag opened from
a level is that map's copy). It is Here on the Repository and the Drawer's
first tab (Cmd+L).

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
| Library | every tag path once, with reach (maps, variants and the maps per variant) and origin | `library.list` |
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
| **Writes to `<package>`** | names the package every edit is written to. With none chosen it is the local package `scratch`, made on the first write; nothing asks first. The menu lists the local packages, `scratch (default)` and **New package...** |
| **Packages (n on)** | the stack in load order: a box per package (`core` and `ui` are always on), Up and Down, Export, how many of its patches are on, and which fields it overrides or is overridden in (the later package wins). **Import...** reads a `.h2pkg` |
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

The **Game** and **Draft** radios at the head of the World window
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
