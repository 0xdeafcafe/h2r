# The frame: Here, Chain, Bench

Status: partly built. Built: the chain model, the chip, the peek, the edit strip's scope, the chain row of the bar and `chain.*`, `node.peek`. Not built: Here and the Bench as the two halves of the window, the drawer, and the removal of the document tabs, per-surface dock layouts and inspectors (the panels are still where they were).
Code: `crates/apps/studio/src/app/frame.rs`, `api/chain.rs`, `api/nodes.rs` (`node.peek`), `ui/chain_row.rs`, `ui/bar.rs`.
Tests: `app::frame::tests`, `api::tests::chain_tests`.
Switch: none.

One window shape for every asset: a global bar, **Here** (the level you
stand in, or the repository), the **Chain** of hops from Here outward, the
**Bench** (the editor of the chain's last link) and the **Drawer**. A hop
adds a link; nothing closes.

| Part | Scope | State |
|---|---|---|
| Global bar | global | the bar's destinations, the edit target and the game link as before; `chain.get` `global` names the edit target and the game |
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
