# Extract

Status: Built. A structure's lightmap UVs are not written.
Code: `crates/apps/studio/src/app/extract.rs` (`Options`, `App::extract_*`), `app/extract/{sound,wav,model,bitmap,structure,data}.rs` (a kind each), `ui/screens/extract/` (the page), `api/extract.rs` (`extract.plan`, `extract.run`), `crates/apps/studio-proto/src/extract.rs` and `crates/apps/studio/src/extract_cli.rs` (`h2 studio extract`), `crates/apps/cmd-live/src/live_models.rs` (`write_glb`, `pieces`, `pose_mesh`). Tests: `ui::screens::extract`, `app/extract_tests.rs`, `app/extract/wav.rs`, `api/tests/extract_tests.rs`, `crates/apps/studio-proto/src/extract.rs`.
Switch: none.

**Tag > Extract** opens a page of the strip that writes tags of the map
in front (the open level, or the map the Tags tool browses) out as
standard files: WAV and FLAC, glTF 2.0 and OBJ, PNG and DDS, JSON and CSV.
It reads the user's own disc and maps through the readers Studio already
has, so a file holds what Studio shows. Nothing it writes goes into the
repository.

With no level open, **Picked** offers **Choose a level**. The Tags pane
keeps its search and kind filter. With a level open and no picks, **Find tags**
focuses the search. **Written** keeps the last run visible.

```text
 [Picked 2|Written 0] | [Extract] | Pick all shown | Clear picks
+---------------------+------------------------------------+----------------------+
| Tags                | 3 files to extract                 | Properties           |
| [find    ] [kind v] | v blaster               2 files    | v Destination        |
| v Sounds 1 of 12    |     blaster.r0.p0.wav              |   [folder path]      |
|  x blaster    sound |     blaster.sound.json             |   [Choose...] [Show] |
| v Models 1 of 4     | > rifle                 1 file     | v Sounds        WAV  |
|  x rifle     weapon |                                    |   FLAC  [ ]  JSON [x]|
|    crate    scenery |                                    | v Models             |
+---------------------+------------------------------------+----------------------+
| Space picks a tag. E writes the files. Choose formats in Properties.           |
+---------------------------------------------------------------------------------+
```

| Key | Does |
|---|---|
| 1, 2 | Picked: what each tag will write. Written: what the last run wrote |
| F, K | Find a tag. List the next kind alone, and after the last all of them |
| A, X | Pick all shown. Clear picks |
| E | Extract |
| O, R | Choose the next destination. Reveal the folder for the current view |
| Up, Down, Space | Goes along the tags, picks one or lets it go |

## How it works

```text
pick ──► Options ──► App::extract_plan_item ──► files it would write   (extract.plan)
                 └─► App::extract_start ──► App::extract_tick, a tag a frame ──► Written rows
                                                 └─► a structure, on a thread ──┘
                 └─► App::extract_item (extract.run, synchronous)
```

1. **Pick.** The left pane lists every tag of the map that Extract writes,
   by kind and name, with how many of each are picked. A press toggles a tag, and
   Shift picks all from the last one pressed. Drag a box over the listed
   tags to pick them. Shift adds to the picks and Cmd/Ctrl toggles them.
   Rows show each tag's name and the tag type in lowercase. Repeated names of one type also show
   the parent folder. Point to a tag for its full path. The pane counts picks
   hidden by the current filters. **Pick all shown** takes everything the search and the kind leave, and a tag's menu everything of
   its kind. The search takes words of the path, so a folder is its words
   (`weapons rifle`). The picks are of one map: another in front starts with
   none.
2. **Plan.** `App::extract_plan_item` reads each tag (its permutations,
   variants, images) and names the files without writing them. **Picked**
   lists them under each tag, read a few a frame and read again when the
   folder, an option or a tag changes (`screens/extract/files.rs`).
   Properties shows the next destination and options for picked kinds only.
   A destination under the home folder starts with `~`. A long path keeps
   its end visible and opens for editing when pressed.
