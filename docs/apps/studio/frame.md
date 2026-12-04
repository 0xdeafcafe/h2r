# The frame: Here, Chain, Bench

Status: partly built. Built: the chain model, the chip, the peek, the edit strip's scope, the chain row of the bar, `chain.*`, `node.peek`, the Links column, the Library, the Live lens and the Timeline as reads (`node.column`, `library.list`, `bench.live`, `bench.timeline`), and the chain keys, scoped patches (the edit strip writes them; the Patches window lists, rescopes and reverts them), the World's Game or Draft source with the gizmo move as a level patch, and the Engine bench's rows. Built since: the World as Here's own picture (the Level's World window draws the game's picture or the Draft, with **Game** and **Draft** at its head, and a gizmo drag writes `world.move`'s patch), the Engine bench as its own Bench window, and the removal of the document tab strip (the bar's **Home** and the chain row replace it); the Forge variant window sits beside the inspector. Not built: Here and the Bench as the two halves of the window, the drawer, and the removal of per-surface dock layouts, inspectors, browser roots and the Forge variant document (the panels are still where they were).
Code: `crates/apps/studio/src/app/frame.rs`, `app/places.rs`, `api/chain.rs`, `api/nodes.rs` (`node.peek`), `api/bench.rs`, `app/world.rs`, `api/world.rs`, `play/engine.rs`, `ui/engine.rs`, `ui/bench.rs`, `ui/chain_row.rs`, `ui/bar.rs`, `app/shortcuts.rs`.
Tests: `app::frame::tests`, `api::tests::chain_tests`, `api::tests::bench_tests`, `api::tests::world_tests` (the drag included), `app::world::tests`, `play::engine::tests`.
Switch: none.

One window shape for every asset: a global bar, **Here** (the level you
stand in, or the repository), the **Chain** of hops from Here outward, the
**Bench** (the editor of the chain's last link) and the **Drawer**. A hop
adds a link; nothing closes.

| Part | Scope | State |
|---|---|---|
| Global bar | global | the bar's destinations, **Writes to**, **Packages**, the changes that wait on a reload and the game link; `chain.get` `global` names the write target, the waiting count and the game |
| Chain | your path | the third row of the bar (`ui/chain_row.rs`) |
| Here, Bench, Drawer | level, one asset, global | today's panels; they become Bench lenses and the Drawer when the per-surface layouts go |

## Types and destinations

A node has one type and one destination, whatever address names it
(`NodeType::of`). A tag group the table does not list is Tag data.

| Mark | Type | Groups | Opens in |
|---|---|---|---|
| `L` | Level | `scnr`, `sbsp`, `ltmp`, a map | World |
| `P` | Placement | `place:` | World |
| `T` | Tag data | every other group | Fields |
| `M` | Model | `hlmt`, `mode`, `coll`, `phmo` | Model |
| `H` | Material | `shad`, `stem`, `spas` | Material |
| `B` | Bitmap | `bitm` | Pixels |
| `S` | Sound | `snd!`, `lsnd` | Wave |
| `A` | Animation | `jmad` | Motion |
| `F` | Effect | `effe`, `part`, `decs` | Effect |
| `C` | Cinematic | `cine:` | Timeline |
| `U` | Screen, HUD | `wgit`, `nhdt`, `unic` | Screen |
| `R` | Script, rules | `script:`, `rules:` | Script |
| `K` | Package, patch | `pkg:`, `patch:` | Packages |
| `G` | Game, live object | `game:` | Engine |
| `X` | Raw resource | `raw:` | Bytes |

A tag also has the lenses `fields`, `bytes`, `live` and `patches` after its
`primary` lens (`lens_ok`).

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
| Library | every tag of every map, with reach (maps, variants) and origin | `library.list` |
| Live lens | the paired game's object of a placement, a tag's objects, a level's counts | `bench.live` |
| Timeline | one cutscene's calls by track, a placement's calls lit | `bench.timeline` |

The Links column's edges are the table in the agent API's "The test,
read-only" ([agent-api-workspace.md](agent-api/agent-api-workspace.md#the-test-read-only)).
`library.list` offers `place` on a row the open level holds and `bring` on one
it lacks; neither acts yet (scoped patches and `take` come later). The Live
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
