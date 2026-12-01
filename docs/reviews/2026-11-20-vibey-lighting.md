# Vibey lighting review: the design against the 2003 system and against FrameScene

Review of 2026-11-20. Frozen: later work is in
[vibey-lighting.md](../rewrites/native-render/lighting/vibey-lighting.md) and the code.

Status: independent review, 2026-11-20, of vibey-lighting.md as it stood at
`00dd7430f`. Nothing was built or run for it. The evidence is the repo's
docs and code named in each finding, the public record collected in
[pstencil-history.md](../rewrites/native-render/post/pstencil-history.md), and one public
repository read as reference on the day (Sev's shadow shaders, recorded in
[notes/vibey-lighting.md](../rewrites/native-render/notes/vibey-lighting.md)). No leaked build,
source or archive was opened. No game data is on this page.

Labels: **Code** read in this repository at the path given. **P**, **P\***,
**C** as in vibey-lighting.md (a developer's statement, the same through a
secondary quotation, a community finding). **Estimate** arithmetic to be
checked by a measurement.

## The short version

1. **The technique decision is right, and for more reasons than the page
   gave.** Shadow maps, not stencil volumes. FrameScene adds three reasons
   the page could not have had (section 3).
2. **The per-pixel lighting plan is wrong.** It designs a host-side normal
   buffer and a search for each material's normal map. Retail materials
   already carry per-light, per-pixel, bump-mapped diffuse and specular
   passes, and the native renderer already draws them. The cut renderer's
   lighting half shipped; its shadow half and its content did not.
3. **Everything that is built sits on the path that is going away.** The
   Lighting row lives in `d3d::scaled`, which FrameScene slice 6 takes out
   of game views and slice 10 deletes. With Vibey on, the native shadow stage
   stands down today, so the row currently works against "one rendering
   path".
4. **The observer design is superseded.** `FrameScene` is the observer.
5. **Missing altogether:** a budget, a light-count policy, the flashlight,
   weapon and plasma lights, 60 and 120 fps, split screen, and how the hard
   edge is made when a map is coarser than the screen.

## 1. Against what the 2003 system did

What the public record supports, and how the page used it:

| Point | Record | The page |
|---|---|---|
| pstencil was stencil shadow volumes plus per-pixel dynamic direct light, with lightmaps for ambient | Freidin (**P**), Perez (**P**), O'Donnell (**P**) | Right. |
| Whether the E3 2003 demo itself ran volumes | Not settled. Perez: the January 2003 engine is "the graphics engine we went to E3 2003 with" (**P**). Jones fought the Pelican's volumes during demo preparation (**P\***). TCRF: the May builds "seem to feature" volumes (**C**). Lehto: dropped after the 2002 trailer (**P\***). Digsite: "already cut by the E3 demo" (**C**) | The page reads as if the demo's look is the volume renderer's look. It should say the look is the target and the mechanism behind the stage demo is not established. |
| The level's sun shadows in the demo | Halopedia: sharp, and from the lightmap; softened for retail (**C**) | Target item 9 says lightmaps gave ambient only. That is the pstencil plan (Perez), not what the demo is documented to show. The demo's level shadows were a sharper bake, which retail data cannot give back. "Objects only" for the sun is therefore close to what the demo did, not a compromise. |
| Objects self-shadow under the sun | Halopedia (**C**), Staten (**P\***) | Listed as a goal, with no design. Retail's object shadows are a filtered silhouette mask with no depth, so they cannot self-shadow; the design needs a depth map per caster. |
| Lamps and light objects cast shadows; retail keeps the lights and flags the shadows off | Halopedia (**C**), the disc: 1,275 of 1,596 light definitions carry the no-shadow bit (**Code**, vibey-lighting.md "Definition flags read off the code") | Treated as a guest-side "mod" that edits tag data the guest reads. On a renderer that owns its light list this is a render-side choice that never reaches guest memory. |
| Headlights, weapon fire and explosions light the scene | Perez (**P\***), Halopedia (**C**), the Digsite tag set's effect lights (**C**) | No design. The retail engine trims its visible lights hard (a weight threshold, a sort and trim, eight for the first-person pass). MCC's restoration reads dark for the same reason (**C**). This is a light-count policy, and the page has none. |
| "Stencil-like" in the community restoration | The page and pstencil.md say Sev's sharp mode is a single tap | Not so at that repository's head: every variant filters a wide footprint and the sharp one then steepens the result around half coverage (notes/vibey-lighting.md, 2026-11-20). The restoration's hard edge is a filtered edge made steep, which is anti-aliased and hides the map's texel grid. The page's one nearest tap is a different edge: hard, and stepped wherever a map texel is larger than a screen pixel. |

The page's headline, "there is nothing of the cut renderer to switch back
on in the retail game", is half right. No volume path survives (the
stencil census stands). But the light accumulation survives whole: every
lit material has a layer-12 diffuse pass that samples its base map, a
normalization cube and its bump map under a projected or spherical light,
and a layer-13 tangent-space specular pass
(`crates/rewrites/native-render/src/light_look.rs`,
[native-lights.md](../rewrites/native-render/lighting/native-lights.md) "Implementations";
10,137 resolved lists on each of those layers against 16,622 on the
lightmap layer, vibey-lighting.md "Pass taxonomy: the layers"). pstencil.md
already says the `lightaccum_*` names are passes retail ships. The design
never drew the conclusion.

## 2. Against FrameScene and the native renderer