3. **Run.** **Extract** queues the picks (`App::extract_start`).
   `App::extract_tick` writes one tag a frame, called from the frame loop
   in `ui.rs`. A structure takes seconds, so a thread reads and writes it
   (`App::extract_away`) and the next tag starts once its row is in. Output
   has a row for the run and how far it is, and the status bar shows it
   (`App::extract_progress`, [activity.md](activity.md)). A press there
   opens this page, and a press on the page's own cell opens Output.
   **Cancel** clears the remaining queue and discards an unfinished
   structure result. The files of tags already written stay in place.
   **Written** counts files and keeps the run's folder above the results.
   The result counts tags and files at the right of the toolbar, or above the files in a narrow window.
   Each tag's band opens to its relative folders and their files, or a reason
   it failed. File roles line up before the reveal buttons. Point to a file for
   the full path and press to reveal it.
   Changing Destination leaves these results and their folder intact.
   `extract.run` with `show: true` opens Written with the same picks and options.
4. **Paths.** A tag writes under its own path in the output folder:
   `objects\weapons\rifle\rifle` becomes `<out>/objects/weapons/rifle/rifle.*`
   (`base_path`). The default folder is `<data>/extract/<map>`.

| Kind | Groups | Read by | Files |
|---|---|---|---|
| Sound | `snd!` | the audition's decoder (`App::sound_info`, `App::sound_clip`) | `<stem>.r<range>.p<perm>.<name>.wav` (sound-edit's `Wave::to_wav`), `.flac` beside it, `<stem>.sound.json` |
| Model | `mode`, `hlmt`, `bipd`, `vehi`, `weap`, `scen`, `bloc`, `eqip`, `mach`, `ctrl`, `garb`, `ssce` | the Model tab's resolve (`model_view::resolve`), `RenderModelGeometry`, the player's `Chain` | `<stem>.glb`, `.obj` and `.mtl`, `<stem>.textures/*.png`, `<stem>.materials.json`, `.collision.glb`, `.physics.glb` |
| Bitmap | `bitm` | `tags::DecodedTag`, `assets::decode_image` | `<stem>.png` (or per image), `.dds`, `<stem>.bitmap.json` |
| Structure | `sbsp` | the structure export (`structure_import::level::export`), as `structure.export` | `<stem>.glb`, `.obj` and `.mtl` |
| Strings | `unic` | the locale tables (`tags::localization`), as `strings.list` | `<stem>.strings.json` or `.strings.csv` |
| Scenario | `scnr` | `scenario_edit::Scenario::read`, `scenario.get`'s fields | `<stem>.placements.json` |

### Sounds

Each permutation of each pitch range becomes a 16-bit WAV at its own rate
and channel count. A FLAC beside it, when asked, holds the same samples
in verbatim frames: lossless, not compressed (`app/extract/wav.rs`, the
only FLAC writer in the repository). The JSON sidecar has the header
(rate, encoding, compression, class, flags), the playback row and each
permutation's file, name, frames, length, gain and skip fraction.

A permutation's import name (`Gestalt::import_name`, the file it was made
from) follows its numbers in the file name: `blaster.r0.p2.fire_3.wav`.
The numbers stay, since two permutations can have one name. A character a
file system refuses is `_` there, and the sidecar has the name as the map
does, with the pitch range's. A map without the text leaves the name out.

### Models

A model resolves as the Model tab resolves it: an object to its `hlmt`,
an `hlmt` to its render model and graph, a `mode` to itself and the
first `hlmt` that uses it. The render model is cut into drawn pieces and
written by Live's glb writer (`cmd_live::live_models::write_glb`), so a
glb here is built as Live's models are.

- **Sets.** A set is one mesh: per region, the permutation its variant
  draws (the likeliest the render model has), else the region's first,
  as the game draws. Each written variant is a set. A model without
  variants is one set, `default`. A variant's explicit hide (string ID
  zero with runtime permutation index −1) is passed over: the set keeps
  a part for that region, where the game and the
  [Model tab](model-tab.md) draw none.
