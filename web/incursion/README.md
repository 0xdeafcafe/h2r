# Incursion facility lab

The lab previews arrangements of selected BSP faces in a WebGL 2 browser. It
runs independently of Live, Studio and the game. It never writes to the maps.

## Open a preview

With the [web dependencies](../README.md#running) installed, run from `web/`.

```sh
bun incursion/build.mjs "$TMPDIR/Incursion.html"
```

Open the file and use **Link meshes** to select your Studio `geometry.read`
JSON documents. A box outline means no matching source is loaded. Each solid
surface comes from a selected source face. The viewer tints material slots
by game because these documents lack texture coordinates, images and baked
lighting. **Cutaway** culls back faces so you can look into enclosed rooms.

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

- Seed 1493 starts with Halo and Danger Canyon. **Building style** groups maps by architecture and materials. The default classic metal group includes Assault on the Control Room. Choose **Mixed styles** for cross-game combinations. The exterior
  and interior controls choose the first two source maps. These roles express
  design intent. A cut from an outdoor map may itself be indoors.
- Change the source pool, route shape, section count or connector length.
  One world unit is 3.048 m. Press Enter to apply a seed. **Generate layout**
  rolls a new seed when the controls match the current proposal.
- Click a numbered section to isolate it or swap it while keeping the other
  pieces. Placement and joins are recomputed. Changing the seed or source
  filters releases the choices. The history arrows revisit earlier layouts.
- **Save JSON** records the source IDs, selected face ranges, placements and
  connections. **Open** regenerates and checks the recipe. The camera button
  saves a PNG of the viewport.

## What the checks cover

`catalogue.json` records measurements from Studio's non-destructive
`bsp.mesh.snip` copies. The 246 selections include flat surfaces and oversized
pieces. The size and face filters in `layout.mjs` admit 180 for automatic
placement across 18 maps.

| Source | Maps |
|---|---|
| Halo 1 | Halo, Danger Canyon, Assault on the Control Room, Infinity, Death Island, The Silent Cartographer, Gephyrophobia |
| Halo 2 | Relic, Lockout, Sanctuary, Colossus, Coagulation, Delta Halo |
| Halo 3 | Valhalla, Cold Storage, Construct, Guardian, Sandtrap |

The generator places disjoint horizontal bounds. New proposals rank candidate
cuts by width, height, area fraction and flatness and align their thresholds.
The measures in `door-measures.json` come from boundary cycles of each selected
face set matched to Studio's cap centers and corner counts. Earlier recipes
without `fitDoors` retain the original center alignment.

**Door shapes** overlays the linked boundaries in a common plane at one scale.
The count covers close outline pairs in this placement. The diagnostic requires
opposing normals within roughly 6° of the route axis, rim depths within 0.02
world units of their plane and a maximum bidirectional vertex-to-edge distance
of 0.05 world units (about 15 cm). This approximation can miss obstructions
between samples. Missing geometry cannot pass the comparison.

The route grows one piece per connection, so it cannot close a loop.
A requested route shape is a preference. Amber guides show proposals. A null cap in a recipe
means that end needs an opening. Even an aligned pair of centers can have
different cross sections, floor heights or obstructions.

**Studio checks** replays the measured placements of 12 same-BSP assemblies
that passed Studio's isolated collision crossing sample. Seven use repeated
copies of one junction. The viewer shows the original faces without the
temporary sealing caps. Custom layouts do not run the Studio weld, collision,
navigation or gameplay checks. They cannot be loaded as playable maps.

Run the layout tests with Node 22.12 or newer.

```sh
node --test incursion/layout.test.mjs
```