| Part of the page | State | Why |
|---|---|---|
| "The Lighting setting": scaled shadow copies in the view, `shadow_scale`, `follow_lighting`, `LightingAb`, `H2_BOOT_GFX_SHADOWS`, `H2_BOOT_GFX_LIGHTING_AB` | Built, on a path with an end date | All of it is `crates/platform/d3d/src/scaled.rs` and its tests. [framescene.md](../rewrites/frame-scene/frame-scene.md) section 8.3: from slice 6 the scene is drawn once at the display scale and there is no reference copy; section 11 deletes `scaled.rs` in slice 10. |
| The same row, today | Works against the native stage | native-shadows.md, "Rules and limits": "Scaled and Vibey display copies and interpolated replay use the original renderer." Turning Vibey on moves shadowed lights back to D3D draws. |
| `PixelOptions::hard_shadow` (`crates/formats/shaders/src/psh/shadow.rs`) | Survives | It is an option of the pixel translator, which the native light and shadow passes also go through (`native_render::program::translate_pass`). |
| "Phase 0 findings" | Survives, and is the most used part | Cited by the native lights, shadows, world and water pages and by `engine::points`. It is reference material sitting inside a design page. |
| `engine::render` record views, `tags::effects::light`, `h2 lights`, `shadowlab` | Survive | None depends on the D3D path. |
| "Where it runs" (reference and view) | Stale | There is one copy after slice 6. |
| "What the view needs to know" and the observer rules | Superseded | Extraction (`crates/rewrites/scene-extract`) reads guest memory once on the sim thread into `FrameScene`; cameras, instances, node matrices and parts are in it now (`crates/rewrites/frame-scene/src/scene.rs`), lights and shadow maps join in FrameScene slice 3. Most of the table's "needs" are answered by code that exists. |
| "Lighting: per-pixel, from the lights" (a host buffer of position and normal; skip the guest's light draws by pass tag; substitute) | Wrong | Section 1. The replacement of the guest's light pass is FrameScene step 5, a whole-call replacement, not a per-draw skip. |
| Risk 3, "material coverage" (finding the normal map of 165 templates) | Not a risk | The material's own light pass binds its bump map. |
| The acceptance test (guest memory digest and D3D return trace, off against on) | Stale | The gate is `sim.hashes` ([agent-api.md](../extensions/agent/agent-api.md)). A stronger statement is available: the scene itself can be the same with the mode on and off. |
| The phase table with efforts in weeks and "Done" rows | Against docs-style | A phase diary on a design page. |
| Prototype timings | Narrow | One run on an M1 Max, flat shaded, unposed models, 640x480 times 4, with map edges that grow with the scale. The target is an M3 at 4x of the game's size. Nothing was measured in a frame. |

## 3. The technique, challenged

pstencil.md's four reasons for maps hold (measured cost, open meshes, the
look, the authors' own record). The case for volumes was tried again with
the renderer as it will be:

- **Blended frames.** At 60 and 120 fps the renderer draws poses blended
  between two scenes (framescene.md, section 7). A shadow map is the caster
  drawn again with the vertex program it already has. A volume needs a
  silhouette per light per caster per display frame from skinned
  positions: on the CPU of the render thread, or with an edge mesh that
  skins four positions per vertex. wgpu has no geometry stage.
- **The stencil buffer is taken.** Retail marks the scene's stencil with
  modes that write 0 or `0xff` over whole draws ("Stencil: every use,
  named"), and typed parts carry those marks (`PartFlags`). Counting
  volumes need the buffer to themselves, so a second depth-stencil at the
  display scale and a depth copy.
- **The content has the passes for maps and none for volumes.** Layers 10
  and 11 have about ten thousand resolved lists each; alpha-killed casters
  punch holes in a map through their own material and would cast solid as
  volumes.
- **The sun is not a light in retail data.** It is baked. Volumes would
  still end in the same multiply over baked light that a map ends in.

What volumes keep: an exact edge at any magnification and no bias. The
answer on maps is density and filtering: fit a map to each caster so a
texel is no larger than a pixel, and make the edge by filtering then
steepening. **Confirmed: shadow maps.** The "volumes for closed casters"
fallback should go; nothing in the record or the prototype asks for it.

## 4. What was missing

- **A budget.** None in milliseconds, and no rule for what gives way.
- **A light policy.** Which live lights are drawn, how many, how they are
  ranked, and which may cast.
- **The flashlight and the first-person light pass.** Retail redraws up to
  eight lights over the first-person view; the page does not mention it.
- **Weapon, plasma and explosion lights.** They are effect-part and
  attachment lights with short lives; the page names them in the target
  look only.
- **Self-shadowing.** A goal with no mechanism.
- **60 and 120 fps, and split screen.**
- **How a picture is checked.** The page's diagnostics are environment
  variables on the D3D path. Pictures are checked with `render.capture`
  and `render.compare`.
- **Where the hard edge comes from when the map is coarse.** A street
  lamp's cone covers far more screen than a map of any size we would give
  it has texels at 4x.

## 5. What to do

1. Stop work on the D3D-path row. It keeps working until its code is
   deleted with the rest of `scaled.rs`.
2. Rewrite the design on the native renderer over `FrameScene`, with the
   scene the same whatever the mode. Per-caster depth maps for the sun on
   objects, retail's own light passes for more lights, retail's own shadow
   layers at a larger size with a steep filtered edge.
3. Start the two pieces that depend on nothing: the static research the
   design still needs, and the edge mode in the pixel translator. Start the
   scene data after FrameScene slice 3 and the passes after slice 6.
4. Budget 3 ms of GPU time at 4x on the M3 (**Estimate**) and measure it in
   the first slice that draws.

The rewritten page has the design, the budget and the slices.