- **Files.** With **One file, a node each**, one glb holds a node per set,
  each skinned to the one skeleton. With **A file each**, a set writes
  `<stem>.<set>.glb`.
- **Skeleton.** The render model's nodes are the skin's joints
  (`joint_<node>`), in the rest pose, with each vertex's four node
  weights as JOINTS_0 and WEIGHTS_0.
- **Markers.** Each marker is an empty node `marker_<name>` (`_1`, `_2`
  for repeats) under its joint.
- **Animations.** The model's graph and the graphs it inherits from are
  read by the Model tab's player (`app/anim/player.rs`, `Chain::sample`),
  a frame at a time at 30 frames a second. An overlay adds its change from
  its first frame to the rest pose.
- **Materials.** A shader's look is Live's (`material_look_for` over its
  decoded maps): a base colour, an emissive map, a metallic-roughness map
  from the specular mask and the change-colour mask, embedded in the glb.
  The same maps are PNGs under `<stem>.textures/`, and
  `<stem>.materials.json` has each shader's path, template, bitmaps and
  tag fields.
- **Labels.** The mesh is named after the tag; joints, markers and sets
  after their names in the tags. `asset.extras` holds the tag, the render
  model, the up axis and the scale.
- **Collision and physics.** The `hlmt`'s collision and physics models,
  read by their OBJ writers (`Collision::to_obj`, `PhysicsModel::to_obj`),
  become `<stem>.collision.glb` and `<stem>.physics.glb`, a node per
  region, permutation and BSP (or polyhedron).
- **Frame.** Y up (glTF's) turns the game's `(x, y, z)` into
  `(x, z, -y)`; Z up keeps the game's axes. Metres scale by 3.048 (a
  world unit is ten feet); world units keep the game's numbers. Points,
  normals, joints, markers and clip frames all move together
  (`model::reframe`).
- **OBJ.** One `o` per set, `usemtl` per material and `<stem>.mtl`
  naming the PNGs. UVs are flipped to OBJ's bottom-left origin.

### Bitmaps

Each image's base mip is a PNG. A bitmap of one image is `<stem>.png`;
otherwise frame `f` of sequence `s` is `<stem>.s<s>.f<f>.png`, and an
image in no sequence is `<stem>.i<n>.png`. A cube map writes six faces
(`.px`, `.nx`, `.py`, `.ny`, `.pz`, `.nz`) or one cross: four faces
across (-X, +Z, +X, -Z) with +Y above and -Y below +Z. A volume writes a
PNG per slice. The DDS, when asked, is uncompressed 32-bit BGRA with every
decoded mip, and its cube or volume flags. `<stem>.bitmap.json` has each
image's size, format, kind, sequence, frame and files.

### Structures

A structure BSP is one glb: a mesh per cluster (`cluster_<i>`) and per
rigid placed instance (`instance_<i>`), each shader a material named by its
path. With **Materials** on, a material's picture is the shader's base map,
embedded; a shader without one adds a note. **Collision** adds the
`collision` and `portals` meshes, whose materials carry the surface's and
portal's flags in their names. **Up** and **Units** are a model's. With
glTF's frame and metres it is the file `structure.export` writes, which a
mesh import reads back ([structure-import.md](structure-import.md)).

The OBJ beside it has the same meshes and material names. Its `.mtl` names
no pictures: they are in the glb. The BSP must be one the map's scenario
names.

