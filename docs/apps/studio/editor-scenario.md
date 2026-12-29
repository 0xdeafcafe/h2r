# The editor for developers: scenario and viewport

Status: Built.
Switch: none.

The Scenario part of the editor: the Maps list, packages, Halo 1 maps, the Map Pack and what the viewport shows. The index is [editor.md](editor.md).

The viewport draws the open map through the game's renderer (`level-frame`, `native_render::Renderer`) with Studio's gizmos, markers and overlays over it; opening a map starts no game ([frame.md](frame.md), "One World").

## Scenario

Opening a map's scenario in the **Browser** (or picking a map on the grid
shown while no map is open) opens it, unless the open map has unsaved edits
(the guard asks). **File > Export > Export map for this game...** opens
[Export level](xbox-export.md#in-the-window) with **This game** selected.
**Choose where to save…** writes a whole `.map` copy (`Action::ExportMap`).
Save keeps its destination.
The base map stays untouched. **Save** writes the edit target's package
(tag edits, level geometry, and the placements as a level document,
[level-document.md](../../tools/scenario-edit/level-document.md); encounters
and a tag change no edit line says, such as a curve's data bytes, are not,
so Save names them as not saved, keeps the map unsaved and opens Export map, `App::save_to_edit_target`) and **Open package...** lists the local packages (each opens as its package
document, as search opens it) and, with a scenario open, the map packages
made for it in `<data>/maps` (scenario-editor.md §5,
[maps.md](../../formats/content/maps.md) §8).

### Properties

The selected placements' fields are in the World's **Properties** pane
([screens.md](screens.md)): `ui/screens/world/properties/placed.rs`, with
`area.rs` for a flag's area and `volume.rs` for a trigger volume. Every kind
draws its rows with the kit ([component-kit.md](component-kit.md)); names,
units and titles are `app/props.rs`'s.

```
 v Hill 2, corner 3 of 5   Netgame flags 14   < >
        Type [ Hill 2 marker           v] [ ]
        Team [ Blue                    v] [ ]
  Corner set [ 3                        ] [ ]
             [Select all 5][Take number 4]
             [Go to it    ][Delete       ]
 v Place
    Position [|2.00][|-17.54][|22.64]     [#]
       Faces [ 90.0                    °] [ ]
             [Drop        ][Face me      ]
             [Steer in 3D                ]
```

| Part | What it does |
|---|---|
| Band | What the thing is and its place in its block; **<** and **>** go to the one before and after it. Several say how many and of what kind |
| Name | The field's plain name for this kind (a flag's number reads Channel, Territory or Corner set by its type). Its tooltip says what it does |
| Mark | Filled when the value is not the map's own. A press puts the map's value back, one undo step for them all; dragged to another row it copies the value. A placement added since has none |
| Position | An axis to a number. A value goes to that axis of every selected placement |
| Turn | Roll, pitch, yaw in degrees, as the rings in the picture turn it |
| Faces, a cone's angle, a decal's yaw and pitch | Degrees. A decal's say the way into its surface, in steps of about 1.4° and 0.7° |
| Lists | Type, team, piece, item and machine group. A long one has a search. The folder beside a piece or an item opens its tag. One the level does not have is red |
| Flags | A tick to each named bit; the bits with no name are folded |
| Several | A row whose values are not the same says **differ**. A value typed, picked or ticked goes to them all, one undo step; a flag's tick changes that bit alone |
| **Select all n**, **Take number n** | The flags of its type and number; the first number no flag of its type has |
| **Drop** (End), **Face me** | Rests each on the surface under it ([Snap to ground](#snap-to-ground-and-move-along-the-ground)); turns each to where the camera is |
| **Steer in 3D** | Goes to it and flies it through the level ([Steer in 3D](#steer-in-3d)) |
| In a match | How long until it comes back, and a tick to each game type. Capture the Flag and Assault go together, and an item names four at most |
| Area | A flag's shape, its size, how far below and above it goes, and an outline's corners. The mark of **Shape** puts the usual area back. A hill's corner offers **Make it one area** |
| In the game | What the running game says of it: health, shield, speed, who holds it |
| A warning under a row | The running game refused the value or has another: **Take the game's**, **Send it again** |
| A volume | Its middle, size and turn (one that leans is turned by its handles), what uses it, and **Change structure here** in a level of several |

A netgame flag's **Plays with** row picks the flag or bomb settings that
use it (one each, single, neutral). It follows the type and team until you
choose it. A flag spawn, bomb spawn or goal with none is left out of every
game: opening a map that holds one says so, Problems lists each (source
Checks), and **Fix all flags** there puts them in play in one undo step
(`app/flag_rules.rs`, `scenario.fix_flags`).

A level made in Studio is also read for collision
[deeper than the game walks](../../tools/mesh-edit/modeling.md#the-depth-of-a-tree),
where players have no body. One that has it says so when it opens, is an
error in Problems, and has to be built again: **Build it in** on the Ground
page, or the build of its brushes or its mesh (`app/level_tree.rs`).

The agent API covers the same commands: `tool.drop` (Snap to ground),
`tool.face` (Face camera), `scenario.group` (Select all, Next free) and
`scenario.get`'s `shipped` (the map's values the mark puts back).
`headless::frame_shots::the_properties_panel_draws_every_kind_with_one_set_of_controls`
draws each kind (`11-properties-*.png`).

### The level card

The Outliner opens on the level as a card a few lines high, so the
placement filter under it stays in reach (`ui/outliner.rs`, counts and
words in `app/map_facts.rs`). The facts are the first row of the tree
under the filter ([frame.md](frame.md#the-level-pane)). When a selection
and an open pane at the foot leave too little height, the card moves into
**Level details** so the filter and Properties stay in reach.

```
side panel (300 pt)                  narrow (170 pt)
┌──────┐ Ivory Tower                 Ivory Tower
│ pic  │ 2 BSPs · 12,500 faces       2 BSPs · 12,500 faces
└──────┘ A Covenant holy city on     A Covenant holy city
         the edge of the Ring, w…    on the edge of the Ri…
[ Filter placements ]                [ Filter placements ]
▸ Level details                      ▸ Level details
```

| Part | What it shows |
|---|---|
| Thumbnail | The card's picture, 30 % of the row within 48–96 pt and no taller than 64 pt. Where the text beside it would keep less than 120 pt, the thumbnail waits in the details |
| Name and summary | The card's name in bold, then the BSP and face counts from the area list (`App::level_outline`). A cut name is whole on hover |
| Description | Its first two lines, wrapped; a cut description ends in an ellipsis and is whole on hover and in the details |
| **Level details** | The tree's first row, closed at first. The picture when the card had no room for it, the whole description when the card cut it, then the size, dimensions, BSPs, faces, scripts and cutscenes as `form::layout::fact_row`s in one label column, each unit after its value (`204.0 MB`, `1200 x 1200 x 630 wu`); the scenario path, checksum and game types fold under **File**. What could not be read is dim and says why. The map's header, the bounds, the scripts and the cutscenes are read only while the fold is open (`App::level_counts`) |

### Geometry picks

A collision surface or a part of the ground the AI or bots walk on, picked
in the World, has its own rows in **Properties**
(`ui/screens/world/properties/seen.rs`): what it is, what it leads to and
**Go to it**. Both are read only.

Something worth saying of a surface is over its rows, the worst of these:

| Notice | Tone | Where it comes from |
|---|---|---|
| Its plane or corners are not numbers | Amber | A collision surface (`wrong`) |
| Only n corners | Amber | Fewer than three ring points |
| It has no area | Amber | Its corners lie on one line |
| Corners up to d wu off its plane | Amber | A ring point more than 0.05 wu off the plane, as Map Review's geometry check |
| Collision with nothing drawn over it | Blue | A collision-only surface: an invisible wall, or a hole in the drawn geometry |
| Outside the playable map | Amber | A bot polygon only a glitch reaches |

### Packages and Halo 1 in the Maps list

The Browser has no list of maps: a map is its scenario tag, and a tag
opens on the map that holds it ([studio-redesign.md](studio-redesign.md),
"The browser"). The map grid shown while no map is open still groups the
source's maps and shows each map's card when available. The sections
below describe what each kind of map is; the Browser's Packages root
lists `<data>/packages/`, and the `<data>/maps` packages and the Map
Pack have no list of their own until the package slices land.

- **Map Pack**: the nine multiplayer maps, sorted by display name and
  pictured as in the game's Select Map ("The Map Pack", below). They
  open like the disc's maps. A package that edits one of them opens the
  map first, then applies the package over it. **Save as
  package...** writes a package with the pack's map as its base
  ([maps.md](../../formats/content/maps.md) section 4).

- **Packages**: edits of disc maps and new maps, by `[package] name`.
  An edit opens its disc map, then the package over it
  (`Session::open_package`, through `content::Library`); it needs a source
  with that map. A new map (`[base] derived = true`) opens from its
  resolved bytes (`Session::open_derived`), with the open disc's
  `shared.map` region as the place the shared caches come from. Saving
  either replaces that package.
- **Halo 1 sandbox variants**: maps converted by the Halo 1 import
  ([multiplayer.md](../../games/h1/multiplayer/multiplayer.md)), sorted by display name
  with each map's H1 sandbox followed by its H2 sandbox. The **Halo 1**
  section shows the open Halo 1 source's playable maps read-only.

**What marks a converted map** is decided in one function,
`editor_core::packages::halo1_origins`: an `origin` table with
`game = "halo1"` (and `map`, `sandbox = "h1" | "h2"`, `source_sha256`),
either at the top of the manifest or in each entry of a top-level array
of tables (one per variant, each with its own `file`). That covers what
`content::Manifest` writes for converted maps: `[[variant]]` entries
with `file`, `sha256` and an `[variant.origin]` sub-table
(`packages::tests::the_converters_serialized_manifest_lists_both_variants`
feeds it `Manifest::to_toml`'s output). The manifest is read there as
plain TOML so that packages from builds with other fields still list; a
variant's own `file` is read directly, anything else through the
resolver, and a derived package the resolver refuses is read only when
its single layer is the whole map.

A converted variant opens as a new map and saves as a **new** package
(`<map>-edit`): the import's package holds both variants and their
origins, and the editor does not rewrite it. A derived package saved by
the editor carries the unedited map as its first layer and the edit as
the second (`package::save_package` with `derived`), so the resolver
rebuilds it without the import.

**Halo 1 maps, read-only.** `h1_view::view` reads a map through
`h1-map`: every structure BSP's rendered triangles (each lightmap
material's render surfaces over its own vertices) and the multiplayer
placements (starting locations, netgame flags, netgame equipment,
vehicles), each with its fields as text. The studio shows them as a
`scenario_edit::Reference`: the session's world and markers with no
scenario, so the viewport, picking and framing are the same and nothing
can be edited.

The BSP is drawn textured and lightmapped through the same scene and
renderer as Halo 2's (`h1_view::art`, then
`scenario_edit::scene::reference_scene`):

- **Base maps.** Each lightmap material's shader names its base map at
  a place that depends on its group, past the 0x28-byte `shdr` header:
  `senv` +0x88 (flags +0x28, bit 0 alpha-tested: cut out), `soso`
  +0xa4, `swat` and `smet` +0x4c, `sgla` +0xac (else +0x158), `spla`
  +0xd4, and the first map of a maps block at +0x54 for `schi` (0xdc
  each, map at +0x6c) and `sotr`, Xbox's generic transparent shader
  (0x64 each, map at +0x1c); `scex` is read as `schi` but no
  multiplayer map has one. Every tag of those groups on five maps
  resolves a `bitm` there. The base map is the bitmap's first image,
  decoded by `h1bitmaps` at the first mip no larger than 512. Every
  group but `senv` and `soso` is drawn see-through.
- **Lightmaps.** `h1bitmaps::lightmap_pages` gives each lightmap's page
  (R5G6B5, no palette); a material with lightmap vertices draws with
  that page at its page-relative coordinates, as a Halo 2 lightmap is
  (base map × lightmap × 2 in gamma space), the page halved first
  (`h1_view::art::to_halo2_light`): a Halo 1 page is the base map's
  multiplier itself, so the ×2 alone drew Halo 1's full light doubled
  (`h1bitmaps::atlas::to_halo2_light`, the converter's pages). The rest (sky, unlit
  surfaces) keep the sun.
- **Winding.** Halo 1's surfaces turn the other way from the
  renderer's front faces; each triangle is turned to face its vertex
  normals.
- `h1_view::art::tests::disc_multiplayer_maps_are_textured_and_lightmapped`
  (ignored; needs the Halo 1 disc) checks all 13 multiplayer maps: at
  least 90 % of each map's shaders textured (all but four shaders over
  the 13: three glass shaders and a monitor glow name no base map) and
  some parts lit.

Not drawn yet: the sky and scenery models (a Halo 1 map's sky is a
`mod2` model behind its `sky ` tag; `h1_view::view` has no reader
for either yet, so the gradient stands in), detail and bump maps, and
`senv`'s blended types (the base map's alpha blends two detail maps,
which shows as dark patches on Sidewinder's snow, for example).

The editor does not convert Halo 1 maps: `h2 import halo1` puts the levels
in the tag store and the game builds each one's map on load
([asset-store.md](../../games/h1/asset-store.md)).

**The Halo 1 overlay.** Opening a converted variant looks for its
`[origin] map` in the open Halo 1 source, then `$H1_MAP_DIR`, and checks
the stored file's SHA-256 against `source_sha256`. When it matches, View >
Halo 1 overlay and **View > Halo 1 overlay** draw the source BSP and
placement glyphs in translucent orange. Turn on **X-ray** to see the
parts behind the converted geometry at a quarter of their usual opacity. The inspector says where the map came from, and why there is no
overlay when there is none.

### The Maps list's cards

`ui::screens::home::levels` reads each level name and picture from the
level catalogue. The Guide uses the same pictures as Home. Each picture
is uploaded to the GPU once per key and replaced when its source changes
(`ui::map_list::MapListUi::picture`, with keys such as `home-<id>`).

`editor_core::map_groups::MapGroup` classifies source maps using the
cache type and reserved file names. `MapSource::map_groups` and
`H1Source::map_groups` read the headers when a source opens. A map
without a recognised type uses its menu card's kind when available and
falls under **Other maps** otherwise. `app::map_cards::MapEntry` supplies
the display name and case-insensitive ordering to Maps, Tags, HUD and
`source.maps`. The Playlists picker uses
the multiplayer catalogue with the same name sort.

Where each map's picture comes from, best first (`app::map_cards`,
`app::content_sources::read_level_pictures`, the games' finders). The
pictures in the user's files are read at run time; only the Halo 3
official pictures are in the repository.

| Kind | Name and description | Picture |
|---|---|---|
| Halo 2 disc or folder | `mainmenu.map`'s level lists in the globals tag (`tags::ui_levels`): the multiplayer list Select Map shows (`matg +0x178` element 0, block `+0x10`, `0xc64`-byte slots: name `+0xc`, description `+0x24c`) and the campaign levels Select Level shows (the start list `matg +0x170` joined with the level select's entries, block `+0x8`, `0xb50` bytes: name `+0x10`, description `+0x250`); keyed by the stem of each entry's scenario path, English | the bitmap tag each entry references (multiplayer `+0x4`, campaign `+0x8`), its first image decoded with `assets::decode_image` from `mainmenu.map` and `shared.map`, else read as a linear `ARGB8888` image (`rgba_bitmap::Template::rgba`). The Open level picker and Games read both from every Halo 2 source found, open or not (`map_cards::source_levels`) |
| Halo 2 map its source's menu does not list (downloaded, or for Windows) | the level's own entry in its scenario, `scnr +0x398`, laid out as the menu's level data (`tags::ui_levels::own_level`) | the bitmap tag that entry references (`ark_install::level_card::of_file`): in the map as `ARGB8888`, or for Windows one zlib stream in the map or in a `mainmenu.map` or `shared.map` beside it |
| Map Pack | the lists take the installed `patch.lvl` records (below). An open level's Properties take its own entry, `scnr +0x398` (`map_cards::read_own`), since the disc's main menu lists none of the nine; the record stands in for a file with no entry | the bitmap that entry references, in the map as `ARGB8888`; the record's preview in the lists |
| Halo 1 disc (or folder) | `ui.map`'s map and level lists (`h1_convert::ui::mp_card`, `campaign_card`) | the menu's own picture in `ui.map` (`h1_convert::ui::menu_preview`: `ui\shell\bitmaps\mp_map_grafix` for the 13 multiplayer maps in `MP_ORDER`, `sp_levels` for the 10 campaign levels, each image's visible 139x113 corner), read from the source whether or not it is open or imported (`map_cards::halo1_menu_pictures`); else the rendered card (`workspace::card::destinations`, `h2 h1 cards`) |
| Converted Halo 1 level (store, `halo1_*`) | the store entry's `info` | the store's `menu.png` the import keeps from `ui.map` (`level_store::MENU_PICTURE`, first of `PREVIEW_FILES`), else the rendered `preview.png` (`h1_store::finder`) |
| Converted Halo 1 package | `[package] name`, `description` | a picture [set in Studio](design/level-picture.md) (`picture.png`, `picture.jpg`), else its store level's `menu.png` (`map_cards::read_packages`), else `[package] image` |
| Halo 3 disc | the store entry's `info` | the import's `preview.jpg`, else the disc's `maps/images/<name>.blf` (`h3_map::level_info::read_picture`), else the official picture below |
| Halo 3 DLC maps (loose `h3x/`) and any level with no `.blf` | the store entry's `info` | `content/map-images/halo3/<stem>.jpg` (`h3_map::level_info::FALLBACK_PICTURES`, `fallback_picture`, `h3_map::finder::level_picture`); `SOURCES.tsv` beside them names each picture's official URL and fetch date |
| Packages (yours) | the package's name; `[package] description` | `[package] image`, a PNG or JPEG inside the package (`content::manifest::relative`) |
| Shared and menu maps (`shared`, `single_player_shared`, `mainmenu`, `ui`) | `map_cards::shared_map_name` | none: the placeholder |

**A map with no picture** draws one placeholder wherever a level is
shown: the designed poster (`kit::card::poster::poster`, its tone by game and
mode from `welcome::poster_of`: one flat tone, a ring's arc on the horizon and
the level kind's glyph). The Games page's cards and the Open
level picker's (`kit::card::level::map_card` with `MapCardLook::poster`) use
it; Home draws the kit's (`kit::card::Shot`). A source card (Import, unsupported) keeps its glyph. The World
panel's level card (`App::level_card`) shows a store level's picture
(`App::store_level_card`) as it shows a disc map's.

`tags::ui_levels` is the one reader of the main menu's lists: the boot's
map select (`map_select::map_of_slot`) and the Live catalogue
(`cli::live_catalog::levels`, `campaign_levels`) read through it too.

The cards are read off the UI thread (`map_cards::CardSet`, one thread
a group): the Halo 2 source's when it opens and has a `mainmenu.map`, the
Halo 1 source's when it opens and has `ui.map`, the packages' pictures
whenever the packages are listed and one names an image. Until a reader
finishes its group shows the names kept from the last read, and file
names where there is none (`App::name_of_map`,
[A level's name](design/games.md#a-levels-name-and-picture); a Halo 2
row's tooltip says the lists are being read); each frame takes the finished ones
(`App::poll_cards`), and a failed reader is logged once. Screenshots
(`--screenshot`) wait for them (`App::wait_cards`).

**What each group drew** is kept for scripts and tests in
`MapListUi::shown` (`Studio::map_list`): for each group, the hint, or a
row a map with its label and whether its picture was shown.

Tests (`app::map_cards_tests`, an invented main menu map built with
`map::build`: a campaign level and a multiplayer map with pictures of
their own, a free slot; the fixture map under invented level names; a
package with a PNG):
- `the_main_menu_s_lists_name_and_picture_the_halo_2_maps`: opening the
  folder reads both cards on the side, with names, descriptions, kinds
  and the menu's exact pixels; any case of the stem finds them; the
  shared cache and the menu have none;
- `a_source_without_a_main_menu_has_no_cards`: no reader starts;
- `cards_take_each_picture_once_and_the_first_card_of_a_map`: each
  picture decoded once; a stem in both lists keeps the campaign card;
  entries with no name or path are left out; a failed or misshapen
  picture leaves the card without one;
- `a_package_s_image_is_its_picture`: the image read from inside the
  package, the manifest's description and image listed; paths out of the
  package are not followed.
- `a_converted_halo_1_package_shows_its_menu_picture_over_its_image`:
  the store level's `menu.png` over `[package] image`, the image when
  there is none;
- `a_halo_1_menu_with_no_map_pictures_gives_none`: an invented `ui.map`
  and disc without the menu bitmaps picture nothing.

`app::level_catalog_tests::a_levels_menu_picture_comes_before_its_rendered_card`,
`h1_convert::ui` (`the_menu_picture_is_the_images_top_left_corner`; the
ignored disc check `disc_menu_pictures_match_each_listed_map_and_skip_the_extra_image`),
`h3_map::finder` (`the_picture_is_the_imports_jpeg_else_the_discs_else_the_fallback`)
and `h3_map::level_info_tests::a_fallback_picture_is_the_stems_jpeg_and_never_a_pointer_or_a_path`
cover the other readers.

`tags` `ui_levels::tests`: both lists from invented tag memory (English
only, free slots and unnamed levels left out, the join on campaign and
map id), clean failures, and the lists of a built main menu map naming
their bitmaps' datums.

Headless (`headless::tests::the_maps_list_names_and_pictures_every_group`):
the folder's level and map by the menu's names with their thumbnails,
the shared cache and the menu by file name, the package with its
picture, the Map Pack's hint; a click on a named map opens it. The Halo 1
menu pictures have no synthetic test with pixels (no invented `ui.map`
with the menu bitmaps); they are `h1_convert::ui`'s, which the import
already uses, checked on the owner's disc by the ignored test.

### The Map Pack

The **Map Pack** group (`app::map_pack`, drawn by `ui::map_pack` with
`ui::map_list`'s rows, under the source's maps) has two places to take
the maps from:

- the map pack disc or folder opened beside the Halo 2 disc
  (`editor_core::mappack`, above): when it is open, the group lists its
  maps;
- otherwise the copy the game installed under the data root (`h2
  import-mappack` or `h2 play`'s automatic install,
  [map-pack.md](../../formats/content/map-pack.md) §4, §5): one content package a map at
  `<data>/disk/Partition1/TDATA/4D530064/$c/<offer ID>/` (`T:\$c` to the
  game, `vfs::Config::title_data_dir` + `vfs::CONTENT_DIR`), each holding
  `<map>.map` and a version 2 `patch.lvl`. So the maps are there without
  the map pack ISO.

The group uses the installed records for display names, descriptions
and pictures (the `A8R8G8B8` preview turned to RGBA).
`boot::map_select::map_of_package` reads each record and `category_of`
keeps the Map Pack's offers (`0x0101..=0x03ff`). A disc map without an
installed record uses its file name. `App::map_pack_entries` supplies
the rows in display-name order. A record whose map file is missing
is left out and logged once. The group is
rebuilt with the packages (data root change, save, `refresh_packages`)
and when a map pack opens. With neither, it shows one line on how to
install the pack.

`Action::OpenMapPack(<map>)` (the map name, or an installed package's
offer directory) opens a pack map through `select_map`, as `SelectMap`
does: its bytes from the disc (`MapPack::location`) or the installed file
(`App::pack_location`), the shared caches from the open Halo 2 source
(`MapSource::shared`, see above). The pack ships no shared map of its
own. Re-picking the open map keeps its edits; another one asks first.
Every tool reads the session's document, so the Tags tool, the viewport
and later tools see a pack map as they see a disc map. The UI Screens
tool draws the disc's screens and has nothing per map.

Every tag a map uses has its metadata in that map
([map-builder.md](../../formats/map/map-builder.md)); shared maps are reached
only through raw pointers, whose top two bits pick the map. The Tags
tool counts the selected tag's raw pointers by map through its layout
(`app::shared_refs::raw_homes`) and shows a line such as `raw data lives
in a shared map: shared.map (3)` when any is outside this map.

The selected tag's page (using `app::tag_doc::Access` and
`TagEntry::elsewhere`) identifies its scope and write access: a tag
editable in the open scenario, a read-only scenario tag with its reason, a
payload supplied by a shared map, or a tag whose payload is unavailable.
This reports where the bytes come from; it does not make shared payloads
editable in the scenario.

Saving never writes the installed files:

- **Save** writes the edit target's package over the pack map (its base,
  by hash), as for a disc map. Its **Packages** tooltip names the pack map.
- **Export map for this game...** writes the patched `.map` (`save::save_as`) anywhere
  but the installed content: `App::save_refusal` refuses a path inside
  `T:\$c` on the host, or any installed pack map file (whatever the data
  root). A map that holds something
  [built from your disc](structure-pack.md#built-from-your-disc) is refused
  at any path; Save as writes it.

Tests (`app::map_pack_tests`, a synthetic install of the fixture map
under invented names and records):
- the listing and its order, pictures, missing files, the empty group;
- the map pack disc's maps named and ordered from the install, and
  opened from the disc;
- opening in the Scenario and Tags tools, the unsaved-edits guard;
- Save as: byte-exact when unedited; with one edit, only the edited
  field and the checksum differ, the same as the same edit on the map
  opened loose; refused inside `$c`;
- a package based on the pack map that reopens with the edit and
  resolves to the pack map plus the edit.

Headless (`headless::tests::the_map_pack_group_lists_and_opens_a_pack_map`):
the hint, then the row with its picture on screen, clicked open. With
the owner's install:

```sh
H2_MAPPACK_DATA=<data root> cargo test -p studio --release installed_map_pack -- --ignored
```

lists the nine maps, opens the first and last with every section loaded
from the disc's shared maps, finds tags with raw data in `shared.map`,
and saves one edit.

### New maps

**File > New > New...** (Cmd+N in the editor) opens the kit dialog in
`ui/new_map_dialog.rs`. Choose Level, Tag, Picture, Sound, Voice, Game type,
Cinematic or Package on the left. The centred dialog keeps its size and
field columns when the kind changes. Tab moves to the form. Return runs its
primary action and Escape cancels. Switching kinds keeps the fields of the
level and tag. Picture, Voice and Cinematic continue in their own editors.
File > New > New picture... and New sound... select Picture and Sound
in this dialog. New tag... and New effect... open the Tag form with the
current context or the effect type. The browser offers a camera track for
Tag and leaves voice recording to the desktop.

| Level field | What it does |
|---|---|
| Name | Starts with an unused title selected for typing. A blank or invalid name gets an inline message on leaving the field or trying to submit. |
| Replace | On desktop, shows what another level of this name holds. [Replace and build](#in-place-of-another-map) keeps that level aside. |
| Kind | Multiplayer or Campaign |
| Start from | Search `map.templates` by name, description or source level, grouped by source. The card shows the source picture when available and two facts about the starter's contents. |
| Made for | Pick at least one supported multiplayer game type. The starter supplies its own goals and equipment. |
| Saves to | Chooses the working package for edits after the level builds. **New package…** makes a local package. |
| Bring the bases and weapons too | Off by default. [The bases and weapons of the source level](#the-bases-and-weapons-of-the-source-level) come along, and the dialog's line says what stays behind. Unavailable, with the reason in its tooltip, for a campaign, for a starter with a floor of its own, and when the player's structures have none from the source level. |
| Make | Checks the name, replacement, source level and game types. If unavailable, the reason appears beside the button. |

Studio builds Halo 2 maps as a derived package that opens ready to play
(`[base] derived = true`) in `<data>/maps/<name>/`. **Carry on behind** dismisses the progress dialog while the build runs.
When the build ends the new map opens with its first tool in hand
(`App::land_new_map`), and the status line gives the next step. A map with
ground opens with the Ground tool. Any other opens in block-out with the Plan
tool on: draw the plan, then build the block-out. If the map has no block-out
sketch, it opens as built and the line says to play it.

The agent API's `map.new` runs the same build
([agent-api.md](agent-api/agent-api.md), "New maps"), and
`shell.dialog {id: "new-map", fields: {name, kind, starter, replace, bring}}` opens the
dialog with its fields set ([Dialogs](agent-api/agent-api.md#dialogs)). The build is the
`starter_map` crate. The window runs it on a thread
(`app/new_map.rs`) and opens the map when it is done. In the browser it runs
in a worker, with its steps named and a **Stop**
([web-editor.md](../studio-web/web-editor.md#a-map-made-here)).

The builder reads the disc's maps through `starter_map::disc::Disc`: `Whole`
holds each map it needs, and `Folder` reads them where they lie, for a browser.
Both make the same map. It tells whoever listens which step it is at
(`starter_map::progress::watched`).

The package says Studio made it (`[package] tool = "studio"`), so the game
lists it under **Custom Maps** in Select Map, apart from the Mods. A
running game lists it without a restart: Studio calls `maps.rescan` on the
paired game after the write, and any game sees it with its watcher
([map-select.md](../../extensions/game/map-select.md#custom-maps)).

The dialog shows the chosen starter's description and what its map holds (spawns, the modes it starts, flags and equipment), so the map's playable state is known before Build; `map.templates` lists the same.

#### The bases and weapons of the source level

**Bring the bases and weapons too** (`map.new {bring}`) puts what the source
level has into the new one (`starter_map::bring`, `App::bases_refusal`).
While ick is still [cutting the structures](home.md#in-the-background) from the
disc, the reason says how many levels are done, and they go before the rest of
that work.

| What | How it comes |
|---|---|
| Bases and other structures | The structures of the player's pack that are cut from that level ([structure-pack.md](structure-pack.md)), where they stood. The pack has one cut of a base the level has two of: the other is found by the same goals and equipment lying the same way round it |
| Starts, goals, weapons, vehicles | From the level's scenario, with their teams, turns, respawn times and game types |
| Teleporters, doors, lights | With the structure they are in |
| Ground | New: level, under everything that comes, as wide as that needs, and met with the foot of each structure. It has the starter's look |
| Heights | What was in a structure keeps its height there. What stood on the source's hills stands on the new ground |

The source's hills, scenery and sky stay behind. A game type the source has no
goals for is dropped. Output and the package's `report.json` list what was
brought and what was left out. The structures are built in after the level is
written, so the level is built twice.

#### In place of another map

A map made under a name that is taken (**Replace** in the dialog, `map.new
{replace}`, `structure.import {replace}` or `{map, placements: "template"}`)
starts as if the name were free. The one that was there is moved out of the
way whole, and **File > Bring back the replaced map** (`map.bring_back`) swaps
the two.

```text
<data>/maps/<map>/  lightmaps/<map>-bsp<N>/  light-sets/<map>.json
drafts/<map>.yaml   the labels on it         what packages have for it alone
                               │
                               ▼
<data>/studio/replaced-maps/<map>/<number>/   the last three of a name
```

A mesh that takes the place of a map's structure (`structure.import {map}`)
leaves the level the same one. It is copied there first
(`replaced::keep_copy`), and its labels and what packages have for it stay
where they are. The last three copies are kept beside the last three maps.
Both kinds are entries in [History](design/history.md#maps).

| What | How | Code |
|---|---|---|
| The map's package: the level, what is placed in it, scripts, structures and buildings, ground, sky, water, mist, plan, picture | Moved with its folder | `starter_map::replaced` |
| Baked light, light sets, a draft left by a run that did not end | Moved: they go by the map's name | `replaced::things` |
| Labels on the map | Moved: they go by its name and its scenario's | `App::rest_aside` |
| Items and patches of local packages with `maps` of this map alone | Taken out of the package as one change of its journal, and put back as one. Those for other maps too lose the name and get it back | `package_doc::map_share` |
| Its undo steps, plan drafts, the building in hand's place in it | Dropped | `App::forget_map` |
| A light bake of it that runs | Stopped | `App::clear_name` |

Undo in the level is no way back here: its steps are the open level's, and go
with it. **Undo it** on the entry in History is.
What a package has for every map, and the map variants saved from this one,
stay as they are. When a level of the open source has the same name, the
packages' items are that level's and stay.

A map that is open with unsaved edits is not replaced: it is kept as it was
saved, so the edits would be lost. This is asked when the build starts and
again before it writes. A build that fails leaves the map that was there.
**Building the block-out**, **the ground** or **a structure** into a map writes
over its package and keeps the rest; that is not a replacement.

The template is data, not code: `content/new-map/ground.yaml` (and `empty.yaml`, `courtyard.yaml`, `range.yaml` and `incursion.yaml`, below). Its `land` is a ground sheet with the look it wears ([ground.md](ground.md#in-the-built-map)), `sky_preset` the sky the map keeps as its own ([water-and-sky.md](water-and-sky.md)); its `structure` is a block-out document ([blockout.md](blockout.md)); its `pieces` are crates. `multiplayer.starts_with` names the item collections players spawn with, the SMG's as on the retail maps; with no such entry the game arms no one ([scenario-editor.md](../../tools/scenario-edit/scenario-editor.md)).

| Template | Is |
|---|---|
| `ground` (default) | a sheet of grass 128 u a side: a middle that rolls by less than a unit, hills all round it with rock where they are steep, under a clear day's sun; every retail mode starts. The pictures are read from the levels they are of when it is built |
| `courtyard` | a walled yard with a ramp, a platform, two pillars and three cover crates; every retail mode starts |
| `empty` | a floor plate under the sky; every retail mode starts |
| `range` | the weapon range: a lit floor 20 u wide and 61 u long with low side walls, a waist-high bench across the lane 2 u ahead of the spawn with every multiplayer weapon of the base laid on it 0.6 u apart, target walls and pillars at 10, 25 and 45 u, four cover crates and a Warthog at the far end. Slayer starts (it claims no other mode). `h2 vr --range` builds it with no Studio and serves it for its base's level ([vr-head-look.md](../../extensions/game/vr-head-look.md#the-weapon-range)) |
| `incursion` | Incursion's scenario: a start pad 12.8 u square under the sky and nothing else built, in a [play volume](#the-play-volume) of 42 by 30 cells of 32 u for ground laid live as terrain patches (`world.patch.set`, [agent-api-edit.md](../../extensions/agent/agent-api-edit.md)). 8 respawns, a battle rifle and a Warthog on the pad; Slayer starts (it claims no other mode). It keeps the base kit’s Elite biped for the parked class, a Ghost, a Scorpion, the base's sky and three ground shaders of the base |

| Step | What it makes | Code |
|---|---|---|
| Structure | the template's ground, or its brushes (for `courtyard` a floor plate, 4 walls, a ramp, a platform, 2 pillars), or both: render mesh, collision from the collision compiler with its MOPP, the lightmap from the sun and sky fill, the sky | `content_kit::stage::map::build_over` |
| Pieces | `courtyard`'s 3 cover blocks: block-out pieces, each with its `bloc`, render model, `coll` and `phmo`, placed as crates | `forge_build::blockout::install` ([forge-blockout.md](../../extensions/forge/forge-blockout.md)) |
| Placements | spawns, netgame flags, equipment, through a scenario-edit recipe, each checked as the editor checks it | `starter_map::build::place` |
| Check | the scenario read back starts every mode the template claims | `starter_map::coverage` |
| Package | the built map as layer 1, the placements as layer 2, `report.json` | `starter_map::write` |

| Kind | Base map | Placements |
|---|---|---|
| Multiplayer | `coagulation` | 16 respawns (8 a team); CTF flag and return, assault bomb and return for each team; an oddball; a 4-corner hill; 4 territories; a battle rifle and a Warthog. Every retail mode starts |
| Campaign | `05a_deltaapproach` | the player start; one squad of two Elites in a zone of 6 firing positions under one order. The base's AI, scripts and object names are cleared first |

A new map plays from its tags as they are: the Game tab starts it by name with
no package or build step ([game-view.md](game-view.md), "Which level the game opens").

**Direct play.** `h2 play --level incursion` builds the starter
over the disc with the same `starter_map::build` as Studio's `map.new`.
`crates/apps/cli/src/starter_serve.rs` saves the map as
`<data>/incursion-map/coagulation.map` beside a stamp of the build version,
template and disc. A matching stamp skips the build. A pre-existing
`H2_MAP_DIR` override or a failed build stops the launch.

Default private play and `--endless` serve
`<data>/incursion-native-map/coagulation.map` through `H2_MAP_DIR`.
`crates/apps/cli/src/starter_serve/native.rs` adds the local Open kit to
the starter and packs navigation. The kit resolves the installed Outskirts
campaign Marine, Elite and Grunt classes and checks each class's biped
after packing and on cache hits. Missing classes or an over-budget kit
stop launch.

Each encounter bank has one allied Marine and room for up to thirteen
defenders. Campaign Elites lead Grunts on the landing, in the stores and
along the ramp. The generic kit's multiplayer Elite stays parked.

The two banks use slots 00–13 and 14–27. The kit reserves `ff_slot_28`
for a Marine in the opening Warthog so the vehicle crew can stay with
the player when the Director retires an encounter.

The [desktop menu](../../../crates/apps/cli/src/play_cmd/incursion_menu.rs)
prepares the map in the background. Start queues the selected
options during preparation. Leaving the lobby, opening a dialog or changing
the variant cancels that request.

Solo Split Screen loads the generated map in the running game. The menu
applies Quick Options to the built-in Incursion record. The Director starts
only once the game confirms the local round. Returning to the menu stops
the Director. Another expedition
waits for it to finish and takes a fresh map and option selection.

In direct play, one player joins a private loopback
Incursion host with unlimited lives, no time or score limit and friendly
fire off. The neural Director runs inside the game process on its own
thread ([`boot::incursion_director`](../../../crates/apps/boot/src/incursion_director.rs)).
It reaches the game through the game's own agent in-process: each request
goes on the agent's queue and is answered at a tick boundary, as a socket
client's is. No Studio binary or socket is involved. The menu round starts
it at the game's first owned gameplay boundary; direct play starts it with
the window, and it waits for the game.

The [startup probe](../../../crates/apps/incursion-live/src/companion/startup.rs)
waits on `session.status` while the game prepares content. It reports progress
after ten seconds and every thirty seconds thereafter. Closing the game
interrupts the wait, including a blocked read. Lost connections get
a fresh connection with a delay of 250 ms to four seconds between attempts.

The first unpaused gameplay report starts a two-minute readiness budget.
An agent pause suspends the clock. Reconnection preserves the remaining
time and the first verified map epoch.

The Director waits for free control,
the local player and a fresh native host. A wrong map, mismatched epoch,
missing method or explicit host refusal fails startup.

After startup the [live Director](../../../crates/apps/incursion-live/src/director/live.rs)
opens its own game connection. Its socket allows 45 seconds of inactivity
while a slow frame delays a reply. A timeout ends the connection. The
Director never replays an edit whose outcome is unknown.

Stop gives pending work and native crew cleanup five seconds to finish
before interrupting the socket. An edit already sent may still take effect.

On shutdown, Studio waits up to seven seconds for the Director's final
result. The CLI reports a failed exit or forces termination after eight
seconds. A closed game connection is expected only when the game reports
a normal end. Any separate cleanup failure still fails the launch command.

[Incursion encounters](../../extensions/agent/agent-api-sim.md#incursion-encounters)
own the two rotating squad banks. Firefight waves stay off. Lab jobs such as
`h2 lab run --level incursion --serve` leave the Director to the lab client.
Explicit variants, explicit time limits, editor sessions, `h2 run` and
`h2 serve` use the plain starter.

**Offline validation.** Use a local Halo 2 disc image, a writable scratch
directory and an installed data root with the extracted `tags` tree,
including the `03a_oldmombasa` class properties. Leave `H2_MAP_DIR` unset.

```sh
h2 play "$H2_DISC" --level incursion --prepare-only --data "$ISOLATED_DATA" --kit-data "$INSTALLED_DATA"
```

This runs the same map preparation and validation without importing tags,
building the game image, starting a game or requiring an editor. The kit
root defaults to `--data`. Repeat the command with the same paths to check
for `verified cached` and the same input digest.

A hit checks the served
file digest, map checksum, installed classes and all 29 slots. A missing or
damaged native output triggers a rebuild. Host readiness and actual actor
placement require a running game.

The pieces are the Forge block-out set, so the map is edited later with
the same pieces. A piece that does not install, a tag the template names
that the base lacks, or a mode it does not cover stops the build and
names the gap.

#### The play volume

A template may say where things can be beyond its built faces, and keep tags of its base that no placement names:

| Field | Is | Code |
|---|---|---|
| `volume: {min, max}` | a box in world units joined with the structure's world box. Every spawn, flag, item, start, squad and crate is inside it, or the template is refused | `starter_map::template::Volume`, `content_kit::stage::kit::world_box` |
| `multiplayer.sky` | sky tag path on the multiplayer base. A sky in the structure's mood takes precedence. Campaign uses a different base and ignores this field | `Template::sky_for` |
| `multiplayer.keep` | tags of the base as `<group>:<path>`, each a root of the closure: in the map with all it reaches though nothing places it. A tag the base lacks stops the build by name | `Multiplayer::kept`, `starter_map::build::place` |
| `multiplayer.roles` | a ground role (`ground.grass`) to the base `shad` it draws with; each is kept like `keep`, or imported when `import` names it. A role with no entry has no shader on the base | `Multiplayer::role` |
| `multiplayer.import` | `[{from, tags}]`: tags of another disc map (`from`, a map name) as `<group>:<path>`, copied into the built map with all they reach. The live starter build (`h2 play --level`) adds them after the base build, from the extracted tag tree (`h2 tags extract`). A tag the donor lacks, a tag named twice, or metadata past the multiplayer cache's limit stops the build | `Multiplayer::imported`, `cli`'s `starter_serve::import::add` (`firefight_kit::copy_unit`) |

Omitted fields leave the build key unchanged (`the_other_templates_have_no_volume_and_keep_nothing`).

Why a volume. The collision BSP's space outside the brushes is open leaves of the map's one cluster (`collision_build`), so a point off the built faces has a location. Havok's world is the structure's world box (`sbsp +0x1ec`) grown by 64 u, and a body that leaves it is deleted (E, [geometry.md](../../games/h3/geometry.md#world-bounds)). Without a volume that box is the faces' box and 1 u (`WORLD_MARGIN`): on `empty` a body lives within about 75 u of the origin.

The fixed level body has its own bounds. Havok reads the extrema of the
collision vertices at `0x1eed40`. For a template with a volume,
`content_kit::stage::kit::extend_level_shape` adds the two opposite
corners of the joined box as vertices unused by any edge. A body over a
live patch can then pair with the level anywhere in the volume, with no
extra floor or walls in the collision mesh.

Incursion's volume, lattice cells of 32 u with the pad at the origin:

| Axis | Volume | Cells | Bodies live to |
|---|---|---|---|
| x | -32 to 1312 | -1 to 40 | -96 to 1376 |
| y | -480 to 480 | -15 to 14 | -544 to 544 |
| z | -32 to 160 | | -96 to 224 |

Forty cells east of the pad hold five places of eight by six cells end to end. Fifteen cells on each bank keep the offshore island and its submerged approach inside the fixed collision body. The z axis holds a patch's 128 u of relief above the pad's plane with 32 u of air, and 32 u below it.

| Not built for ground laid live | Effect |
|---|---|
| No kill volume | a fall off the laid ground ends at z -96, where Havok deletes the body |
| No vehicle ceiling | a flying vehicle leaves through the top of the world and is deleted |
| No pathfinding | AI on a patch fights from where it stands |
| No lightmap off the pad | an object there takes the sky's lights or the default |
| No reader of `roles` | a patch names its shader itself (`shad:<tag path>`) |
| Forge | a Forge session's bounds are the cluster's, the pad's |

The findings and the open points are in [notes/2026-12-14-incursion-scenario.md](notes/2026-12-14-incursion-scenario.md).

**Where a tag-workspace project plugs in.** The base's tags come through
`tags::repo::TagSource`. A disc map is `starter_map::build` over a
`MapSource`. A project is a `TagSource` and a `content_kit::stage::map::Base`
passed to `starter_map::build::build_over`, and adds its own tags to the
closure through `content_kit::stage::map::Over::roots`.

**A new structure, the scenario kept.** `starter_map::restructure`
replaces the structure of a map made here with an imported mesh and keeps
every placement, palette, script and name the user added since:

| Step | Code |
|---|---|
| The package's map with its edits applied is the source and the base | `content::Library::resolve_package`, `content_kit::stage::map::Base::from_map` |
| The old structure, lightmap, stage bitmaps, shaders, sky dome and pictures (`<dir>\bitmaps\import\`, `<dir>\shaders\import\`) are hidden | `content_kit::stage::map::rebuild_hidden` |
| The scenario is the map's own: its skies block emptied (a base sky it names stays the sky), its BSP descriptor's section words dropped | `content_kit::stage::map::own_scenario` |
| The rest is `build_over`'s: closure, tag set, the stage's tags, one BSP | `content_kit::stage::map::rebuild_over` |
| The package saved in place: the new map its first layer, no edit layer; `structure.glb`, `structure.yaml` and `report.json` (`imported`, `structure` null, a note) written | `scenario_edit::Session::rewrite_package` |

A package with no `report.json` is refused.

Not built yet:

| Gap | Effect |
|---|---|
| One cluster, no portals | the whole yard is one visibility cell |
| No cubemap | the floor shader samples none |
| No pathfinding | the campaign squad fights from where it stands |
| One-sided floor | the floor is not seen from below |

### Picking in the viewport

What a click picks is the nearest thing the pointer is on that the level
does not hide (`viewport::pick_stack`; the sky is [light-lens.md](light-lens.md)). A placement or volume behind the
shown structure (`Session::wall_distance`) is not under the pointer, so a
click on a wall selects nothing rather than the flag inside; **X-ray**
(View menu, `Layers::xray`) picks through. A small thing on or inside a
big one wins where the pointer is on it: among live objects a bound that
lies inside the nearer bound's span along the ray and is tighter takes the
click (`play::select::aim_pick`), and a placement outranks the volume it
sits in. **Alt-click** (Alt and a click that does not drag) and a click
again on the same spot take the next thing behind, wrapping
(`ViewportView::cycle_skip`). The hover draws what the click would pick.

### The gizmo

| On what is moved, turned or sized in the viewport | Who draws it |
|---|---|
| Hover and drag | ImGuizmo, its own handles clear |
| Solid arrows, rings, numbers, keys | `viewport/teach.rs`, maths in `move-teach` |
| The handles, while the game draws the gizmo | The game; `teach` adds the rest |

A placement, a trigger volume's box and a camera point have the same handles.

| Part | Look and behaviour |
|---|---|
| Arrows and rings | Solid, lit from one side, the far half of a ring faint. Each ends in its key (**X**, **Y**, **Z**); on a ring also **Roll**, **Tip**, **Turn** |
| Hover | The handle grows and fills its key; an arrow also says **Forward**, **Sideways** or **Up**. X, Y or Z then begins that run, whatever the tool |
| Sizes | A line to a lit block along each axis. While held, **×1.50 height** |
| Planes | A lit square while pointed at or held |
| While it moves | What was there stays, see-through ([Where it was](#where-it-was)). Along an axis a ruler in quarter units and **+1.25 units along X**; free, a dashed line and its length. A turn sweeps a wedge with **+45° turn** |
| Off the ground | A dashed drop line, a ring on the structure below and **0.52 units up**, beside the line or, where that is short, under the ring |
| Key strip | Along the foot of the picture, only the keys that work (`move_teach::keys`, [The keys of a move](#the-keys-of-a-move)) |

The Game panel's picture keeps ImGuizmo's handles, sized and styled each frame
by `viewport/gizmo_look.rs`;
that module also draws what ImGuizmo's style cannot. The table below is
those.

| Part | Look and behaviour |
|---|---|
| Size | Axes 76 points long at any picture size and distance (`gizmo_look::clip_size`) |
| Lines | Move uses 2.5 pt axes with 7 pt heads. Other tools use 1.5 pt axes with 5 pt heads, 1.75 pt rings, in `theme::AXES` (X red, Y green, Z blue) |
| Hover | The handle under the pointer takes its axis colour lifted toward white; a chip by the cursor names it (**Move X**, **Move in XY**, **Free move**, **Turn about Z**) |
| Planes | Approach the move handles to reveal XY, YZ and XZ as small squares at 0.3 alpha, each in its normal's colour |
| Centre | Hover the centre dot for a 7 pt ring marking the free move in the view's plane |
| Rings | Rotate draws the facing half of each ring at full colour and the whole ring faintly behind it. A facing-only placement has the Z ring alone |
| Scale | Scale handles show in Scale (S) only |
| Readout | While dragging, a chip by the cursor gives the change: **Move 1.52 wu (+1.50, +0.00, -0.25)**, **Turn +30.0°** or **Scale ×1.20**, and **· snap 0.5 wu** when snapping (`gizmo_look::readout`) |
| Snapping | Moves snap to the grid step and turns to the angle step (15° by default), each with its toolbar toggle. Holding Ctrl or Cmd while dragging turns each the other way (`gizmo_look::snap_now`) |
| Direction | Handles never flip to face the eye |
| Axes | Click **World axes** or **Local axes** beside Rotate, or press Alt+X to switch |
| Sliding | In slide mode a Move drag follows the surface under the pointer ([below](#snap-to-ground-and-move-along-the-ground)) |

The selection's widget marks what the gizmo moves:

| State | Look |
|---|---|
| Selected weapon, vehicle or equipment | A blue outline follows the model’s triangles. Point at the spawn or turn on its layer for the respawn mark and time |
| Other selected model | White corner brackets on its full box, 2 px with a dark fringe, over a 0.3-alpha hairline of the box (`gameplay_view::bracket_edges`) |
| Hovered model | The same brackets, 1.5 px, in its family colour lifted toward white, no hairline |
| Selected marker without a model | A screen bracket round the marker |
| Several selected | One screen bracket round them all |
| Label | A plate with the type glyph and the caption's text (or **2 selected**) beside the bracket. It takes the first spot clear of the gizmo and of the captions drawn, and replaces the selected placement's caption (`gizmo_look::label_spot`) |

`headless::frame_shots::the_selected_flag_shows_the_gizmo_and_a_clear_label`
draws a selected flag in Move and Rotate and two selected weapons, and
checks the label keeps off the gizmo.

#### Where it was

What moves leaves itself where it was, see-through, until it is let go
(`viewport/left_behind.rs`). A turn does the same.

| What moves | What stays |
|---|---|
| A placement, or each of a group | Its own model |
| One whose model is still being read, or that has none | Its outline |
| A structure of the player's pack | Its faces |
| A trigger volume | Its box |
| A camera point | The frame it looked through |

#### The keys of a move

They work while a run or a drag goes (`viewport/standing_on.rs`,
`move_teach::Footing`). Both start as the Snap popover has them and hold for
that one move. With nothing under way, F frames the selection.

| Key | Does |
|---|---|
| F | Puts it on the ground under it and keeps it there. Again lets go: it is as high as it was |
| N | Puts it on the ground and turns it to match the slope. The chip at the ground gives the slope's angle. A placement that only faces a way has no N |
| Esc | Puts it back as it was, in a drag of the mouse too. The button that is still down moves nothing |

For an agent, `tool.drop {align}` does what F and N do to what is selected.

### Blender keys

With the mouse over the viewport (`shortcuts::Context::Viewport`) the
selection is edited as in Blender. Each key is a row of
`app::shortcuts::TABLE`, listed in the shortcut sheet (Cmd+/).

| Key | Does |
|---|---|
| Shift+A | The add menu at the cursor (`ui::viewport_menus`): a search box over the groups Scenery, Crates, Spawns, Flags, Equipment, Weapons and Vehicles. Each lists a new entry of its block and a copy of each object type the level already places. A pick places through the placing tool's path (`ViewportView::place_at_hit`: tool options, grid snap, ground), where the cursor met the level when the menu opened, and selects it. Enter picks the first row |
| G, R, S | Move, rotate or scale the selection with the pointer, at once and with no button held (`viewport::modal`). The tool stays in hand. With the pointer off the picture or nothing selected they only take the tool (`arrange::key`) |
| X, Y or Z, in a run or with one of those tools in hand | Keep it to that world axis, or begin a run along it. The mouse moves it, by the keys of every [run](component-kit.md#a-run); a number is a distance, degrees (Z yaw, Y pitch, X roll) or a scale factor. Scale refuses a placement with no scale field. Grid and angle snapping apply; Shift holds it off |
| Shift+D | Duplicate the selection and grab the copies. A cancel takes the copies away too |
| Delete, Backspace | Delete the selection; Cmd+Z brings it back |
| A middle click that does not drag | The menu on the cursor (`ui::viewport_menus`): Open its tag, Go to it and Play from here; Copy, Duplicate and Delete; Drop to the ground and Swap for ▸, the other things of its kind the level has, which changes the whole selection in one undo step; Find everything that uses it; then Move, Rotate, Scale and Add. A row that can do nothing is off and says why. A middle drag still pans |

A run is the gizmo's own gesture (`Action::GestureSet`,
`Action::GestureScale`, `Action::EndGesture`), so it is one undo step and
the paired game follows it live; the add, duplicate and delete are
`Action::PlaceAt`, `Action::Duplicate` and `Action::Delete`. While a run
goes it has every key (`ui::Studio::shortcuts` stands down). W, A, S, D, Q
and E fly the camera while the right button is held, so a row on one of
them never fires then (`shortcuts::flies`); `shortcuts::TABLE`'s test
fails when a panel's own row takes one. Local axes are Alt+X, since X alone
is an axis.

### Steer in 3D

**Steer in 3D** in a placement's Properties flies it through the level
(`viewport::modal`, `Kind::Steer`). The camera goes to it and then along with
it, so it stays in the middle of the picture.

| Way | Moves | Turns | Keeps | Puts it back |
|---|---|---|---|---|
| Keyboard | W A S D level with the ground, the way you look; Q and E down and up | The arrows, round and up or down | Return | Escape |
| Controller | Left stick, triggers down and up | Right stick, bumpers lean it | A, or Cross | B, or Circle |
| Mouse | ⌥ drag looks round it, the wheel goes nearer | | A click | A right click |

It goes faster the further away you look from; ⇧ makes the keys ten times
finer. **Grid** puts it on the grid as it goes. A placement that only faces a
way turns round and does not tilt. It is one undo step, the paired game follows
it live, and the status bar says the keys while it runs. In a view that is the
game's own or the player's, the camera stays where it is.

### Snap to ground and move along the ground

Two ways to put a placement on the level, both over the selection and both
reading the level's triangles (`Session::ground_hit_below`, `Session::slide_hit`).

| Way | Where | What it does |
|---|---|---|
| Snap to ground | **End**; the **To ground** button beside World in the toolbar (More lists it as **Snap to ground**); Edit > Snap to ground; the Snap popover's **Ground** group; the Properties panel and its rows' right-click menus; `tool.drop` | Every selected placement goes to the first surface straight below it, from half a unit above, as one undo step. A selected encounter spawn or firing position (Encounters tab open) does the same through its own command. A placement with nothing below stays, and the call is refused when none has ground |
| Slide | The **Slide along the ground** switch in the Snap popover (Edit's View menu has it too), or hold **Shift** for one drag; `place.slide` | Dragging a Move handle follows the pointer: the primary's x and y go to the surface the pointer's ray meets first, the level or another placement's box (never the moved ones'), and the rest of the selection moves by the same x and y |

A slide keeps each placement's height above the ground it started over, so a
weapon held a unit up stays a unit up over a slope or a step, and it never
sinks under a surface. The object stays where the drag took hold of it, and
the toolbar's **grid snap** rounds x and y (**Ctrl** or **Cmd** flips it, as
for any drag). A step of the drag is `Action::GestureSlide`, merged into the
gizmo's gesture, so a drag is one undo step and shows live while it runs.
The first frame of a drag takes its height offsets (`Session::slide_offsets`);
the viewport keeps them for the drag (`ViewportView::slide_step`).

**Align to the surface** (Snap popover, Tool options' `ground_align`, off by
default) tilts a placement that has a full rotation to the surface's normal
(pitch and roll; the yaw stays) when it is snapped or slid, and sets it
upright on a wall or ceiling. It is off because a weapon, vehicle or spawn
kept level is what most maps want, and the tilt is the author's choice. With
the toolbar's **angle snap** on, the slid tilt rounds to the angle step. A
facing-only placement (a flag) has no tilt.

| Key | Does |
|---|---|
| End | Snap the selection to the ground |
| Shift, held on a Move drag | Slide this drag along the ground |

Not covered: the Game panel's picture slides too (it shares the gizmo), but an
encounter spawn's own gizmo moves on its axes; Snap to ground is its command.

### The ghost

Place shows a thing in the level before it is there (`viewport/ghost.rs`): its
own model, over the game's picture and from the same camera.

| Shown | Where |
|---|---|
| The piece in hand | Where a press would put it, turned as the press would turn it: both ask `viewport::placing::resolve` |
| A piece carried from the Library | Upright, where it would land |
| A scatter | One at each point, the first 400 |
| A thing placed from another map ([From another map](#from-another-map)) | Where it stands: its model is not in the open map, so the game does not draw it |

A ring and a line on the ground say where the next one goes and which way it
faces, also for a thing with no model. The ghost is laid over the picture:
what is nearer in the level does not hide it.

### Scatter

**Scatter** (a fold in the World toolbar's **Add placement** list, under the placeable kinds, `ui/place_tools.rs`, `ui/toolbar.rs::place_body`) puts
many entries of one palette item over an area. `viewport/scatter.rs` makes
the points; `App::scatter_commit` (`app/place_tools.rs`) adds them. Its
**Brush** area paints them instead ([Painting](#painting)).

```text
 Scatter
 [👁] │ [▭ ◎ ▣ ⚑ ◕] │ [⟳]     show │ area: box circle volume flag brush │ random yaw
 Drag on the level to draw it
 [⛰ ▢ ⚔ ◈ 🚗 ⚙ 👥 ⚡]  [palette entry  v] [⧉]      block glyphs, entry, copy selected
 Count Density  [Count ▓▓▓▓░░ 20]
 [Spacing ▓░░░░ 1.00]  [Scale jitter ░░░░]
 Upright Normal   (o) Snap to ground   (o) Avoid placements
 [Keep away ▓░░░]
 [ Place 12 ]  Re-roll
```

| Input | Control | What it does |
|---|---|---|
| Show | Eye toggle | Draws the area and its points on the level; with Box or Circle, a drag on the level draws the area |
| Area | Five icons in one well | **Box** or **Circle**, dragged on the level; a trigger **Volume**; a netgame **Flag**'s area; or the **Brush**, painted on the level. A volume or flag shows one bar over the map's own ones and **Use** |
| Item | Eight block glyphs (scenery, crates, weapons, equipment, vehicles, machines, spawns, netgame equipment), a palette list, a Copy toggle | A block and its palette item. A block with no palette (spawns) copies the selected entry (the **Copy** toggle) |
| Count / Density | Two segments and one bar | A count (1 to 500), or entries per 100 square world units of the area's floor (0 to 100) |
| Spacing | Bar, 0 to 25 wu | The least distance across the floor between two points: a Poisson disc by dart throwing, 30 darts a point |
| Yaw | Rotate toggle | Random, or one angle |
| Upright / Normal | Two segments | Stand upright, or tilt to the surface under the point |
| Scale jitter | Bar, 0 to 0.9 | Scale 1 ± it, drawn on a block with a scale |
| Snap to ground | Switch | Rest on the first level surface below the area's top; a point with none is left out. Off: the area's floor |
| Avoid | Switch and a bar, 0.01 to 25 wu | Keep this far from every other placement |
| Seed | **Re-roll**; the seed is its tooltip | The same seed makes the same points; Re-roll draws the next seed. `place.scatter` takes a `seed` |

Place's **Scatter** ([design/world.md](design/world.md#place)) uses the same
state and the same points with the piece in hand, a box or a circle.

The level shows the area's outline and each point while the section is
open. **Place N** adds every point as one undo step and selects them. A
scatter that falls short (crowded, no ground) says how many and why.

### The brush

A brush scatters several things at once along a stroke, or over any of
the areas above, as one undo step (`viewport/brush.rs`, `Desk::brush_points`,
`DeskMut::brush_commit`). Scatter is a brush of one thing with no limits.
`place.scatter` reaches all of it; the window paints with it
([Painting](#painting)).

```text
 stroke ─► area ─► a dart ─► which thing, how big ─► on the ground, turned
                     ▲                                      │
                     └── thrown again when a limit is not met ◄┘
```

| Input | What it does |
|---|---|
| `items` | 1 to 32 things. Each has a `weight` (how often it comes against the others), a `size` (its least and most scale, where its block has one) and a `radius` (the room it takes across the floor at its own size: half its model's wider side unless given). Two never overlap, however close the spacing |
| `area.stroke` | `points` the brush was held at, its `radius`, and how far over and under them the ground may be. A stroke that crosses itself is no denser there |
| `slope` | The least and most slope of the ground, in degrees from flat |
| `height` | The lowest and highest the ground may be |
| `walls` | Nothing past a wall from where the brush was held, and nothing standing in one. A wall is a surface steeper than 60 degrees that rises over 0.6 units |
| `water` | Nothing under water: the level's own ([scenario-editor.md](../../tools/scenario-edit/scenario-editor.md#the-levels-own-water)), and what the Water tool placed. A place with something solid between it and the water over it (a room under a pool) is dry |
| `keep_clear` | How far to keep from every spawn, flag and netgame weapon, and from every path of the Path tool |

`walls`, `water` and `keep_clear` (1.5 units) are on for `items` and for a
stroke unless turned off, and off for one `item` over an area. Under a roof
or a walkway a stroke lands on the floor it was drawn on. What was turned away
is counted by reason (`steep`, `outside`, `walled`, `wet`, `kept`).


### Painting

With Scatter's **Brush** area showing, a drag on the level paints
(`app/brush_tool.rs`, `viewport::brush::Painting`). It keeps to the limits
above: off walls, out of water, clear of spawns and paths.

```text
 rest ─► a ring and what a touch lays, under the pointer
 press ─► the stroke starts with exactly that
 drag ─► each move lays on the ground it newly covers; what is laid stays put
 let go ─► one undo step, the next seed        Esc ─► nothing is placed
```

| Setting | Where | What it does |
|---|---|---|
| Brush | Bar, 0.25 to 25 wu | Its radius |
| Per 100 wu² | Bar | How dense it lays. A brush has no count, and is no denser where a stroke crosses itself. One stroke lays 500 at most, or 4,000 plants |
| What it lays | The section's item, or the things put in it by `place.brush` | Several things come by weight, each at its size. **One thing** goes back to the section's item |

A stroke leaves nothing selected, so no gizmo stands in the next one's way.
What it laid joins the palettes' last placed.

### Plants

A decorator set (`DECR`) is a brush's thing too: grass, ferns, small stones.
The game draws its plants from a cache baked into the level's geometry, so a
plant is no placement (`app/plants.rs`).

```text
 stroke ─► plants on the open level ─► Save ─► levels/<map>.plants.toml ─► build ─► the game draws them
              │                                 in the package
              └─ in the World as they are painted (`level.plants`)
```

| | How |
|---|---|
| Lay | A stroke, mixed with other things or alone. Alone it starts at 150 per 100 wu², 0.3 wu apart |
| Take off | The **Eraser** beside Paint's brush, or `place.unplant`. It marks what it goes over in red and takes it when the button comes up |
| Undo | One step a stroke, of the brush or of the eraser |
| Keep | Save writes the [plants document](../../tools/scenario-edit/plants-document.md) in the package that has it, else in the edit target. Opening the level lays it again |
| Which size and tint | From where the plant stands, over all its set gives. The brush's size makes it bigger or smaller |

- The World draws them where they stand, the stroke in hand too, once its
  renderer says it has their set (`PlaceTools::plants_drawn`,
  [native-plants-host.md](../../engine/native-render/objects/native-plants-host.md)).
  Until then, and where the game draws the World, dots say where they are
  while the brush or the eraser is in hand.
- The plants the level shipped with are not listed, and no eraser takes them.
- A map built with the package that is on shows the package's plants once, and
  the eraser takes them ([plants-document.md](../../tools/scenario-edit/plants-document.md#a-built-map-in-studio)).
- A level made here has them in its own map: Save lays them there, and keeps
  them beside its ground for the next build
  ([plants-document.md](../../tools/scenario-edit/plants-document.md#on-a-map-made-here)).
- A disc level saved as a file of its own has no place for them, and Export map
  leaves them out. The brush refuses there, and says so.
- A document that does not open (a newer version, another scenario) is named,
  Save leaves it alone, and none are laid over it.

### Decals

A brush of decals alone lies on whatever it is held against: a wall and a
ceiling as well as a floor (`viewport/brush/marks.rs`).

```text
 floor ─► ring round the stroke       wall ─► ring on the wall, round the brush
          darts fall straight down             darts go straight into the wall
```

| | How |
|---|---|
| Which side | The one the camera is on |
| Which way it faces | Into the surface at its own point (`tags::decal_rows::turn_onto`). A decal dropped or placed at the pointer does the same |
| Size | Its tag's. Decals keep apart by the largest its tag gives, 10 wu at most |
| Roll | The game's: a decal has none of its own |
| Corners | None goes past one: a stroke along the floor stops at the wall |
| Limits | Slope, height and water hold. Spawns and paths are not kept clear |
| In a mixed brush, and `place.scatter` | They fall from above with the rest, and so lie on ground only |
| Keep | Save writes the level's rows and its structures' rows. The game reads the second ([structure-bsp.md](../../formats/tags/structure-bsp.md#decals)) |

A decal in no cluster of the level's structures is not seen. The eraser
takes plants only: select decals and delete them.

### From another map

The tag library says which map holds a thing. Until it is set up, or while it
is being read, placing one is refused with the way to it (`App::not_here`).

A thing only another map holds is placed like one of the level's own: picked
in Paint, dropped from the Library, or laid by `place.scatter` and
`place.brush` with `bring: true` (`app/place_bring.rs`). Nothing is asked and
the level is not opened again: it names the tag as one to come
(`Scenario::expect_tag`) and places it at once. The tag is that level's alone:
closing it, or opening another, forgets what was to come (`App::forget_to_come`).

```text
 stroke ─► placed at once, one undo step ─► Save ─► the level, and a take of each tag it places,
              │                                      in the package the level is saved in
              └─► Play: the tags are built into the play copy
```

| When | What happens to the tags |
|---|---|
| Placing | Each tag's closure is walked first (`App::takes_preview`). A blocked one refuses the stroke, naming what stops it |
| Save | A take for every tag the level places and no package takes, named "Placed on the level" (`App::save_brought`). One of those takes that nothing places any more leaves |
| Save of a map that is a file or a map package of its own, as a level made here is | The tags are built into the map itself, with the placements that name them (`App::with_copies`). It holds them from then on, and a build of it keeps them |
| Opening the level | The takes of its packages are named again, before the level document is laid |
| Play, Walk here | The copy is written without them, then built once more with their takes (`App::brought_into`). One that cannot be built plays without, and says why |
| The game's own package build | The takes are laid in with the level ([tag-workspace.md](../../tools/workspace/tag-workspace.md), "New from this and Bring into") |

- `brings` in a preview says how many tags and bytes each thing adds.
- The game does not draw a brought thing before Play: its model is not in the
  open map. World shows it with [the ghost](#the-ghost).
- The other levels' tags have to be read first. Until they are, a thing the
  level lacks is refused with what is missing: no tags on this computer, or how
  many levels are read so far.
- Trees, bushes and boulders are scenery and come in this way. Grass and ground
  cover are [plants](#plants): their set comes in the same way, and they are
  laid in the level's structure.
- A thing brings its sounds with it ([tag-workspace.md](../../tools/workspace/tag-workspace.md#sounds-of-a-take)).
- Halo 1's and Halo 3's things come the same way, their disc converted first
  when it must be ([other-games.md](other-games.md)).
- A thing of another map takes the room the palettes' catalogue says it is
  wide, or its `radius` when given. With no catalogue
  ([level-palettes.md](level-palettes.md)) it takes none.

### Rocks

A rock of the palettes (a `level:` id) is a loose piece of a disc level's own
ground, not an object. It goes into this level's ground, and only a map made by
New map can be built again with it (`app/rocks.rs`). Anywhere else Paint lists
it off, with that as the reason.

```text
 stroke ─► rings where they stand ─► Build them in ─► save ─► cut what the pack lacks ─► build ─► open again
               (they wait)                                      (level_read::pack::add)       (same camera and selection)
```

| | How |
|---|---|
| Lay | With the brush or `place.scatter`, alone or mixed with other things. A rock stands upright and turns; it keeps its size and its lean |
| How deep | As deep as it was in its own level ([level-palettes.md](level-palettes.md#how-it-stands)). On a slope it goes by the lowest ground under its edge, and sinks by no more than half of what shows. `place.rocks` says where each stands |
| Raise or sink | Once built, as [any structure](structure-pack.md#moved-by-hand): the up arrow, Position, or `structure.place` `move`. Its height is that of the ground on it. Laid with `ground: false`, over or under the ground, it keeps the height it was given |
| Undo | One step a stroke, while laying it was the last thing done to the level. A mixed stroke is two: its rocks first |
| Build them in | In Paint, or `place.rocks {build: true}`. All that wait go in with one build, up to 200 |
| Take back | In Paint, or `place.rocks {clear: true}`: takes up every one that waits |

- The level takes no edit while it is built. When the build fails the level and
  the rocks that wait are as they were.
- Rocks that wait are not saved. Opening another level drops them, and says so.
- A built rock is a structure of the map ([structure-pack.md](structure-pack.md),
  "In a level"): `structure.place` moves it and takes it away.

### Paths

**Path** (the World toolbar's More menu, Alt+L) repeats palette items along
a curve: fences, lights, barriers. Its curve stays editable after the
pieces are placed. See
[studio-path-tool.md](../../tools/path-array/studio-path-tool.md).

### Launchers

**Launcher** (the next fold in the same list) aims a gravity lift, jump pad or any placement
that turns at a point: select it, **Pick target**, click the level. The
level draws the arc, the landing marker and the apex handle; dragging the
landing marker or the apex handle solves again. **Aim launcher** writes it.

```text
 Launcher
 [⚔ Lift 3]  [⚡ 12.0 wu/s]  [▤ Shared ×2]       the placement, its push, its shared model
 [⌖] │ Up Forward   (o) Auto apex  [Apex ▓▓░░ 2.00]
 [⚡ 9.8 wu/s] [↻ 52°] [▶ 1.4 s] [⛰ 3.1] [✓ Clear]   the solved launch, as badges
 [ Aim launcher ]
```

**Pick target** is the crosshair tool (selected while it waits for a
click). **Apex** is a bar (0.25 to 40 wu over the higher end) shown with
**Auto apex** off. The speed, elevation, flight time, apex and the
**Clear** or **Blocked** verdict are badges; the tooltips carry the
acceleration, the physics model and where the arc hits.

An H2 launcher pushes through its physics model's phantom types
([collision.md](../../formats/tags/collision.md), "Phantom types"): each
material names one (`materials[k].phantom_type`), and a shape of that
material is a push volume. **Aim launcher** writes two things:

| Write | Where | Undo |
|---|---|---|
| The turn | The placement's rotation (or facing): its push axis (**Up**, or **Forward**) along the launch (`launch::aim`) | One scenario step |
| The speed | `phmo` `phantom_types[i].direction_max_velocity` of the used phantom type with the highest speed | One tag step |

Every placement of the same object shares its `phmo`; the section counts
the others. The push terms are named from the public phmo layout; that the
engine treats `direction_max_velocity` as the speed along the placement's
axis is not yet checked against a ride.

The solve (`viewport/launch.rs`): gravity 4.1712594 wu/s²
([object-update-bodies-units.md](../../engine/sim-objects/object-update-bodies-units.md),
"Air control"), apex over the higher end (default a quarter of the distance
across, at least 0.25), stepped at 30 ticks a second with gravity taken
before the move, so the launch is half a tick of gravity faster than the
continuous arc. The arc is swept against the level: red from the first
surface it meets before the landing. A flight past 10 s is refused.

| Agent call | What it does |
|---|---|
| `place.scatter` `{item\|items, area, count\|density, spacing, yaw, align, scale_jitter, ground, avoid, slope, height, walls, water, keep_clear, seed, bring, preview}` | The points (and with `preview` nothing else), or adds them as one undo step. `item` is `{block, palette?, like?}`, or `{tag}` (`tag:<group>:<path>` of the open level): the palette entry that lists it, or a new one added in the same undo step, as a tag dropped on the viewport is placed; REFUSED when no palette takes the tag's kind |
| `place.brush` `{item\|items, radius, density, slope, height, on}` | Puts a brush in the person's hand for [Painting](#painting), or away. It places nothing |
| `place.plants` | How many [plants](#plants) of each decorator set are laid and whether the World's picture has that set, the package that has them, and why none can be laid, if none can |
| `place.unplant` `{area, tag?}` | Takes the laid plants off a box, a circle or a stroke, as one undo step |
| `place.rocks` `{build?, clear?}` | The [rocks](#rocks) that wait. Builds them into the level, or takes them up |
| `place.launcher` `{block, index, target, apex, axis, gravity, preview}` | The launch, its path, its first hit and the phantom type; unless `preview`, the turn and the speed |

Tests: `viewport::scatter::tests` (spacing, count and density, seed,
ground snap on an invented floor, align, avoid, area kinds),
`viewport::brush::tests` (weights, sizes, slope and height, walls, floors
under a roof, spawns, paths and water, an even stroke, a painted one that
leaves what is laid and is no denser where it crosses itself),
`viewport::launch::tests` (the stepped arc lands on the target, wall
clearance, aim) and `api::tests::place_tests` (the calls, one undo step,
a painted stroke that is what was shown, Escape,
the speed in the phantom of `fixture::fixture_with_launcher`) and
`api::tests::place_bring_tests` (refused until asked for, placed at once,
saved with its takes and opened again, a map file of its own).
Rocks: `app::rocks::tests` (where one can be laid, undo, the most that wait, a
build that ends either way) and one of `api::tests::palettes_tests`.
Plants: `app::plants::tests` (undo steps, saved and opened again, a document
that does not open) and two of `place_tests` (counted and taken off, painted
and erased).

### What the viewport shows, and what it does not yet

`scenario_edit::scene` builds the map's art when it opens, from your own
disc at run time (about 30 to 150 ms for a multiplayer map in a release
build), and keeps the last four maps' scenes so reopening one is instant.
The scene feeds picking, framing, the sun, the fog, the sky reading and the
block-out brushes. The viewport draws no level from it: the level is the
game's renderer's (**Lighting**, below, and [frame.md](frame.md), "One
World"). The structure, lightmap, sky and blend items below are what the
scene reads.

- **The structure BSP, textured.** Clusters and instanced geometry
  (`geometry::world_parts`) carry their vertex UVs and normals; each
  part's shader (`sbsp +0xa4`) gives its base map, the first bitmap of the
  compiled postprocess whose name reads as diffuse (the Live site's rule,
  docs/live/live-server/art/live-art.md). Bitmaps are decoded once by
  `assets::decode_image` (`scene::resource_files` gives it the map's own
  file for local raw pointers: a map held in memory, a package or a
  converted map, is read from its bytes, never from the disc map its
  source names; a converted map's source names `shared`, whose bytes
  drew as noise, `app::tests::disc_converted_textures_decode_as_their_bases`),
  uploaded at their own size (shrunk only past `scene::MAX_TEXTURE`, 4096,
  the device guard), given a mip chain and
  lifted when very dark (the game draws them under detail maps and
  lightmaps) where no lightmap lights them.
- **Lightmaps.** A BSP is lit by its lightmap's **first** group when that
  group carries the BSP's checksum and a bitmap, as the engine and the
  native renderer pick it (`geometry::select_group`, after
  `native_render::load::load_world`). Each cluster's and instance's
  lightmap page (the group's render info: an image of the lightmap
  bitmap and a palette) is decoded from `P8` through the group's
  palette, or as the colours it holds where it names no palette (a
  level made in ick, a converted Halo 1 level), and its parts draw with their `1f` lightmap coordinates: base
  map × lightmap × 2 in gamma space, plus a faint fill light so no texel
  is pure black. A placed instance's coordinates are its own, from its
  run in the group's buckets (`native_render::load::{bucket_streams,
  instance_run, bucket_slice}`), not its definition's, which every
  placement shares; the definition's only when the instance has none.
  Each BSP's lighting is reported (`geometry::BspLighting`: lightmapped,
  no lightmap, an empty group, another BSP's group, or a lightmap that
  does not decode), in the status line when a BSP is not lightmapped and
  in `view.stats`.
- **Unlit BSPs.** mainmenu's one BSP was never lightmapped: its
  lightmap's one group is empty (checksum 0, no bitmap, no palettes), so
  its log line reads `0 lightmap pages (mainmenu: empty lightmap group,
  lit by its sky's sun)`. The game draws such a BSP with each shader's
  implementation for a BSP without a lightmap group
  (`native_render::look::UNLIT_BSP_IMPLEMENTATION`, lit from engine
  vectors). The viewport lights it, and every part without a page, with
  the map's sun: one sun and the sky, with dark base maps lifted.
- **The map's sun and fog.** The first of the scenario's skies that
  reads (`map::sky::Sky`, `SceneBuilder::atmosphere`) gives
  them. Its first light with parameters is the sun: its direction from
  the light's yaw and pitch (`scene::sun_direction`, turned above the
  horizon) and its hue (`scene::sun_tint`, the colour scaled so its
  brightest channel is 1; the viewport keeps its own brightness). Its
  first `fog_a` element is the fog, checked as the engine checks it
  (`scene::fog_of`, after `0x001301c0`: no density is no fog; colour
  clamped to 0..1, density to 1, the opaque distance at least a unit past
  the start). The fog colour is also the backdrop around the level: at and
  below the horizon behind a map with no sky model, below the horizon
  behind one (`render::backdrop`), while the Fog layer shows. A map whose
  sky has neither keeps the editor's sun, no fog and the editor's dark
  backdrop.
- **The native world's fog.** The sky's first `fog_a` and `fog_b`
  elements, as the tag stores them (`Atmosphere::sky_fog`), make the
  view's fog block as the game makes it for one sky covering the view
  (`frame_scene::ViewFog::of_sky`: `0x0012fb1b`'s blend, `0x001301c0`'s
  check, no planar fog), and each frame the translated passes take its
  ramps `c[12..17]` for the camera as a game view's do
  (`0x00025a10`, `ViewInputs::with_view_fog`,
  `NativeWorld::set_view_fog`), with the view setup's block `c[4..11]`
  for the camera (`0x00012fa0`, `ViewInputs::with_game_view_block`;
  `native_view::editor_view_inputs`). The layers load with every view
  register a game view gives (`program::GAME_VIEW_GIVEN`), so a pass
  whose vertex program reads the ramps, the view basis or the eye draws
  rather than being refused. With the Fog layer
  off the block is a fogless view's (`ViewFog::NONE`). The fog unit of
  every translated pass stays off (the game-free plan refuses a
  material whose own fog words enable it), and the layer-3 passes
  (whose programs do not read the ramps) and the placed objects
  (`models.wgsl`) draw unfogged.
- **The screen fog.** The level frame takes the view's fog block
  (`level_frame::Look::fog`, from `viewport/level.rs` with the Fog layer
  on), and the game's frame graph fogs its stages and volumes with it.
  The viewport draws no screen fog pass of its own.
- **Objects.** A placed object is lit by the lightmap of the floor it
  stands on: the highest lightmapped solid triangle under its origin (at
  most half a unit above it, 64 below; `scene::LightFloor`, a grid of
  the world's lightmapped triangles by column), sampled there as the
  floor itself is (`Scene::light_at`, bilinear, in linear light) and
  applied as the placement's tint (`render::object_light`). An object
  with no lightmapped floor under it keeps the sun alone.
- **Sky.** The scenario's sky (its skies block, `scnr +0x8`: the first
  `sky ` whose render model builds, `scene::scenario_skies` and
  `SceneBuilder::sky`; the tag read by `tags::lighting`, else by the
  Halo 2 `sky ` reader the sun and fog come from; with none, `view.stats`
  `sky_gap` names each sky and the step it failed at) gives the sun, the
  fog and the clear colour (`scene::sky_clear`: `sky +0xa0` when bit 5
  of `+0x10` is set, else black). The game's sky stage draws the sky
  model with no game (`level_objects::host::HostSky`;
  [frame.md](frame.md), "One World"), behind the frame graph's sky
  bodies, clouds and sun; what it refuses is named in `native.gaps`.
  `tests::skies_are_read_from_the_scenario_root`,
  `scene::tests::see_through_batches_keep_their_part_order`,
  `scene::tests::the_sky_clears_to_its_colour_only_when_flagged` and
  `tests::disc_coagulation_sky_layers_take_their_masks` (ignored; needs
  the disc) hold the reading. Solid surfaces are one-sided, as in the
  game, so the camera sees into a level through the backs of the cliffs
  and walls around it.
- **Blends.** Templates in a `transparent` or `water` folder, plain
  `overlay` decals and part kind 4 are drawn see-through after everything
  else and are neither framed nor picked; `alpha_test` templates are cut
  out. A see-through shader composites as its material's first blended
  pass says (`scene::material_blend` uses `gfx::pass_state::decode` and
  `scene::blend_of_state` reads the Xbox blend factors directly), else
  as its template's name says
  (`scene::template_blend`: the word `add` or `additive` adds, `mult` multiplies,
  `alpha` blends by the picture's alpha): **additive** (lights, light
  shafts, glows; without a picture it adds nothing), **alpha** (clouds,
  glass), **multiply**, **double** (twice the picture times what is
  behind it, as the game's gamma-space modulation: mid-grey changes
  nothing), or **translucent** at a fixed opacity (water, and templates
  neither says). A see-through shader whose bitmaps have no diffuse name
  draws its first own bitmap. mainmenu's light shafts
  (`one_add_illum_detail`, about a third of its BSP's materials) add
  light; drawn at a fixed opacity they would lay grey sheets over its
  city. The fog fades an added surface to nothing, a multiplied one to
  white. The sky pass adds an additive layer with its own pipeline
  (blend one, one), and a mesh's see-through batches keep the order of
  their parts (`Blend::draw_order`). An alpha-blended or added layer
  whose pass samples a bitmap named `mask` along with its base map
  (`scene::mask_plan`, `scene::is_coverage_mask`; else the first such
  bitmap of the shader at scale 1) multiplies it in, colour and alpha, at
  that stage's scale, as the cloud passes do (`two_alpha_clouds`: mask
  times tile in RGB and alpha); `view.stats` names it as the material's
  `mask`. `scene::tests::a_see_through_layer_takes_its_coverage_mask`
  holds the choice.
- **Self-illumination.** The `opaque\illum` template's picture is its
  own light (mainmenu's lit windows): drawn as it is, unshaded
  (`scene::template_emits`, `Look::emissive`).
- **Object models.** Every palette entry (and netgame equipment's item
  collection, by its first entry) resolves object → `hlmt` → `mode`
  through `tags::object`; each region's first permutation at its best LOD
  is drawn at the placement's position, rotation and scale, instanced per
  model. Clicking a model picks it (ray against its triangles); the
  selection is tinted and keeps its marker.
- **Layers.** Open **View** in the World header
  to switch the structure, sky, object models, fog, markers,
  individual placement blocks, collision, navigation, Halo 1 reference
  and live objects. Each row shows its colour and count. Art, Gameplay,
  Function, Collision, Navigation, Playtest and Everything choose a set of
  layers in one click. Function shows available authored details on nearby
  objects. Solo on a placement or volume kind limits its annotations and
  pick targets while keeping the scene. Exit Solo restores the preceding
  layer switches. Collision shows the level structure for context, the kill
  volumes and the collision layers. Navigation shows the structure, the
  invisible walls (Collision only) and the three navigation layers. The
  default shows every layer but the collision, navigation and playtest
  ones: the sky, the fog, the lightmapped structure and the objects, with
  the placements over them (`layers::Layers::default`). The
  viewport and `view.snapshot` share these settings.
- **Lighting.** The level is drawn by the game's renderer
  (`scenario_edit::native_view`, one world per BSP, as stages of a
  `level_frame::LevelFrame`). **View → View** picks Render (the game's
  frame alone, the default) or Edit (the same frame with the editor's
  overlays; [frame.md](frame.md), "One World"). In both, **View →
  Shading** picks a view of the game's renderer
  (`native_view::Lighting::debug_mode`): Game (the world's programs),
  Flat (the base colour, unlit; debug mode `flat`), Lightmap only (the
  lightmap term alone; `lightmap`) or Collision (the collision BSP,
  flat-shaded by `level_frame::collision::CollisionStage` through the
  game's model pass, in place of the world). Flat and Lightmap only draw
  the same upload through the game's fixed debug pass
  (`world.wgsl`, `level_world::encode_debug`), so a look change uploads
  nothing. A lit draw whose page did not decode draws a white page
  (`pageless` in `view.stats`) rather than leaving a hole. In the Game
  look the placed objects are the game's lit object stage at rest
  ([frame.md](frame.md), "One World"); in the debug looks they draw
  through the game's model pass (`native_view::NativeObjects`,
  `GpuModels`), each in its rest pose with its base maps, and a selected
  one mixed towards the selection orange
  (`native_view::SELECTED_HIGHLIGHT`). Each tag's model is read once: every palette entry's and
  placement's when the map opens, and a tag an item reference is first
  set to when the edit lands (`NativeModels::add`, after the placement's
  collision); an object whose model the native loader refuses
  (`native_render::model_load`) draws nothing, and `view.stats` names
  it. Live objects, markers and overlays draw over the level with its
  depth (perspective-interpolated view depth over the far plane,
  floored to D24's step as the game's W-buffer stores it;
  `native_view::DEPTH_RULE`), so a mark on a
  surface passes the depth test against it. A map whose BSPs the native
  loader does not read (a Halo 1 reference) draws no level; the editor's
  overlays still draw.
- **Layer 3.** In the Game mode each BSP draws the game's own layer 3
  ([level-world.md](../../engine/native-render/world/level-world.md)):
  its materials' programs compiled by the game's compile
  (`level_world::Layer3Compiler`, under the bundle scope, so the lightmap
  stage is the arm), uploaded as the game uploads them (`ProgramSet`,
  Dynamic's sky groups with the sun the level's sky names, the cascades)
  and drawn by the game's world draw under the frame's Lighting
  (`level_world::GameWorldDraw`). A material whose pass does not
  compile, a part its program does not take, a batch that cannot take
  the sky term and a material that cannot draw on the view's attachments
  (`layer 3: material M draws nothing (why)`, its parts alone) are left
  out, and `view.stats` counts each by cause (the BSP's `parts_refused`,
  `layer 3: ...`). What is picked and counted is
  what the game's world draws (`NativeLoad::triangles`,
  `NativeLoad::stats`). A world none of whose materials compile draws
  nothing in the Game look and its gap is named (`native.gaps`); Flat
  and Lightmap only still draw it through the debug pass.

  The Game view selects the lighting implementation per part. A
  vertex-lit placement uses its baked vertex colours. A part missing a
  required stream is left out and counted in `parts_refused`.

  A part that samples target 1 needs its own layer-1 colour writer. If layer 3
  tests for equal depth, the same part must write depth in layer 1.
  Layers 1 and 3 use
  the retail layer-entry cull (`fog_gpu::layer_cull`) for passes that
  inherit it.

  The completed view over the game's frame has opaque alpha for the ImGui
  viewport and PNG capture, in every Lighting look. Materials keep their
  framebuffer alpha through the final scene pass and antialiasing.

  Studio reads the scene palette from the open source's retail
  `default.xbe`. The startup call at `0x00012608` supplies 256 ARGB
  entries from `0x00468848`. Stages 0–2 expand P8 and P8Bump indices
  through those entries. Stage 3 lightmap pages use the map's own
  palettes.

  Without the executable the stage decoder reports the missing palette
  for any bitmap that needs it.
- **World layers.** In the Game mode layers 5, 8, 20 and 7, then the
  structure's transparents (layer 15, back to front by each part's bounds
  centre, `native_view::back_to_front`), draw over layer 3 from
  the game-free plan (`layers_load::plan_without_game`,
  `upload_static`), in the game's order (`native_view::LAYERS_AFTER`).
  Layer 7 can sample property waves 9 and 10 from the executable's
  tables at `0x0046b148` and `0x0046b548`. The offline level plans at
  time zero. The Shader tab samples its preview clock.
  Layer 1 draws all BSPs into the game's accumulation target, with
  per-section stencil writes on the shared depth-stencil attachment.
  Layer 3 samples the result as engine texture 3. Its coordinates and
  texture-size constants use the 640×480 guest extent at every viewport size.
  For the other planned layers, engine textures 16, 18 and 27 bind the
  rasterizer default texture (`layers_load::GAME_FREE_ENGINE_TEXTURES`,
  `GpuWorld::supply_layer`). The plan names each unsupported engine texture. A part a
  set cannot draw is skipped and the parts after it still draw
  (`FogSet::draw`); the first render names every skipped part in the
  BSP's `parts_refused` as `layer N: material M: cause`
  (`FogSet::refused`, `NativeLoad::parts_refused`).
- **Gameplay layers.** Spawn points have a team-coloured pawn and an
  arrow pointing along the spawn facing. Netgame flags have a team tint
  and a pennant for their type. The pick spheres cover the arrow and
  pennant tips. The label gives the type and identifier, using the raw
  type number for an unknown value. Hill and territory
  markers of the same type and identifier are joined in placement order.
  Two markers form a segment and three or more form a closed outline.
  Netgame equipment shows its model when available and a respawn label.
  The Gameplay switches and their corresponding placement blocks both
  control visibility. The **Placement markers** switch controls glyphs and annotations.
- **Volumes.** Trigger volumes draw as zones: thin edges and a faint
  glow round each face's rim, never a solid box, a kill zone with a faint
  diagonal hatch, the edges behind the level dashed
  ([view-gameplay-objects.md](view-gameplay-objects.md), "Zones").
  Hover brightens a zone, selection whitens its edges. A spawn's icon plate scales with its distance up
  to 2x and is not drawn past 48 units unless the marker is selected
  (`marker_view::PLATE_MAX_SCALE`, `PLATE_HIDE`). Each has
  a caption on hover or selection, at its top centre, with its kind, its
  name and what names the volume (`· kill`, `· BSP 0 to 1`), and its size
  when selected, in three layers: Trigger volumes (all of them), Kill volumes
  and BSP switches (the volumes a kill trigger or a BSP switch names), in
  the colour of the most specific one shown (`scenario_edit::volumes`,
  `theme::volume_color`). All three start hidden (`LayerId::VOLUMES`): a
  map's kill box is often bigger than its level and covers the picture
  the level opens on. A click on a box selects it when no placement is
  under the cursor; the Scene tab's Volumes group lists them and brings
  a picked one into view, and the inspector shows the box, its parent and
  what names it. A volume with a parent object is listed and not drawn.
  **Link BSPs** adds a source-to-destination switch using the selected
  world-space trigger. Existing switch records keep their indices.
  A selected world-space volume takes the gizmo: move, turn, and scale
  along each axis, each drag one undo step; the inspector edits its
  centre, size and (upright boxes) facing. The Volumes group's menu adds
  a trigger volume or makes a kill volume (a volume and a kill trigger
  naming it, one step) at the camera focus; Delete and the inspector
  remove one, refused while a kill trigger or BSP switch names it, and
  a kill trigger's Remove drops just the kill trigger
  ([scenario-editor.md](../../tools/scenario-edit/scenario-editor.md), "Trigger volumes, kill
  triggers and BSP switches").
- **Collision.** Level collision draws every surface of each structure
  BSP's collision BSP as translucent faces with wire edges; Collision
  only draws, in the barrier zone's cool grey, faint faces and quiet
  edges, the surfaces no drawn triangle covers: the
  invisible walls (`scenario_edit::collision_view::classify`). Instance
  collision draws instanced geometry's collision, placed, the same way,
  and Collision only covers it too. Object collision draws each placed
  object's `coll` BSPs and `phmo` shapes as wire, each posed by its
  node's rest transform and then the placement's
  (`scenario_edit::object_collision`). Each object tag is read once:
  those placed when the map opens, and any other the moment an edit
  first places it (another palette entry, an item reference). All four
  start hidden. A click on a shown surface selects it when nothing else
  is under the cursor, and the inspector shows its class, plane, raw
  flags, material and ring, read only.
- **Navigation.** Three layers, all hidden until shown
  (`scenario_edit::nav_view`, drawn by `studio::viewport::nav`):
  - **AI pathfinding** draws each structure BSP's own pathfinding data
    (`sbsp+0xc4`, [pathfinding.md](../../formats/tags/pathfinding.md)), what
    Halo 2's AI walks on: each sector as a translucent polygon from its
    link ring, tinted by its flags (the same flags, the same shade;
    walls and ceilings dimmer), and each link as a line, a sector's
    boundary brighter than a link two sectors share. Orphan links and
    sectors whose ring does not close are left out and counted
    (`nav.pathfinding`). The 2D BSP nodes are counted, not drawn. Read
    with the map (`LevelPathfinding::read`). Retail multiplayer maps
    carry none: the layer is empty and `nav.pathfinding` gives a note.
    Once **Build AI ground** has built ground for the map, the layer
    draws the built ground's sectors in its place
    (`Session::set_ground_pathfinding`, [game-types-without-carriers.md](../../formats/rules/game-types-without-carriers.md), "In Studio").
  - **Bot nav mesh** draws the bots' own mesh
    ([bots.md](../../live/bots/bots.md), §3.2): each polygon as translucent
    floor, blue in the map and a dim grey-blue out of it
    (`theme::BOT_OUT_OF_MAP`: only a glitch such as a superbounce reaches
    it, bots.md §3.2, "In the map"), and each link as a line coloured by how it is crossed (walk,
    drop, jump, crouch-jump, teleporter, lift, elevator;
    `theme::bot_link_color`), with an arrowhead on a link no link leads
    back along (drops, mostly). A traversal is drawn from its takeoff to
    its landing; any other link from the crossing to the far polygon.
  - **Bot superbounce spots** draws the spots the bots use
    ([bots.md](../../live/bots/bots.md), "Superbounce routes"): bounce slots,
    single-crease strips and crouch spots, each a post at its stand with
    its strip or lip, coloured by what the data directory's files say:
    proven (a verified run or a hand-measured spot), failed (verified),
    dead (`.learned`), learned (a `learned` or `partial` line), training
    (an `open` or `blocked` line) or likely (the scan alone). A diamond
    round the stand marks a spot `.ghosts` keeps a run of.
    The layer stays drawn while the level plays, over the game's picture
    and the Spartan's own view ([editor-play.md](editor-play.md), "Walk
    here and Launch").

  The bots' data loads on its own thread the first time a bot layer is
  shown for a map, or when `nav.bots` asks (`studio::app::bot_nav`). It
  reads each structure BSP's `<data>/bots/<map>.<bsp>.bots` when its
  stamp is the current nav generator's and this map file's. Otherwise it
  builds the mesh in memory with the bots' own builder
  (`bots::autonav::build_map`, what `h2 bots nav` runs), does not write
  it, and says why in `nav.bots`'s notes. The spots come from
  `<map>.spots` when current (otherwise a scan), the hand-measured ones,
  and `<map>.verified`, `<map>.learned` and `<map>.ghosts` beside them.
  `<data>` is the data root (`--data`, else the one `h2 play` uses).

  A click picks a shown spot or bot link first, then the nearer bot
  polygon or pathfinding sector, ahead of collision surfaces. The
  inspector shows a sector's index, flags, hint and its links (with the
  sector across each), a polygon's links and whether it is in the map, a link's kind, ends and
  whether it is one way, or a spot's kind, source, state, launch, fall,
  learned tries and verified trials, read only.
- **Glyphs and labels.** Placements show compact facing glyphs, ground outlines
  or muted bounds within 48 world units. Distant placements draw as
  three-pixel dots. A count groups dots of the same kind and team in a
  40-pixel cell. Click a count to frame the group. In a top view narrower
  than 60 world units each dot draws separately. Hover or selection reveals
  the detailed shape at any distance.
- **Captions.** A caption identifies the placement or volume. Hover,
  selection and the Function preset expose authored details such as respawn
  time, identifier or volume role. A grouped hill has one caption at its
  hull centre. **All labels** in View makes near captions eligible alongside
  the kinds used by the edited game type. Gameplay captions fade between
  18 and 24 units, with focused objects retaining their captions. The window
  and perspective snapshots share the projection and level-occlusion check
  (`mirror::update_labels`). Selection takes priority over hover, then
  nearer captions win overlaps, up to 24 labels per view.
- **Framing.** Frame (Home) frames the placements, padded, when there are
  a few, dropping the 4 % at each end of each axis (Lockout keeps a few
  far outside the level): distant scenery and sky geometry do not
  shrink the level. Opening a level frames tighter still
  ([frame.md](frame.md#opening-a-level)). `tests::disc_lockout_frames_its_level_not_its_outliers`
  (ignored) holds it.

Ascension used to draw only "its ground plane and rocks": its BSP has a
700-unit transparent cloud deck (part kind 4,
`transparent\sky_two_alpha_clouds`) at z = -14.5 under the structure,
drawn opaque and framed, which hid the lower half of the structure and
made the rest a speck. `tests::disc_ascension_frames_its_structure_not_its_cloud_deck`
(ignored; needs the disc) holds the fix.

Coagulation's bases and Midship's hull used to come out black. Their
lightmaps were never black (the pages, palettes and coordinates match
what the engine binds); the window was. The viewport renders into an
sRGB texture, and Dear ImGui's shader treats every texel it samples as
sRGB-encoded, raising it to the power 2.2 before its sRGB framebuffer
encodes it again. Given the texture's sRGB view it sampled linear
values and showed them as encoded ones, so a dim wall at linear 0.05
(sRGB 63) showed as 13. `Viewport::ui_view` hands the UI an `Rgba8Unorm`
view of the same pixels instead. `headless::tests::the_viewport_shows_what_it_rendered`
compares the window's pixels with the viewport's own, and
`headless::tests::disc_coagulation_bases_and_midship_hull_are_lit`
(ignored; needs the disc) checks that under 2 % of either map's
viewport is black (a quarter of Coagulation's was).

Colour: the viewport's colour texture is `Rgba8UnormSrgb`, written
through two views (`render::Shading`). The editor's own shaders (the
block-out brushes, glyphs and overlays) upload base maps and
lightmap pages as sRGB textures, shade in linear light and write the
sRGB view, so a picture's colours come through as stored. The native
renderer's passes (the level and the placed models) are the game's
gamma-space combiners on the stored bytes, as the Xbox draws them and
as the game presents them through a plain surface (`gfx::presenter`), so
they write the plain `Rgba8Unorm` view (`UI_FORMAT`), and their clear
colour is the background encoded (`render::encode_srgb`). Through the
sRGB view they were encoded a second time and every colour came out
pale. Glyph, overlay and grey-world colours are display values, as the
View legend draws them (`studio::theme::layer_color`): the shader
decodes them before the sRGB view encodes them. Lightmapped surfaces are
not lifted; only surfaces the sun lights have dark base maps brightened.
`tests::each_shading_space_writes_its_own_view_of_the_target` holds
the formats and
`native_view::tests::the_viewport_keeps_the_native_worlds_colours_as_stored`
(GPU) the native floor's bytes.

`view.stats` (docs/apps/studio/agent-api/agent-api.md) reports all of the above for the
open map: lightmap pages and each BSP's lighting, the world's triangles
by blend and how many solid ones a lightmap lights, every material with
its template, blend (and whether its passes said it) and picture, and the
sky's sun and fog. `view.snapshot` renders the same view to a PNG.
`scene::tests` hold the pure parts (blends from names and states, the
sun, the fog check, colour conversion and bilinear samples, the floor
under a point), `tests::the_first_lightmap_group_lights_a_bsp_with_its_checksum`
the group choice, and `api::view::tests` the stats.

Not yet: the shaders' own layer-3 passes (the native renderer translates
each material's layer-3 pass and its unlit-BSP implementation; the
viewport draws a base map, its detail maps and a lightmap there, so the
bump, environment and specular parts of layer 3, and the engine lighting
vectors of an unlit BSP, are missing; layers 1, 5, 7, 8, 15 and 20 draw
their own passes where the plan takes them, "World layers" above); the bucket streams (types `2f` and `30`: per-vertex colour and
light direction, not interpreted); the lightmap's light probes and the
sky's fallback object-lighting colour (reported, not drawn); the
the camera's cluster for the screen fog (an indoor view that sees no
sky, a planar fog's cluster), patchy fog and the BSP's fog planes; the sky's node transforms, its tag's
rotation and scale, and skies after the first; animated shaders, model
variants and permutations other than the first, and node transforms of
skinned models (models are drawn in their bind pose).
