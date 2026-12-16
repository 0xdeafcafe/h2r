# Incursion valley and facility lab

The WebGL 2 browser preview includes an alpine valley and a lab for inspecting selected BSP faces. It
runs independently of Live, Studio and the game. It never writes to the maps.

## Open a preview

With the [web dependencies](../README.md#running) installed, run from `web/`.

```sh
bun incursion/build.mjs "$TMPDIR/Incursion.html"
```

Open the file directly for **Valley**. The scene works offline without Studio documents.

## Explore the valley

**New valley** changes the seed. Enter a seed and press **Apply** to revisit it with the same relief and conifer density. **Save image** exports the current view without controls.

- **Orbit** uses drag, right-drag and scroll to rotate, pan and zoom.
- **Fly** uses drag to look, WASD to move, Q/E to descend or climb and Shift for speed.
- **Walk** uses WASD to move, Shift to run, Space to jump and E to interact.
  Drag to look or double-click the view to lock the mouse and press Escape to release it.
- **Map** or M opens the terrain survey. Drag to pan and zoom with the wheel or
  the map controls. The arrow shows the current camera. Select a site for its
  elevation, distance, purpose and connections. **Visit** moves the camera to
  the approach. Dashed paths lead to optional discoveries.
- **Pause water** freezes the river and waterfall. Motion starts paused when
  the browser requests reduced motion.

The walking and flight bounds cover 500 × 500 metres. **Meadow** looks up
the alpine river above the falls. **Forest** looks back through the damp
lower valley. **Gauge** places the camera on the downstream span. Two graded
paths connect the banks to the power station, forming a loop.

`valley-plan.mjs` surveys 24 crossings along a winding channel. It weighs
span, bend and grading costs before cutting two level shelves. The higher
outer bank carries the relay. Spans of 38 metres or more get extra bracing.
`landscape.mjs` combines a height field with authored cliff profiles, falls
and instanced vegetation. Moisture changes the vegetation and ground cover
with distance from the river, spray and the shelter of the downstream valley.

`station.mjs` builds the crossing and two power circuits. Both circuits
power the downstream gauge lights. `gauge.mjs` fits landings and instruments
to a span chosen for the river reach.

Start the turbines at the **Intake** and link the **Relay** across the deck.
Read the **Flow gauge** at midspan and transmit from the **Ridge uplink**.
Intake power also lets you charge the **Reserve bank**. Recover the recording
at **Echo cavern** and align the **Broken dial** in either order. The sites
stay open throughout. Regenerating the valley clears local progress.

`network.mjs` surveys each spur for grade, height, backing rock and clearance.
`sites.mjs` lays out functional bays, roof spans, masts and lights from that
survey and the seed. `atlas.mjs` samples the same ground at one-metre intervals
and draws 10 m contours. `river.mjs` projects a reflection for the nearby pool
and animates the falls, ripples and foam. `walker.mjs` integrates acceleration,
gravity and jumps and checks simplified footprints for galleries, trees, large
rocks, instruments and the cave roof. Collision shapes approximate the visible
surfaces. These are local exploration tasks with no live AI encounters.

## Inspect structures and scenery

Open **Structures** to see which sites use [linked documents](#link-a-facility).
Select **Visit** beside a site. Enable **Inspect** and click a surface to see
its source. Linked faces include the BSP face number and material index.
Toggle **Use linked BSPs** to compare the same seed with generated structures.

With the full collection, seven sections occupy five sites. Each section uses
3.048 metres per world unit. `valley-bsp.mjs` fits the same junction from
The Silent Cartographer to both ends of the crossing. It uses the lab's
doorway matching to join two Death Island passages at the reserve and two
Danger Canyon passages at the uplink. The gauge uses Infinity section 07 or
09 as a deck. Missing assemblies use generated geometry. Supports, lights,
consoles and both discovery sites are generated. Walk uses horizontal slices
of linked walls and simplified floor heights.

**Scenery** accepts a separate static, Y-up GLB for conifers and boulders.
Embed the buffers and textures in each file. Choose lightweight meshes for
repeated instances. Trees follow the forest height distribution. Rocks fit
the existing footprint. Models stay in this tab across seeds. Clear either
slot to restore its procedural model. `stream.mjs` allocates nearby scenery
instance buffers and releases distant ones. The terrain, placements and site
state stay resident.

## Check walking routes

**Map → Walk grid** highlights one-metre cells reachable from the crossing
through shared edges. `walk-grid.mjs` samples grades and player clearance in
a strip along each path. **Structures → Save survey** exports site locations,
routes and these cells for the [Studio Director](../../docs/apps/studio/incursion-valley.md).
The survey excludes source meshes and textures. Studio checks local floor
connectivity separately from how the sites fit its existing gorge. Both checks
run offline and leave the running game untouched.

## Link valley materials

Choose **Materials** and link tileable PNG, JPEG or WebP images to **Grass**,
**Moss**, **Rock** and **Metal**. Each slot takes an optional base image and
a detail image up to 8192 pixels on either axis. Set the width of one repeat
in metres for each image and adjust detail strength. Mid-grey is neutral on a
detail map. Detail fades with distance. Ground cover blends by slope, moisture,
trails and water level. Grass projects horizontally. Other surfaces use
three-axis world projection. The Studio documents contain material indices
without the original images or texture coordinates.

The valley uses procedural materials for unlinked slots. The lab retains its
diagnostic colors. **×** clears one layer. Edits carry across seeds in the
current tab. **Save set** keeps the files and settings in IndexedDB for this
browser and origin. Open **Materials** and select **Load** to restore a set.
A different host or port has separate storage. **Remove** deletes a saved
set and leaves the active layers in place. The HTML and layout exports omit
the images.

## Link a facility

Choose **Facility lab** and use **Link meshes** to select your Studio `geometry.read`
JSON documents. A box outline means no matching source is loaded. **Seal ends**
previews dark covers triangulated from unused matched doorways in fitted
rooms. Turn it off to see only the selected source faces. The covers stay
out of exported layouts. The viewer tints material slots
by game because these documents lack texture coordinates, images and baked
lighting. **Cutaway** slices level rooms above their thresholds and hides back faces
on multi-level layouts. Switch it off to see both sides of the source faces.

For automatic linking, point the local reader at your own document directory.

```sh
bun incursion/serve.mjs "$TMPDIR/Incursion.html" /path/to/studio-documents
```

Open the loopback URL printed by Bun. The reader accepts one or more roots and
looks for `<target>.json` directly inside each root or under `<map>/`. The
mesh dialog lists the target IDs. Only matching catalogue entries are available
at the session URL. Stop the reader with Ctrl-C. The HTML and saved layouts
contain no source meshes or textures.

## Try a combination

- **Auto** chooses one compatible building style per seed. **Generate layout**
  switches styles when the settings are unchanged. Pick a specific style to
  keep it across seeds. **Manage** narrows the source pool. **Mixed styles**
  allows cross-game candidates where their openings match.
- **Pick room** opens the gallery. Select a room or junction to keep that
  section first across seeds. The number of ways on the card counts compatible
  openings. The layout title counts the branches actually placed. **Junction**
  favors three or more branches. Other layouts can be shorter when there is
  insufficient space for all the arms.
- Set a maximum section count and choose a route preference. **Direct** favors
  end-to-end distance, **Winding** favors turns and **Compact** favors a small
  footprint. The first and second section settings constrain the source maps.
  The second picker disables maps with no compatible opening. Press Enter to
  apply a seed.
- The lab shows a shorter assembly when it cannot fit the requested count.
  A pool with no compatible pair offers single-section inspection. Some pools
  have only one arrangement, even across many seeds.
- Click a numbered section to isolate it or swap it while keeping the other
  pieces. Placement and joins are recomputed. Changing the seed or source
  filters releases the choices. The history arrows revisit earlier layouts.
- **Save JSON** records the source IDs, selected face ranges, placements and
  connections. **Open** regenerates and checks the recipe. The camera button
  saves a PNG of the viewport.

## What the checks cover

`catalogue.json` records measurements from Studio's non-destructive
`bsp.mesh.snip` copies. The 246 selections include flat surfaces and oversized pieces.
`rooms.json` adds 20 connected selections measured in linked `geometry.read`
documents. The size, face and landmark filters admit 196 selections across 18 maps,
including narrower passages from the room survey. The gallery includes
junctions and larger sections with wall faces and compatible openings.

Five Delta Halo selections carry the source records from Studio's
`bsp.mesh.sealed`. Each records the map, cluster, original pivot,
architectural role and landmark status. The layout picker excludes
landmarks. Older unclassified selections retain the geometry filters.

| Source | Maps |
|---|---|
| Halo 1 | Halo, Danger Canyon, Assault on the Control Room, Infinity, Death Island, The Silent Cartographer, Gephyrophobia |
| Halo 2 | Relic, Lockout, Sanctuary, Colossus, Coagulation, Delta Halo |
| Halo 3 | Valhalla, Cold Storage, Construct, Guardian, Sandtrap |

The fitted layout search in `assembly.mjs` aligns opposing entrance planes,
lateral centers and thresholds with no connector gap. It rejects overlapping
oriented footprints between non-neighbors. Through sections can repeat.
Search is bounded and may miss a longer arrangement. The topology is a tree.

`fit-index.mjs` measures boundary cycles in the Studio selections and matches
them to cap centers and corner counts. It excludes floor openings facing up,
checks for a supporting plane, samples nine clearance points and checks six
floor positions on each approach. Opposed profiles must match within 0.02
world units (about 6 cm) by bidirectional vertex-to-edge distance. Rebuild
the room measurements and `room-fits.json` from the full local collection with

```sh
node incursion/room-survey.mjs /path/to/studio-documents
node incursion/fit-index.mjs /path/to/studio-documents
```

The survey groups triangles by shared edges and rejects non-manifold edges
and incomplete rim cycles. The index retains approaches on a single connected
floor per section. Two surfaces that touch only at a vertex stay separate.
Junctions with matches on every arm can connect to another instance of
themselves. Saved layouts without the room survey use `fits.json`.

Infinity ramps and bridges use measured walking edges in `assembly.mjs`
instead of vertical doorways. **Deck joins** reports these separately.
Deck placement is approximate. Edge alignment does not verify a traversable
route across a section.

**Door shapes** overlays the linked boundaries in a common plane at one scale.
The count covers close outline pairs in this placement. The diagnostic requires
opposing normals within roughly 6° of the route axis, rim depths within 0.02
world units of their plane and a maximum bidirectional vertex-to-edge distance
of 0.05 world units (about 15 cm). This approximation can miss obstructions
between samples. Missing geometry cannot pass the comparison.

Saved proposals without `fitted` retain their original spacing and amber
guides. Those with `fitDoors` use the measurements in `door-measures.json`.
A null cap on a legacy proposal marks an end without an existing opening.

**Studio checks** replays the measured placements of 12 same-BSP assemblies
that passed Studio's isolated collision crossing sample. Seven use repeated
copies of one junction. The viewer shows the original faces without the
temporary sealing caps. Custom layouts do not run the Studio weld, collision,
navigation or gameplay checks. They cannot be loaded as playable maps.

Run the layout tests with Node 22.12 or newer.

```sh
node --test incursion/*.test.mjs
```
