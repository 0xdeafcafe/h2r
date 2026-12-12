# Vibey lighting: shadows from local lights

Status: Built; the live check is pending. The renderer chooses up to four cones of its own, including cones the content flagged no-shadow (`cone_shadows`), and draws each shadowed under Vibey lighting with Shadows Ultra.
Code: `crates/engine/native-render/src/cone_shadows.rs` (the choice), `crates/engine/render-bridge/src/native_lights/chosen.rs` (`beyond_guest` marks the chosen cones), `crates/extensions/game-render/src/native_lights_glue/host.rs` (`cone_sequence`, `shadowed_light`) and `host/shadow.rs` (the sequence's parts), `crates/engine/native-render/src/frame_graph.rs` (`FrameOp::OnCones`, `FrameOp::Cone`, the counters). Tests: `cone_shadows.rs`, `chosen.rs`, `tests/world_layers_gpu/frame_graph.rs`.
Switch: none of its own. Lighting Dynamic (`H2_LIGHTING=dynamic`, listed in [switches.md](../../../runtime/switches.md)) picks Shadows Ultra, so the cones cast under it; with the `shadows` knob forced below Ultra they do not (`render.param {"name":"shadows.source","value":3}`; [graphics-options.md](../post/graphics-options.md), "Internal knobs").

The section "Shadows from local lights" of [vibey-lighting.md](vibey-lighting.md) is the summary; this page is the design and what is built.

| Rule | Value |
|---|---|
| Who casts | cone lights, whatever the no-shadow flag says; sphere lights do not |
| How many | `SHADOW_CAP` = 4 shadowed lights a frame, by score |
| Flashlight | the view's own flashlight holds a slot while it is on |
| Tile size | `shadow_scale` times retail's 512-square level (1024 at 1x and 2x, 2048 at 4x), at most 2048; the flashlight's is 2048 at every scale, in the same target 9 |
| Passes | retail's: layer 10 into target 9, layer 11 with the Sharp edge, then 14, 12 and 13 |
| Which are drawn | every lit cone: the lights Vibey draws itself, the guest's own shadowed lights, and the cones the guest drew unshadowed (the flashlight among them), whose unshadowed pass the frame graph drops |

- **Why cones only.** A cone has one projection, which is what retail's shadow block builds. A sphere needs six maps (2.9 ms for one in the prototype at 4x, [notes/vibey-lighting.md](../notes/vibey-lighting.md)), and nothing in the record describes shadows from a muzzle flash.
- **Why the flag is ignored.** The demo's lamps and headlights cast again (target look, items 5 and 6). It is a render-thread choice about a scene; no tag or guest memory changes.
- **Casters.** The guest's list for a light the guest shadowed. Otherwise the renderer gathers the instances and cluster parts inside the cone. The level casts here; open meshes are no trouble for a map.

## The guest's shadowed lights

```mermaid
flowchart LR
  A[guest clears a D24S8 level] --> B[casters drawn into it]
  B --> C[receivers compare against it]
  A -.Vibey graph replays the same commands.-> D[level and colour levels at the tile factor]
  D --> E[set_sharp_shadows for each draw that samples a tile]
```

A guest shadow map is a `D24S8` depth level not of the frame's size. In Vibey mode the graph replays the guest's commands in the same order. It draws the level and the colour levels bound with it at the tile factor, and turns on `ShaderProvider::set_sharp_shadows` for each draw that samples a tile. Every other draw is the guest's, byte for byte (`guest_draw_pass::tiles`).

- **Where.** On the graph's own attachments, `GuestDrawPass` allocates the level at the tile factor. At render scale the mixed-size private pass keeps the guest-size level, repeats each of its draws and clears into a copy at the tile factor (`ScaledBackend::scene_tile`), and has receivers sample the copy. The display on the guest device's live attachments (`draw_display_on`, `draw_scaled_display_on`) keeps the guest's maps.
- **One tile per light.** A tile is counted at the first caster after each whole depth clear of its level, so `lights_shadowed` is the number of the guest's shadowed lights. Each tile is drawn into its level's own image in the guest's order. The sun's tiles have their own atlas ([vibey-lighting-sun.md](vibey-lighting-sun.md)); moving these into it, drawn ahead of the light pass, waits for the graph to draw both.
- **Refused.** A level that a frame copies, uploads, aliases, seeds from earlier contents, reads in a typed stage or through an earlier frame's view, or binds with a frame-sized attachment cannot be redrawn at another size. It keeps the guest's size and retail's comparison, and `tiles_refused` counts it. So does a tile sample that fell back to the guest-size level (a stale copy at render scale).

## The shadowed cones

`cone_shadows::choose` takes each view's lit lights from `light_choice::choose` ([vibey-lighting-lights.md](vibey-lighting-lights.md)).

- **Which.** A light whose effective volume is a frustum (shape code 2) with a finite apex, axis and far extents. A sphere, another projected shape and a host light do not cast. The no-shadow bit (definition bit 3) is read only to count it.
- **Order.** In a view: its own flashlight (definition bit 5) first, then the lights the guest shadowed, then the rest in the lit order, which is score order. The `SHADOW_CAP` slots are shared between the views of split screen as the lit lights are (`slot_caps`: three views take 2, 1 and 1). A second record of a view is chosen alike, shares the first's tiles and is counted once.
- **Whose tile.** A light the guest shadowed keeps its own replayed tile and keeps its shadow past the cap, since the guest draws it whatever the renderer chooses. Every other chosen light gets a slot of the choice, and draws its own sequence in target 9 as the guest's lights do; there is no shared atlas, so a slot is a place in the order and no rectangle. A cone the guest drew unshadowed is a candidate like the rest, and the flashlight of it takes slot 0.
- **Tile size.** A frame that shadows cones makes target 9 at least `FLASHLIGHT_FACTOR` (4) times the guest's 512, so 2048 texels at 1x. A cone's caster run draws in a square of that target, `tile_edge` texels across (`tile_map`; `Tile::map` in `host/shadow.rs`): `shadow_scale` times 512 for an ordinary cone (a quarter of the target's sides at 1x and 2x) and 2048 for the flashlight (`Tile::of`, the view's own light). The freeze takes the same square. The projection is in clip space, so the viewport's size does not change it. The frame hands the edges to the stages as `ExternalAttachments::tile_edges`, `[0, 0]` in a frame that shadows no cones, which leaves the guest's own map size. At 6x the square is 341 guest texels, 2046 of the 2048.
- **Projection.** The volume's origin is the frustum's apex. The far centre is the light's position plus the axis times the far depth, and the far extents are half the width and height there (`Cone::of`, `Cone::rows`). The sequence's shadow block is the light's own `frame_scene::LightProjection`, which extraction made for it (`host::shadow::projection`); a light without one is counted in `cones_kept`.
- **Casters and receivers** are the guest's shadowed light's groups (`host::shadow::parts`): the structure and the open view's objects its sphere meets, the owner's bits set by the definition's bits 11 to 13. `cone_shadows::casters` and `receivers` give the cone-exact sets (the owner and an instance whose sphere holds the apex do not cast).
- **Counters.** `cones_shadowed` (the renderer's own cones), `cones_flagged_off`, `flashlight_shadowed`, `shadows_over_cap` and `cones_refused` (a lit frustum that makes no projection) come from the choice in the walk. `cones_drawn` counts the cones whose sequence the frame carries and `cones_kept` those left unshadowed because the sequence could not be built (constants, projection or a part loading). A cone with no caster is neither. All seven are zero unless Vibey lighting and Shadows Ultra are both set.

### Drawing

`native_lights::chosen::beyond_guest` sets the shadow byte on each lit light the guest did not draw that `cone_shadows::view_shadows` picks, as the choice does for a view's share of the four slots. `chosen::guest_casts` gives the handles of the guest's own unshadowed cones that it picks (the flashlight first), and `Glue::frame_light_items` builds their sequence too, the guest's unshadowed pass taking `Cones::Unshadowed` as the others' do. `Glue::cone_sequence` builds the sequence of each such light, as the guest's shadowed lights are built (`Glue::shadowed_light`): the casters into target 9, the map frozen as its D24 bits, layers 11 and 14, then layers 12 and 13 with the shadowed constants. Every op and stage of the sequence is taken in Vibey frames with Shadows Ultra alone (`FrameOp::OnCones` around its binds and clear, `Stage::cones` on its passes). The light's unshadowed draw is `Cones::Unshadowed`, taken in the other frames; for a guest cone it is the guest's own pass (every lighting), dropped in Ultra frames alone. A frame under Retail, or Vibey with Retail or High shadows, records no op of the sequence, and `sim.hashes` and the scene's hash do not move with the row.

A cone the sequence cannot draw (no constants or projection, a part loading, a part with auxiliary depth) is named once by `gap::once` and draws unshadowed; one with no caster draws unshadowed as the guest's passes drop the shadow byte (`0x0003119b`).

Tests: `a_no_shadow_cone_casts_and_a_sphere_does_not`, `four_slots_by_score`, `the_flashlight_holds_a_slot`, `the_guests_shadowed_lights_keep_their_tiles`, `split_screen_shares_the_slots`, `the_projection_spans_the_cone`, `the_owner_does_not_cast_in_its_own_light` and `a_views_shadows_from_its_slice_match_the_frames` (`cone_shadows.rs`); `a_no_shadow_cone_beyond_the_guest_casts_and_a_sphere_never_does` and `the_scene_keeps_its_lights_unshadowed` (`render-bridge/src/native_lights/chosen.rs`); `a_no_shadow_cone_shadows_the_ground_in_vibey_and_not_in_retail` and `a_guests_flashlight_is_shadowed_in_ultra_and_not_drawn_unshadowed` (`tests/world_layers_gpu/frame_graph.rs`: the walk's gates and counters with an invented sequence; the second for a guest-drawn flashlight in slot 0); `a_tiles_map_is_its_edge_of_target_9` and `tile_edges_follow_the_shadow_scale` (`cone_shadows.rs`); `render_scale::vibey_tiles_give_a_replayed_shadow_the_sharp_edge` and the plan's tests in `tiles.rs` for the guest's own tiles.

### In VR

Nothing here reads a view camera: the choice follows the lit order ([vibey-lighting-lights.md](vibey-lighting-lights.md), which a headset view scores through its eyes), each cone's map is its own projection (`host::shadow::projection`), and its casters and receivers are the sphere's. Both eyes draw the same sequence under their own rows ("VR: two eyes" in [vibey-lighting.md](vibey-lighting.md)).

## Not verified

- On a tick with a shadowed light, the Vibey capture differs from retail's only within eight pixels of retail's shadow edges, `vibey.tiles` and `vibey.marks` have draws, `lights_shadowed` is one per shadowed light and `tiles_refused` is 0.
- A lamp placement and the flashlight cast in the Vibey capture with Shadows Ultra, in both eyes in VR (the live check in [vibey-lighting.md](vibey-lighting.md), "VR: two eyes"), with `cones_shadowed` and `cones_drawn` above zero and `cones_kept` zero.
- That a cone's sequence draws its shadow on the ground and the objects in a game frame: the walk test uses an invented sequence.
- The flashlight's 2048 tile and the ordinary cones' 1024 tiles together in one target 9 at 1x: `render.capture` of the two shadows, and `render.frame` with the flashlight on showing `flashlight_shadowed` 1, `cones_drawn` above zero and `cones_kept` zero.
- The flashlight frame at 4x with all of the mode's passes: the worst case the budget must hold.

## Related

[vibey-lighting.md](vibey-lighting.md), [vibey-lighting-lights.md](vibey-lighting-lights.md),
[vibey-lighting-sun.md](vibey-lighting-sun.md), [native-shadows.md](native-shadows.md),
[notes/vibey-lighting.md](../notes/vibey-lighting.md).