Each glb and OBJ of the disc's geometry, a structure's or a model's, says it
was built from the player's disc: the glb in a chunk other programs skip, the
OBJ in its first line, a comment. A map or a model made from it says so too,
and stays on the player's machine
([structure-pack.md](structure-pack.md#built-from-your-disc)). The `.mtl` has
no geometry in it, and no mark.

### Strings and placements

A `unic` writes each key's id, name and text in every language: JSON, or
CSV with a column per language. The map's scenario writes every placement
block (scenery, vehicles, weapons, starting locations, netgame flags ...)
with each entry's fields, as `scenario.get` answers them. A scenario other
than the map's own is refused.

## Interfaces

| Option | API key | Values | Default |
|---|---|---|---|
| FLAC beside each WAV | `flac` | bool | off |
| Sound JSON | `sound_json` | bool | on |
| OBJ | `obj` | bool | off |
| Variants | `variants` | `"all"` or names | all |
| Variant files | `variant_files` | `nodes`, `separate` | `nodes` |
| Regions | `regions` | `"all"` or names | all |
| Permutations | `permutations` | `variant`; `each` (a set per permutation, `<region>/<perm>`); names (per region, the first it has) | `variant` |
| LODs | `lods` | `finest`; `all` (a set per distinct level, `<set>/lod<k>`, 5 the finest) | `finest` |
| Materials | `materials` | bool | on |
| Skeleton | `skeleton` | bool | on |
| Markers | `markers` | bool | on |
| Animations | `animations` | `false`, `"all"`, names | `false` |
| Collision, physics | `collision`, `physics` | bool | off |
| Up | `up` | `y`, `z` | `y` |
| Units | `units` | `metres`, `world` | `metres` |
| Cube maps | `cube` | `faces`, `cross` | `faces` |
| DDS | `dds` | bool | off |
| Strings | `strings` | `json`, `csv` | `json` |

`obj`, `materials`, `collision`, `up` and `units` hold for structures as
for models. The page sets the same options; its Variants, Regions, Permutations and
Clips fields take comma-separated names, `*` for each permutation
(`Extract::read_lists`). The
agent API is `extract.plan` and `extract.run`
([agent-api.md](agent-api/agent-api.md#extract)).

Structures and models are not written from a map that holds something
[built from your disc](structure-pack.md#built-from-your-disc).

## From the command line

```sh
h2 studio extract lockout --kind bitmap --search metal --out /tmp/metal
h2 studio extract lockout --tag 'snd!:sound\weapons\rifle' --option flac --plan
h2 studio extract maps/example.map --kind scenario --json
```

No window opens and no Studio needs to run: `h2` starts `h2studio
extract`, which opens the disc (`--disc`, `$H2_DISC`, else
`disc/halo2.iso`), a `--folder` of maps or the folder of a `.map` path,
browses the map and calls `extract.run` in its own process
(`studio::extract_cli::answer`). The files are the ones the page writes.
`--plan` calls `extract.plan` and writes nothing.

| Flag | Param |
|---|---|
| `--tag`, `--kind` (each again for more), `--search` | `tags`, `kinds`, `query` |
| `--out` | `out` (default `<data>/extract/<map>`) |
| `--option key`, `--option key=value` | one key of `options`; names are comma-separated |

Files are listed on stdout, one a line; notes, skipped tags, failures and
the count go to stderr. The exit status is 1 when a tag failed. `--json`
prints the API's answer. The map is read as the disc has it: packages'
changes are not laid over it, as they are in a running Studio.
`h2 studio extract.run` calls a running Studio instead, and `h2 extract`
copies the disc's own files.

## Rules and limits

- A tag of a group no kind covers is skipped, with why.
- A run is one at a time; `extract.run {wait: false}` and **Extract** are
  refused while one is under way.
- A sound whose every permutation fails to decode is an error; one that
  fails alone is a note.
- Separate parts of a vehicle (turrets) are not split out: the model is
  one skinned mesh per set.
- A structure's lightmap UVs are not written: the export's scene
  (`structure_import::scene::Mesh`) has one set of coordinates, the base
  map's. A placement that is not rigid is left out, with a note.
- `h2` itself does not link Studio: `h2 studio extract` needs `h2studio`
  beside it, as `h2 studio` does.

## Not verified

- Retail models, sounds, bitmaps and structures: the tests use invented
  maps only.
  How Blender and other glTF readers show retail skins, overlays and
  change-colour maps is not checked.

## Related

- [Model tab](model-tab.md): the resolve, picks and player Extract reads through.
- [live-art-models.md](../../live/live-server/art/live-art-models.md): Live's glb writer.
- [activity.md](activity.md): the status bar's work.
- [frame.md](frame.md#pages-and-focus): pages of the strip.
