# Game type markers: icons, the edit form and the play form

Status: Partly built. Shown in play from the document is built (MK14). The forms, the parts, the icons and stroke digits, the wall and the areas of the three kinds that gain one exist in `game_markers` (MK10); the box and the sphere as areas exist in `game_markers::area`, `record` and `forge_doc::Area` (MK11); Studio draws both forms, turns the plates to the camera and edits a box and a sphere with handles (MK12); the game's drawer draws the edit form with the monitor on, its plates turned to the eye and scaled, and Forge's **Edit area** edits the four shapes on every kind with an area (MK13). What shows in a match is built from the document (MK14), and a script shows one with `show_marker` (MK15); a spawn's use is design (MK16). It extends the built marker set of [gametype-markers.md](gametype-markers.md) (MK1 to MK9).
Code: `crates/formats/game-markers/src/{form,icon,digits}.rs` (the forms and icons), `crates/formats/game-markers/src/area.rs` (the box and the sphere), `crates/formats/game-markers/src/area_look.rs` (an area's look in each state), `crates/formats/game-markers/src/hill_strip.rs` and `crates/engine/native-render/src/markers_hill.rs` (the retail hill strip), `crates/formats/game-markers/src/boundary.rs` (an area's boundary as in the game), `crates/tools/scenario-edit/src/marker_view.rs` (`mesh_turned`, plates turned to an eye) and `area_edit.rs` (the handles), `crates/apps/studio/src/api/markers.rs` (Studio's side), `crates/extensions/game-core/src/markers_world.rs` (the game's drawer), `crates/extensions/game-forge/src/forge_glue/editing/area.rs` (Forge's Edit area), `forge_doc::{EntryOp::Show, ForgeDoc::shown_flags}` and `crates/tools/forge-build/src/areas.rs` (shown in play). Tests: named per slice under "Slices".
Switch: none.

The marker set of gametype-markers.md is one hologram a kind, drawn
for an author and hidden in a game but for a hill's wall. This page
gives every marker an **icon** on
a plate that reads from across the map, and two **forms**: the edit
form an author sees from the monitor, and the play form players see in
a match (a hill's boundary, a capture plate, a plant zone, a
teleporter's portal). The rule that must hold: **the play form is a
part of the edit form, at the same place and size**, so what an author
lines up in Forge is what a player walks into.

Evidence labels are those of [docs-style.md](../../meta/docs-style.md),
plus **C**: the retail games as publicly documented
([notes/forge-prior-art.md](../../extensions/forge/notes/forge-prior-art.md)).

## What it takes after

Halo 3's Forge shows spawn and goal objects as holograms in the team's
colour, only for the game type being edited, and its hill in play is a
ring of light a player walks through; Halo: Reach gives a labelled
object a boundary that is a cylinder or a box with typed sizes, and
tells an initial spawn from a respawn point (**C**). The manner is
theirs: team-coloured holograms, a pad on the floor, an upright post,
a sign with an icon, a boundary with height. The rims, reticles and plates come from `game_markers`.
Forge draws the spawn body with the map's player biped and hologram shader.

## The parts of a marker

`Kind::parts(&self, form: Form) -> Parts` names what a marker is made
of; `Marker::mesh_in(form, &Palette)` and `Marker::icon(&Palette,
number)` give the meshes. `Kind::mesh_in` draws one list of pieces and
leaves the edit-only ones out of the play form, so a play piece is the
edit form's piece itself; `Kind::edit_only` is the rest, what Forge
dims. `Kind::mesh` is the edit form with the plate facing the marker's
front. All lengths use world units.

| Part | Is | Form |
|---|---|---|
| **Pad** | a ring with an inward-fading band on the floor, radius `kind::PAD` (0.22, under a player's footprint), wider for a vehicle | edit; play where the table says |
| **Body** | the kind's own hologram: the figure, the pole and pennant, the ball, the column (the shapes of gametype-markers.md, "The markers") | edit |
| **Post** | a stem up to the plate, `form::POST` (0.85, over a 0.7 player) above the pad or `form::PLATE_GAP` (0.1) above a taller body. On a spawn the stem begins above the player hologram | edit; play for a territory and a site |
| **Plate** | a disc of radius `form::PLATE` (0.14) with a rim, holding the icon, turned about the upright to face the eye; its centre is `Kind::plate_at` | edit; play for a territory and a site |
| **Facing** | two chevrons pointing along the placement’s forward axis | edit |
| **Boundary** | the area's wall ("Boundaries") | both |
| **Label** | the text over the anchor ("Red spawn", "Hill 2"), within 20 world units | edit |

**The icon** (`game_markers::Icon`) is a drawing in a unit square made
of lines and filled triangles, as every marker shape is, so it needs no
texture: the native marker pass draws it with the skin
(`native_render::markers::Batch`), and the window's line pass draws its
lines when the native renderer is off. `Icon::mesh(colour)` is its
mesh in the plate's space: the plate in the marker's front plane,
facing +x, the icon's square `form::ICON_HALF` each side of the centre.
`icon::plate` is the plate's disc and rim with the icon. A number on a
plate (a hill's, a territory's, a site's) is seven-segment stroke
digits (`game_markers::digits`) at its bottom right, the icon shrunk to
its top left.

**Size across the map.** The drawer scales the plate and its icon by
`form::icon_scale(distance)`, `max(1, distance / form::ICON_NEAR)` (8
world units), with `Mesh::scaled`, so the icon keeps
its size on screen out to the marker's fade distance; the plate's foot
stays on the post (`markers_world::plate_place`). Nothing else of a
marker scales.

## The kinds

| Kind | Icon | Edit form | Play form |
|---|---|---|---|
| `Spawn(Respawn)` | a figure inside a turning arrow | Halo 3 Forge's disc (radius 0.25: rim, one inner ring, faint centre), player biped in Forge, a filled facing chevron, post and plate | none |
| `Spawn(Start)` | a figure standing on a bar | the same, with three plasma rings and a column of light above the disc | none |
| `FlagStand` | a pennant | pad, pole and pennant, post and plate | the pad's ring and a short stub of the pole |
| `FlagReturn(Area)` | a pennant over an arrow down | capture plate inside the full zone boundary, the edit floor's band, post and plate | **the capture plate**: the area's ring on the floor, an inner ring at half its radius, and a rim a tenth of a unit high |
| `BombSpawn` | a ball with a fuse | pad and diamond, post and plate | the pad's ring |
| `BombGoal(Area)` | a target | plant target inside the full zone boundary, the edit floor's band, post and plate | **the plant zone**: two target rings and a cross inside the area's ring, with the same low rim |
| `BallSpawn` | a ball | pad and ball of three rings, post and plate | the pad's ring |
| `Hill(Area)` | a crown, with the hill's number | the boundary, the edit floor (outline and band), a centre stake, post and plate | the boundary |
| `Territory(Area)` | a pennant, with the territory's number | the boundary, the edit floor (outline and band), a centre stake, post and plate | the boundary, the post and the plate, in the holder's colour |
| `TeleporterSender` | an arrow into a ring | the portal, column and arrow up, post and plate | **the portal**: a ring on the floor and an upright hoop one unit tall, amber |
| `TeleporterReceiver` | an arrow out of a ring | the portal, column, arrow down, facing arrow, post and plate | the portal in sky blue, with a short arrow on the floor the way a player leaves |
| `Item(Weapon)`, `Item(Vehicle)`, `Item(Equipment)` | a long gun, a wedge with a cab, a diamond | pad, the start-location cone, the item's model or its outline, facing chevrons for weapons and vehicles, post and plate | none: the item is there |
| `Volume(..)` | none | the solid; a kill volume's top hatched, a BSP switch's with an arrow | the boundary of a soft boundary a script shows; none for a kill trigger |
| `Drop` | an arrow down onto a bar | as it is, with post and plate | none |
| `Base` | a house | as it is, with post and plate | none |
| `Cover` | a shield | as it is, with post and plate | none |
| `Checkpoint(Area)` | a pennant, with the checkpoint's number | the boundary, the edit floor (outline and band), a centre stake, post and plate | none |
| `SpawnZone(use, Area, inner)` | the `Spawn` icon of its use | the boundary at its outer radius, the edit floor, a centre stake, post and plate | none |
| `Site(Area)` | a pennant in a ring, with the site's number | a territory's edit form in reddish purple | a territory's play form |
| `Goal(Area)` | a target with a diamond | plant target and full zone boundary in reddish purple, the edit floor's band, post and plate | the plant zone's play form |
| `Line` | a banner | as it is, with post and plate | none |

- **Three kinds gain an area.** A flag return, a bomb goal and a siege
  goal take `Area` as a hill does; with none stored they draw
  `Area::plate()` (`form::PLATE_RADIUS`, `PLATE_BELOW`, `PLATE_ABOVE`),
  a radius of half a unit, a tenth under and one over. `Kind::area`,
  `area_mut` and `with_area` cover all six kinds with an area.
  The area op is the one a hill uses (gametype-markers.md, "In the
  document"), and a script's zone on that flag reads the same area, so
  for a scripted game the plate drawn is the plate scored: a flag with
  no area of its own and no corners takes its marker's default area
  (`game::rules::world::zones::default_area`).
- **A spawn's use** is `SpawnUse::{Respawn, Start}`. The marker draws
  `Respawn` for every starting location until slice MK16 gives a
  starting location a use.
- **Teams.** A spawn, a flag place, a bomb place and an item spawner
  take their team's colour; a neutral one takes the palette's neutral.
  The team is also said in the label ("Blue flag return") and, in the
  edit form, by its pips (team n draws n + 1, `Marker::pips`), never by
  colour alone.

## Boundaries

`game_markers::area::Shape` gains two typed shapes beside `Radius` and
`Path`:

```rust
pub enum Shape {
    Radius(f32),                      // an upright cylinder
    Box { half: [f32; 2] },           // a box on the marker's axes
    Sphere(f32),                      // a ball round the marker
    Path(Vec<[f32; 2]>),              // a dropped outline
}
```

A cylinder, a box and a path have the area's `below` and `above` as
their height; a sphere has only its radius, and `below` and `above` are
ignored and written as zero. `Area::validate` holds a box's half
lengths (`AreaError::Half`) and a sphere's radius to the radius's
limits (0.25 to 64). `Area::contains` tests the box in the marker's own
axes and the sphere by distance; `Area::contains_turned` turns the box
to the marker's facing. A box lies on its marker's facing everywhere:
Studio, the game's drawer (`markers_world::place_of`) and a zone's test
(`rules::world::zones`, at the flag's facing). The document's wire form, the record at the end of a
Studio map and `rules.zones` carry the two shapes as they carry a
radius.

**The wall** is one function for both forms, `shapes::wall`, so an
author sees the boundary a player will:

- a full line round the outline at the area's lowest: the edge on the
  floor;
- a translucent wall from there to the area's highest, its alpha
  falling evenly from `form::WALL_LOW` (0.30) to `form::WALL_HIGH`
  (0.04), so the height shows and the top does not hide what is behind
  it;
- a line round the top at a third of full alpha;
- a post at each corner of a box or a path, and at every eighth point
  of a circle (`look::ROUND_POST_STEP`): four posts, so the wall reads
  as a shell rather than a cage.

`shapes::wall_of` draws the same over any outline between two heights;
a capture or plant rim rises `form::RIM` above the floor. The edit form shows
the whole scoring volume around that rim. For a box, path or cylinder, the wall
continues from the rim’s edges to the authored lower and upper extents.

A sphere has a ring at its equator and a translucent surface that fades towards
both poles. A zone's floor in the edit form is its look in the edit state
(below); a volume's edit form keeps its square grid clipped to its outline.

## Area states

An area (a hill, a territory, a site, a flag return or a plant zone) draws
its floor in one of four looks (`area_look::AreaState`), each from the
same outline, in its centre marker's space and in the colour the drawer
gives it. The floor is an outline and a glow band inside it: a ribbon
(`area_look::band`) whose alpha falls from the outline to nothing at its
inner edge, so an area reads as lit ground, not as a wire ring or a solid
disc. The band keeps to `look::AREA_BAND_MAX` (0.3) of the radius of the
circle with the area's floor, so a small area keeps an open middle. These
are the game's own drawer's looks and Studio's simple style; Studio's
default style draws the boundary of "Boundaries as in the game".

| State | Outline alpha | Band (width, alpha at the outline) | Over it | Where |
|---|---|---|---|---|
| Rest | `AREA_REST_EDGE` 0.3, a hairline | none | nothing | Studio's resting overview (`Kind::rest_mesh`) |
| Filtered | `AREA_FIRM_EDGE` 0.85 | `AREA_BAND_FILTERED` 0.25, 0.2 | nothing | Studio, a row the outliner's filter names |
| Edit | 1 | `AREA_BAND_EDIT` 0.4, 0.28 | the wall, stake, post and plate | the edit form: Forge's monitor, Studio's hover and selection in the simple style |
| Active | 1 | `AREA_BAND_ACTIVE` 0.6, 0.45 | the wall (with the hill look, the retail strip in its place) | `area_look::live`: a zone a script shows in a running game (`markers_world::draw_walls_with`), and Studio's area live in a paired game, which no paired game reports yet |

A layer turned off draws none of them. A ball draws its floor at its
equator, and `area_look::live` leaves out a ball's floor outline, since
its wall has the equator already. The play form of a hill, a territory
and a site stays `Kind::wall` alone.

**Colour.** A flag return and a bomb goal are a team's base
(`Kind::area_owned`) and draw in its colour; a hill, a territory and a
siege zone belong to whoever holds them in a match, so Studio draws them
in the neutral colour or the siege colour whatever their flag's team
field holds (`marker_view::Placed::drawn_team`). The edit form's team
pips still show the authored team.

**The strip.** `hill_strip::intensity` scales a hill's strip by the same
states (`HILL_STRIP_REST` 0.35, `HILL_STRIP_FILTERED` 0.6,
`HILL_STRIP_EDIT` 0.85, 1 active) for a drawer that lays it over these
looks.

## Zone states

A zone (a trigger volume, a kill volume, a soft kill or soft ceiling, a
BSP switch, an invisible barrier) draws as a lit shell, never as a solid
block (`volume_look::zone`, `crates/formats/game-markers/src/volume_look.rs`).
It has three pieces:

- **Edges.** A box's twelve edges, a cylinder's two rims and four posts,
  a ball's equator and two fainter rings at 45 degrees.
- **Face rims.** Each face glows from its edges to nothing a band in
  (`look::ZONE_BAND`, held to `look::ZONE_BAND_MAX` 0.3 of the face's
  shorter side), so the middle of every face stays clear.
- **Hatch.** A kill zone alone carries diagonal lines on its top and
  sides, `volume_look::hatch_step` apart (0.5 units, wider on a face
  longer than 24 units). A BSP switch adds an arrow across its top.

| State | Edges (alpha, colour) | Face rim alpha | Hatch alpha | Where |
|---|---|---|---|---|
| Rest | 0.45, the tint | 0.07 | 0.1 | Studio, across the level |
| Filtered | 0.8, the tint | 0.1 | 0.14 | Studio, a row the outliner's filter names |
| Hover | 1, the tint 35 % toward white | 0.14 | 0.2 | Studio, under the pointer |
| Selected | 1, white | 0.16 | 0.2 | Studio, the selected volume |

The numbers are `look::ZONE_EDGE`, `ZONE_LIFT`, `ZONE_FACE` and
`ZONE_HATCH`. No face passes `look::ZONE_FACE_MAX` (0.25) in any state.
A kill zone draws its faces, hatch and unselected edges at
`look::ZONE_KILL_MUTE` (0.8) of these, so it reads as danger without
shouting.

| Zone | Tint | Told apart without hue by |
|---|---|---|
| Trigger | `look::TRIGGER`, sky blue (information) | plain faces |
| Kill | `look::KILL`, vermilion (danger), muted | the hatch |
| Soft kill, soft ceiling | `look::SOFT`, orange (a warning) | its tint |
| BSP switch | `look::BSP_SWITCH`, sky blue (a trigger) | the arrow on its top |
| Invisible barrier | `look::BARRIER`, a cool grey outside the set | faint faces on collision surfaces |

The drawer draws the edges' hidden part too, dashed at
`look::ZONE_HIDDEN` (0.35) of their alpha (`look::ZONE_DASH`, 4.5 of
every 8 pixels), so a zone inside the level still reads. Studio's
level view draws zones (docs/apps/studio/view-gameplay-objects.md,
"Zones"). Forge draws no zone yet; when it does, it draws these meshes.

## The retail hill strip

Halo 2's King of the Hill boundary is a strip of the shader
`shad multiplayer\hill\hill` over `bitm multiplayer\hill\hill`, on the
template `stem shaders\shader_templates\opaque\illum_3_channel_plasma`
(`maps/shared.txt` lines 4592 to 4595 of an `h2 tags extract`, see
[tag-repo.md](../tags/tag-repo.md)); the multiplayer globals tag is its
only user. `game_markers::hill_strip` builds the strip as retail does;
`native_render::markers_hill` reads the shader and bitmap from the map
file at run time and draws it. No retail pixel is in the repository.

```
   top  v=0  ·────·────·────·  ...  ·  base + 0.8
            │╲   │╲   │╲   │       │
   floor v=1 ·────·────·────·  ...  ·  base (the hill's floor)
           col 0  1    2    3      n = col 0 again
           u = scroll - (edge before each column) x tiles / perimeter
```

What the code does, read with `h2 disasm` from the XBE:

| Address | What it does |
|---|---|
| `0x002be650` | the hill's material callback: queues `0x002be5d0` as the geometry callback of the sorted transparent handler `0x00040f60` with material callback `0x000d4bc0`, so the strip draws in layer 15 with the shader's own pass |
| `0x002be5d0` | the geometry callback: draws when the King of the Hill globals (`[0x51ecc8]`) hold at least four authored points, an even count (`+0x60`); gets the colour (`0x002be3b0`) and calls the strip writer `0x0019f680` with the 32 ring points (`+0x64`, two floats each), the centre (`+0x164`), the radius (`+0x170`), the perimeter (`+0x17c`), the colour and the height 0.8 (`0x3f4ccccd`, `0x002be613`) |
| `0x002bdc70` | a hill's flags: the flag search `0x0019ec40` asked for at most 16 netgame flags of type `11 + hill`, any team, identifier 0, in scenario order, their indices at `+0x00`; at least four, and an odd last one dropped (`+0x60`); segment `k` of the `n / 2` takes `32(k + 1) / s - 32k / s` of the 32 points (`+0x40`); then `0x002be050` |
| `0x002bdd70` | segment `k`'s four control points: the middle of flags `2k - 1` and `2k` (the float 0.5 at `0x0045dbbc`), flag `2k`, flag `2k + 1`, and the middle of flags `2k + 1` and `2k + 2`, wrapping round the ring |
| `0x002bde90` | a point at `t` of that cubic Bézier: weights from the basis matrix `[-1 3 -3 1; 3 -6 3 0; -3 3 0 0; 1 0 0 0]` (the floats at `0x0045dbc0` to `0x0045dbd4`) times `t³, t², t, 1`, which is `(1-t)³, 3t(1-t)², 3t²(1-t), t³` |
| `0x002be050` | the ring: each segment's points at `t = j / count` (`0x002be0c4`), two floats each at `+0x64`; then the closed perimeter of the 32 (`+0x17c`), the mean of the flags, height included (`+0x164`), the farthest of them from it across the floor (`+0x170`), and their lowest and highest heights widened by the identifier-1 flags of the same type (at most 8, `0x002be2f2`), less 0.1 (`0x0045dc68`) and plus 0.8 (`0x0044ae88`) (`+0x174`, `+0x178`) |
| `0x002be880` | the hill test: a point is in the hill between those heights, within the radius of the centre, and inside the 32-point ring by counting the ring's edges a line from it crosses |
| `0x0019f680` | the strip writer: fades the whole strip by the eye's distance past the ring, 1 inside it and 0 at 1.5 radii (`0x0047ff94`) past it, drawing nothing at 0 (`0x0019f718`); tiles = `max(2, round(perimeter / (0.8 x 1.2)))` (`0x0045dce8`, `fistp`); `u` starts at the phase of game time's ticks modulo two seconds' (`0x0019f912` to `0x0019f941`) and falls by each edge times tiles over perimeter; writes one immediate-mode triangle strip (`SET_BEGIN_END` 6): per column of the 32 points and the first again, the colour with the column's alpha, then `(u, 1)` and the floor point at the centre's height, then `(u, 0)` and the point 0.8 higher |
| `0x0019fbd3` to `0x0019fc08` | `u` steps after each column by the edge from the point before to that column's point; the first column's step is the closing edge, so each column's `u` is one edge behind (`hill_strip::strip`) |
| `0x0019f970` to `0x0019f9c3` | a column's alpha: `clamp((2 R f + R - 0.0001 - d) / (R - 0.0001), 0, 1)`, `R` the radius, `f` the strip's fade, `d` the eye's distance to the point across the floor |
| `0x002be3b0` | the colour: `[0x00468714]` (grey 0.5, at `0x004409f4`) with nobody in the hill or both sides in it (the scoring mask `+0x1a8` against the local player's team byte `+0xc0`); one side alone: when `0x0055e4d0[[0x004e9ae8]+0xc14]` is set and bit 0 of `[0x004e6948]+0x184` (read as a team game) the last such player's team colour from the globals (`0x0007f720`), else `0x00468c94` (0.808, 0.561, 0.871) when the local player's byte `+0x88` is 1 or 3 and `0x00468c84` (0.459, 0.729, 1) when not |

The shader's one layer-15 pass, from `h2 shader lockout
'multiplayer\hill\hill'`: implementation 0 of
`self_illumination_single_pass_3_channel_plasma`, vertex shader
`transparent_simple_world`, stage 0 the hill bitmap (address wrap, clamp,
wrap; linear filters), render states `ALPHABLENDENABLE` 1, `SRCBLEND` and
`DESTBLEND` `ONE`, `BLENDOP` add, `ZWRITEENABLE` 0, `ALPHATESTENABLE` 1
`ALPHAFUNC` `NOTEQUAL`, `CULLMODE` none, `COLORWRITEENABLE` red, green
and blue. Its combiners threshold the bitmap's alpha against `c0.a`,
which the shader's two animated properties drive, sharpen the band by
squaring, tint it with `c0` and `c1`, and multiply by the vertex colour
times its alpha (`v0.rgb * v0.a`): the colour and the column's alpha
scale the plasma, which adds onto the frame.

Lockout's six hills are flags of types 11 to 16, eight each, identifier
0: each pair of flags is one straight side, and the Bézier between the
middles of neighbouring pairs rounds the corner between them.

```
  flag 7 ·  · flag 0 ─────────── flag 1 ·  · flag 2
          ╲ (middle)    segment 0   (middle) ╱
           ·                                ·
  flag 6   │ segment 3              segment 1 │ flag 3
           ·                                ·
          ╱              segment 2           ╲
  flag 5 ·  · flag 4 ─────────── ...
```

How ours builds the hill (`game_markers`):

- `hill_strip::ring_points` is the ring: the first 16 flags, an odd last
  one dropped, four or more, each segment's points on its Bézier, the
  same arithmetic as `0x002bde90`.
- `Area::of_hill` is the hill's area: that ring round the flags' mean,
  its height included, from 0.1 under the lowest flag to 0.8 over the
  highest. Three flags make no ring in Halo 2; ours gives them their
  hull (`Area::of_corners`), so a three-flag hill still has a zone.
- Studio (`marker_view::placed_with`), the game's zones
  (`game::rules::world::zones`, which the walls a script shows are drawn
  from) and Forge's markers (`markers_world::entries`) all take a hill's
  flags of one type and identifier as one `Hill` on `Area::of_hill`, so
  the strip stands on the ring and a body scores inside it. Hovering or
  selecting any flag lights the whole hill in Studio and draws a small
  point at each flag (`Placed::corners`); at rest the hill is its
  outline alone.
- `hill_strip::Ring::of` keeps a path's own order, so the strip runs the
  way the flags do.

How ours draws it (`native_render::markers_hill`):

- `HillLook::read` finds the `shad` by name, resolves it
  (`tags_material::ShaderLibrary`), refuses by name any pass other than
  the traced one (one layer-15 pass, one implementation, those render
  states, a bitmap at stage 0), translates its combiners with
  `shaders::psh::translate` and decodes the bitmap
  (`native_render::load::decode_image`).
- Each frame `HillLook::uniforms` evaluates the animated properties at
  the render clock (`layer_pass::sample_constants`, `0x00017550`) into
  the combiner constants.
- `HillPass` draws a strip's triangles with our vertex stage (colour and
  texture coordinate through, the scroll added to `u`) and the
  translated combiners (`fs_hill`): additive, depth tested, not depth
  written, both sides, red, green and blue only. The depth meets the
  target's rule: the guest's W-buffer in the game, Studio's native rule
  in the viewport.
- The game (`markers_world`): a wall a script shows (`show_area`) draws
  its active floor and, in place of the plain wall, the strip
  (`wall_strips`, faded by the eye as retail fades it), in the wall's
  team colour; the look is read once a map load from the running map's
  file (`hill_look`). A ball keeps its plain wall. With no look (no
  disc, no hill shader, a refused pass) every wall is the plain wall and
  the active floor, logged once. The strips an editor sends
  (`editor_glue`, `publish_editor_strips`) draw with the walls' in the same
  look.
- Studio (`gameplay_view::Batches::hill`, `Viewport::set_hill_look`):
  every area's strip ("Boundaries as in the game"), every column whole
  (no eye fade), scrolling by the viewport's clock; the look is read from
  the shown map when it changes or opens. `view.stats` `hill_look` says
  what was read: `{map, loaded, shader, error, strip_vertices}`,
  `strip_vertices` the strips' vertices in the last upload.

## Boundaries as in the game

Studio's level view draws every area with the game's material
(`game_markers::boundary`, `Style::InGame`). `Kind::boundary` gives each
kind its outline, its strip's height, a source and a note:

| Kind | Strip height | Source | What Halo 2 draws there |
|---|---|---|---|
| Hill | 0.8 | `game` | the hill strip, grey 0.5 with nobody in it (`look::HILL_UNHELD`), else in the holder's colour |
| Bomb goal | `GOAL_HEIGHT` 0.4 | `game` | the goal ring, in white (`look::GOAL_RING`), at each goal but the viewer's own team's, in Assault alone |
| Flag return | 0.4 | `nearest` | nothing: the ring is made and not drawn |
| Territory | 0.8 | `nearest` | the flag object alone |
| Race checkpoint | 0.6 | `nearest` | nothing: the disc ships no Race game |
| Teleporter | 0.8 | `nearest` | its object's own plasma, `teleporter_plasma` |
| Spawn zone | 0.8 | `nearest` | nothing |
| Siege site, siege goal | 0.8, 0.4 | `nearest` | not a Halo 2 game |

Headhunter banks at the hills, so its areas are the hills' boundaries.

**The material.** Both retail strips take their shader from the
multiplayer globals: the `hill_shader` tag reference at `+0xc0`
(`SHADER_FIELD`) of the multiplayer constants, which the runtime block
(`mulg +0x8`) holds at `+0x530`. The hill's queue reads it at
`0x002be670` and the goal ring's at `0x00244630`, and those two are the only
callers of the strip writer `0x0019F680`. `viewport::gameplay::hill_shader`
follows the same fields in the open map. Every area takes the same shader,
and the marker's info says so where Halo 2 draws none itself
(`Boundary::note`; `material` in `markers.list`; the caption of a selected
area). A strip tiles by its own height, `max(2, round(perimeter / (height x
1.2)))`.

**The colour.** Where Halo 2 draws the boundary itself, the strip and the
light it throws keep the game's colour, and the strip its full strength in
every state (`Boundary::own`, `paint`, `brightness`). A borrowed strip takes
the marker's colour: its team's, or the neutral one where no team owns it.
The edge on the ground is an editor's line and always the marker's, so a
white goal still says whose it is.

**The look.** Four parts, with the values of `look::BOUNDARY_*`:

| Part | Rest | Filtered | Hover, selected | Active |
|---|---|---|---|---|
| Strip, alpha (borrowed; the game's own is 1) | 0.75 | 0.85 | 0.9 | 1 |
| Ground glow, width inside and alpha at the outline | 0.45, 0.22 | 0.5, 0.28 | 0.5, 0.3 | 0.6, 0.45 |
| Ground edge, alpha | 0.6 | 0.85 | 1 | 1 |
| Upright glow, alpha at the ground | 0.22 | 0.26 | 0.28 | 0.34 |

The glow also spills half its width outside the outline
(`BOUNDARY_SPILL`). The edge keeps its shape at any distance, growing from
one to two pixels at the far tier. The upright glow stands in for the strip
where no shader draws it: a map with no hill shader, or Studio's own shapes
over the picture of a game that is not drawing the marks. A paired game is
sent the strip and draws it with its own map's shader; with none, it makes the
glow from the strip's vertices (`hill_strip::glow_colour`). It is never the
plain outline of the simple style. A ball stands on its equator's circle.

Hover and selection lay a thin outline round the material and no face over
it (`Boundary::outline`, `Boundary::reach`;
[view-gameplay-objects.md](../../apps/studio/view-gameplay-objects.md),
"Area states"). The plate, the post, the pips and the handles are a selected
area's alone.

**The goals.** The ring draws for game engine 9 (`0x002417a0`), which is
Assault: the engine index of a variant record
(`variants::record::GameType::from_engine`, `+0x44`; the round's record is
at `[0x4e6948]+0x13c`, so the test reads `+0x180`), the engine that shares
Capture the Flag's object in the table `0x00378500` fills
([bots-weapons-objectives.md](../../live/bots/bots-weapons-objectives.md)).
At a round's start `0x00240160` finds each team's goals and sizes them:

| Step | Code | What it does |
|---|---|---|
| Find | `0x00243b10` | takes the first eight flags of the goal's type (1 Capture the Flag, 3 Assault) and team with identifier 0, passes over those the rule being played does not admit, and gives the first two left in scenario order |
| Keep | `0x002401c6`, `0x002401c9` | the first is the team's goal, the second its second goal (`+0x14` and `+0x26` of the CTF and Assault globals, by team) |
| Size | `0x00243c00` | half a unit, grown to the farthest flag across the floor of the same type and team with identifier 1 for the goal and 2 for the second goal, of at most eight, those the rule admits; from 0.1 under the lowest of them to 0.9 over the highest (`Area::of_goal`) |

A flag's bits at `+0x16` name the rules that admit it (`Gameplay::rules`):
1 several flags or bombs, 2 one, 4 a neutral one, against the variant's
`+0x240` of 0, 1 and 2. A flag with none is in no game. `marker_view::Goals`
does the same for each rule in turn, and a flag takes its part in the first
that uses it (`GoalRole`): a goal, a size flag, which draws as a pennant, or
unused, which `markers.list` and the caption say.

**Spawn zones** come from the scenario's spawn data (`scnr +0x318`, one
element of 0x60; `scenario_edit::spawn_zones`): respawn zones at `+0x50` and
initial zones at `+0x58`, 0x30 a row, with the position at `+0x10`, heights
at `+0x1c` and `+0x20`, the inner and outer radii at `+0x24` and `+0x28` and
the weight at `+0x2c`. The reader is `0x0023b170` and the score
`0x0023b060`. `0x0023b3f0` gives a zone its heights, each without its sign:
its own, else the spawn data's shared lower (`+0x0`) or upper (`+0x4`)
height, else the multiplayer globals' (`+0x154`, `+0x150` of the constants).
The scenario does not hold the last, so such a zone draws at a marker zone's
default and `markers.list` says so. A zone draws a second,
fainter edge at its inner radius and is read only.

## When a form shows

| Where | Draws |
|---|---|
| Studio's viewport and `view.snapshot` | one compact glyph or ground outline per resting marker on a visible layer (`Kind::rest_mesh`), and a volume's zone in its state ("Zone states"). A row the outliner's filter names draws filtered in, a live area active ("Area states"). Hover or selection shows its detailed edit mesh, including team pips where applicable. |
| Studio's `markers.render` | the detailed edit and play forms. The `form` parameter picks one form for the reference sheet; `areas` draws the areas' level view look instead. |
| Forge, monitor on | the edit form of every thing of the game type the tool shows, the play form's parts inside it at full strength and the edit-only parts at `form::EDIT_ALPHA` (0.6) of it, so the part players will see stands out |
| Forge, playing in the session (D-pad Up) | exactly what a match draws |
| A match | the play form of each thing that is shown in play (below) |
| Theater | what the match drew: the play forms come from the film's re-run and the map variant |

A thing is **shown in play** when one of these holds:

1. a script shows it: `show_area(zone, team)` for a boundary
   (gametype-markers.md, "When a marker shows") and
   `show_marker(thing, team)` for any play form, in the team's
   colour it names, until `hide_marker(thing)` or the round's end. At
   most sixteen show at once (`RulesExt::markers`; a seventeenth is a
   script error), and one the document shows too is drawn once, in the
   script's colour. A thing whose label has no marker, such as a race
   checkpoint, draws nothing. A client that runs no script draws them
   from the markers cue
   ([rules-world-api.md](../rules/rules-world-api.md), "The show channel");
2. the document says so: `EntryOp::Show { target, on }`, a fact of a
   netgame flag kept in the map variant as its area is. A flag the
   document added is shown unless the op turns it off; a flag of the
   base map is not shown unless the op turns it on. The game reads it
   from the map's census (`LabelledThing::show`) on every machine, so no
   cue is sent: the materialiser writes the shown flags into the areas
   record at the end of the map it builds
   ([gametype-markers.md](gametype-markers.md), "Areas saved with a
   map"), a flag whose marker has no play form leaves no row, and the
   game reads the record when the map is activated
   (`markers_world::refresh_play`). A row of a Studio map's record can say
   the same (`Row::show`); Studio has no control for it yet and saves its
   rows unshown. A record never hides a flag the document shows.

A retail game type on a retail map therefore draws nothing new, and a
teleporter or a capture point an author adds in Forge has a look in
play, which it would otherwise lack: a netgame flag has no body.

## How it is drawn

The native marker pass draws the lines, rims, bands, volume grids and walls from `game_markers`.
Forge's spawn body follows the player model through the native hologram layer.
Both draws use the placement's position and facing.

| | Overlay | Generated tags in the kit |
|---|---|---|
| Tag memory | none | a `mode`, a shader and an object tag a kind, on maps with 0.1 to 1.5 MiB of headroom |
| Object pool | none | one of 2,048 a marker, 256 markers a view |
| Team colour and holder's colour | a vertex colour, each frame | a tag write or an object function a marker |
| A session, a film, another machine | drawn from the document; nothing to replicate | objects to make alike on every machine |
| Studio and `markers.render` | the same meshes | a second drawer |
| Lit and shadowed with the world | no | yes |

The last row is the one thing tags would give, and a hologram is not
lit. So the existing rule holds for both forms: a marker has no datum,
no collision and no guest memory. The drawer changes in three ways
(`markers_world`):

- it asks for a form (`Form::Edit` with the monitor on, `Form::Play`
  otherwise) and, in a match, builds entries from the census's shown
  flags (`markers_world::play_entries`, published with `publish_play`
  and drawn in place of a session's markers when it has none) and from
  the script's shown markers (`world/walls.rs`, `markers`, published
  with `publish_script`);
- it places each plate's mesh on an upright axis turned to the eye,
  with the distance scale;
- it gives each vertex of a wall its own alpha: `mesh::Tri` carries a
  colour a corner, as `markers::Vertex` does.

## Interfaces

| Method | API | Change |
|---|---|---|
| `markers.render` | Studio (built) | takes `form` (`edit` or `play`; with none, both, a block of rows a form) and `use` for a spawn; a plate turns to the camera |
| `markers.list` | Studio (built) | includes the marker's resting bounds and primitive counts, its detailed icon and a spawn's use |
| `markers.area.set`, `markers.render`'s `area` | Studio (built) | take `{box: {half: [x, y]}}` and `{sphere: radius}` beside `radius` and `path` |
| `forge.things`, `forge.propose` | game (built) | a flag reports `show`; the op `"edit":{"entry":{"show":{target, on}}}` is taken |
| `render.markers` | game (built) | each row has `form`, `icon` and `plate_scale` (`agent_proto::MarkerRow`), and `{form}` filters the rows; a play form in a match is a row of its kind, `form: "play"`, with the monitor off |
| `rules.zones` | game | `area` carries the two new shapes |

In Forge, **Edit area** cycles Radius, Box, Sphere and Path on Y; a box
grows on the left stick's two axes, each stepping the box's axis
nearer to it as the monitor looks (forward the half length and right
the half width while looking along the marker's facing, the other way
round across it), and a sphere on the forward one. In Studio the
Shape row of the inspector picks the same four, and a box has a handle
on each corner and each side, and a sphere one on its equator and one
on its pole (`scenario_edit::area_edit`). A flag return, a bomb goal
and a siege goal take **Edit area** as a hill does, from `Area::plate()`
when none is stored ([gametype-markers.md](gametype-markers.md),
"Forge"). Properties
has **Show in play** (On, Off) on a flag: `forge::Session::{shown,
set_shown}` read and write one `EntryOp::Show`, one undo step, and
**Restore original** puts the default of who added the flag back.

## Rules and limits

- One shape per kind and form, from `game_markers`; a drawer adds
  nothing to it.
- Every vertex of a kind's play form is a vertex of its edit form.
- A marker is never an object, in either form.
- A play form says where something is, never who holds it or how long
  is left: the game's own navpoints and HUD do that. The one state it
  carries is the colour a script names.
- At most 16 markers shown by a script, beside the 8 areas; one more is
  a script error, as a ninth area is.
- No label text in play.
- Nothing is copied from a game: the icons are strokes written in
  `icon.rs`.

## Slices

Sizes as [gametype-markers.md](gametype-markers.md), "Slices". Tests
are on invented data.

| # | Slice | Size | Owns | Needs | Accepted when |
|---|---|---|---|---|---|
| MK10 (built) | **Forms and icons**: `Form`, `Parts`, `Icon` and the stroke digits, `SpawnUse`, the three kinds' areas, `shapes::wall`, `Kind::samples` in both forms | M | `crates/formats/game-markers/src/{form,icon,digits}.rs` (new), `kind.rs`, `shapes.rs`, `mesh.rs` (a colour a corner), `lib.rs`, `tests.rs`; the call sites of the three kinds that gain an area | nothing | a table of each kind's lines and triangles in each form; every play vertex is an edit vertex; each icon lies in its unit square and no two icons have equal meshes; the wall's alpha falls from low to high; a kind with no play form gives an empty mesh |
| MK11 | **The box and the sphere**: `Shape::Box`, `Shape::Sphere` through `validate`, `contains`, `outline`, the document's wire form and the map record | S | `crates/formats/game-markers/src/{area,record}.rs`, `area_shape_tests.rs` (new), `crates/formats/forge-doc/src/area.rs` and its test | nothing | a turned box holds its corners and not a point past them; a sphere holds a point over the marker that a cylinder of the same radius and no height does not; each refusal by name; both shapes round-trip canonical JSON and the record |
| MK12 (built) | **Studio**: `form` and `use` in `markers.render`, the fields of `markers.list`, plates turned to the camera, the Shape picker and handles for a box and a sphere | M | `crates/apps/studio/src/api/markers.rs` and its tests, `viewport/area.rs`, `ui/screens/world/properties/area.rs`, `crates/tools/scenario-edit/src/{marker_view,area_edit}.rs` | MK10, MK11 | the sheet holds every kind in both forms; a play render of a spawn is empty and of a flag return is its plate; a corner handle drag writes one area op with a box |
| MK13 (built) | **The game's drawer**: forms by monitor state, turned and scaled plates, the edit-only parts dimmed, `render.markers`' fields, **Edit area** on the four shapes | M | `crates/extensions/game-core/src/markers_world.rs` and its tests, `forge_glue/editing/area.rs` and its tests, `crates/extensions/agent-proto-render/src/render.rs` | MK10, MK11 | on an invented session each thing gives its edit form with the monitor on; a plate's normal points at the eye and its size doubles from 8 to 16 units away; scripted pad input makes a box of the stick's two lengths in one op |
| MK14 (built) | **Shown in play, from the document**: `EntryOp::Show`, the default by who added the flag, `LabelledThing::show`, the record's flag, the Properties row, the match's entries | M | `crates/formats/forge-doc/src/entry.rs` (the op) and `validate.rs`, `crates/extensions/game-core/src/map_areas.rs`, the census field, `crates/extensions/forge/src/props.rs`, the play entries in `markers_world.rs`; the record's flag (`game-markers/src/record.rs`) and its writer (`forge-build/src/areas.rs`) | MK13 | a flag the document added draws its play form in a match and a base flag does not; the op flips each; a match on an invented variant lists the capture plate in `render.markers` with the monitor off; a retail map with no document draws nothing |
| MK15 (built) | **Shown in play, from a script**: `show_marker`, `hide_marker`, `RulesExt::markers`, the markers cues beside the walls cue | S | `crates/formats/rules/src/{show,vm,fake}.rs`, `crates/extensions/game-rules/src/rules/world/{walls,show}.rs`, `crates/extensions/game-core/src/markers_world.rs` (`publish_script`), the builtin's row in `docs/formats/rules/rules-world-api.md` | MK14 | on the fake game a script shows a flag return in blue and hides it; the seventeenth is a script error; a host and a client hold equal lists after a tick; a client that runs no script draws from the cue |
| MK16 | **A spawn's use**: a starting location's `Respawn` or `Start` as document data, the Properties row, the spawn choice that reads it | S | waits for the owner's answer ("Not verified") | MK10 | a start-only point is not chosen for a respawn on the fake game; the marker draws the use |

MK10 and MK11 start together. MK12 and MK13 follow both and touch no
file in common. MK14 follows MK13, which it shares a file with; MK15
follows MK14.

## Evidence

- **C** Halo 3's holograms by game type and its hill in play; Reach's
  typed cylinder and box boundaries and its initial spawn and respawn
  point: [notes/forge-prior-art.md](../../extensions/forge/notes/forge-prior-art.md).
- **Code** The marker set, the area, the drawers and the walls a
  script shows: the paths in [gametype-markers.md](gametype-markers.md).
- **Tags** The retail hill's shader, bitmap and template, and its one
  user, the multiplayer globals tag: an `h2 tags extract` of the retail
  disc (`maps/shared.txt`, `maps/lockout.txt`; the asset index).
- **Code** The hill's and CTF/Assault's material strips:
  [native-particles.md](../../engine/native-render/objects/native-particles.md);
  the hill strip's callbacks, ring, colour and writer, read with
  `h2 disasm` ("The retail hill strip").
- **Tags** The hill shader's pass, states and combiners: `h2 shader
  lockout 'multiplayer\hill\hill'`.
- **Design** The parts, the icons, the two forms, the wall's look, the
  two shapes, the area states, shown in play and its defaults, the overlay.

## Not verified

- The hill strip: what `transparent_simple_world` does to the colour and the coordinate
  (ours passes them through); the alpha test's reference, which the pass
  does not set (ours uses 0); what the colour's team-game test and the
  player byte `+0x88` are (ours draws the script's team colour); and
  that the scroll's game ticks and the
  render clock ours uses for both the scroll and the animated constants
  agree. A capture of a retail King of the Hill round beside ours on
  Lockout and Ascension settles the look.
- The hill's ring: ours groups flags by type and identifier, where Halo 2
  rings only identifier 0 and reads identifier-1 flags of the type for
  the heights alone; ours leaves the identifier-1 flags out of the
  heights. The strip's eye fade takes the ring's mean and farthest point,
  where Halo 2 takes the flags'. The bots' own hill test
  (`bots::objective::zones::first_hill`) still uses the flags' hull.

- The radius within which the retail engines score a flag capture and
  arm a bomb. Until it is read from the image, a capture plate and a
  plant zone on a retail game type draw `Area::plate()`, which may be
  larger or smaller than the engine's test; a scripted game type scores
  the drawn area.
- Whether the game should tell a round-start spawn from a respawn point
  at all. Halo 2's starting locations make no such difference that this
  repository has read; MK16 is built only if the owner wants it.
- That the icons read at 60 world units with the distance scale, and
  that the dimmed edit-only parts leave the play form clear: a
  `markers.render` sheet in both forms, then a Forge session.
- That a play form does not confuse a retail game type's own markers
  (the flag's navpoint, the hill's): a match of each on a Forge-made
  map.

## Related

- [gametype-markers.md](gametype-markers.md): the set, the areas, the
  drawers and slices MK1 to MK9.
- [forge-blockout.md](../../extensions/forge/forge-blockout.md): the ghost of a pending piece
  uses the same pass.
- [forge-editing.md](../../extensions/forge/forge-editing.md): the object menu and Properties.
- [rules-world-api.md](../rules/rules-world-api.md): zones and the show channel.
- [firefight.md](../firefight/firefight.md) and
  [game-types-without-carriers.md](../rules/game-types-without-carriers.md):
  the labels of the Firefight and Siege points.
