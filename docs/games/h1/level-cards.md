# Halo 1 level cards

Status: The Silent Cartographer camera frames the landing beach and bridge. Studio renders it from the imported level. Other cameras await review.
Code: `crates/games/h1-convert/src/ui.rs` (`menu_preview`), `crates/games/h1-import/src/import.rs` (`write_menu_picture`), `crates/tools/workspace/src/card.rs` (`CardCamera`, `default_camera`, `destinations`, `build_native`), `crates/apps/studio/src/api/card.rs` (`card.list`, `card.render`), `crates/apps/cmd-h1/src/h1_cards.rs` (`h2 h1 cards`). Tests: `crates/tools/workspace/src/card_tests.rs`, `h1_cards.rs` (`mod tests`), `crates/apps/studio/src/api/tests.rs` (`card_render_one_level_from_the_store`, ignored).
Switch: none. The ignored render test reads `H2_CARD_LEVEL`, listed in [switches.md](../../runtime/switches.md).

Each Halo 1 level's picture is the one Halo 1's own menu shows, read from
the disc's `ui.map`. A level that menu has no picture for (the maps Halo
for Windows added, Custom Edition maps) gets a card rendered from the level itself:
the level built from the tag store under its native sandbox, drawn by
Studio's offscreen renderer from a camera kept as content. Studio reports
a card render error if it has no GPU adapter.

| Menu | Bitmap in `ui.map` | Images |
|---|---|---|
| Multiplayer map select | `ui\shell\bitmaps\mp_map_grafix` | 14: the 13 maps in `h1_convert::ui::MP_ORDER`, then a question mark |
| Multiplayer map select, Halo for Windows | the same, its pixels in the `bitmaps.map` beside `ui.map` | 21: those 13, the 6 maps in `WINDOWS_ORDER`, a question mark and one more |
| Campaign level select | `ui\shell\bitmaps\sp_levels` | 11: the 10 levels in `CAMPAIGN_ORDER`, then a padlock |

Each image is 256x128 DXT1; the picture is its visible 139x113 top-left
corner (`h1_convert::ui::PREVIEW_SIZE`, `menu_preview`). The import
(`h1_import::import::menu_cards`, every `h2 import halo1` with the Xbox
disc) writes it as `<data>/tags/halo1/levels/<map>/menu.png`
(`level_store::MENU_PICTURE`), replacing an older one, and the disc's
names and descriptions beside it. A PC-only map with no disc name uses its
stem.

| Reader | Order |
|---|---|
| Select Map (`game_core::new_maps::store_packages`, `level_store::preview_path`) | `menu.png`, then the rendered `preview.png` |
| The campaign level select (`game_core::campaign_cards::read_cards`) | `menu.png`, then the rendered `<data>/campaigns/halo1/cards/<level>.png`, then `preview.png` |
| Studio (docs/apps/studio/editor-scenario.md, "The Maps list's cards") | the `ui.map` of the disc or folder itself, with the maps Halo for Windows added (`windows_preview`), then `menu.png`, then the rendered card |

## How it works

```text
content/halo1/cards/<stem>.card.yaml   (kind = "card" items of the halo1 package)
        |
h2 h1 cards ── spawns h2studio --serve ── card.list ── card.render {level}
                                                           |
              workspace::card::build_native: the set's sandbox tables,
              resolved against <data>/tags, level_ref, target_of(native),
              level_sandbox::build_file  ->  studio/cards/<stem>.map
                                                           |
              source.open the map, Art layers, the card's lighting,
              the card's camera -> view::draw (no labels) -> 880x828 PNG
                                                           |
h2 h1 cards copies it to workspace::card::destinations(<data>, stem, kind)
```

1. `h2 h1 cards` (`h1_cards::render`) starts `h2studio --serve` on a socket
   of its own (beside `h2`, else on `PATH`), or talks to a running editor
   with `--socket`.
2. `card.list` reads the game's set (`app::assets::read_set`), its `card`
   items (`workspace::card::cards_of`), and for each card whether the store
   has the Halo 1 level and its kind (`workspace::card::store_kind`). An
   entry the store has that does not read here (an `h2studio` built
   before the import's store format, a missing Halo 2 base manifest) is
   answered in `store_error`, and `h2 h1 cards` stops naming it rather than
   calling the level missing.
3. `card.render` opens the built map with the Halo 2 disc as its fallback
   (`halo2`, `App::set_halo2_fallback`): the map sits alone in the cache,
   so its scene palette and constants come from the disc's `default.xbe`,
   and the Halo 2 tags the level carries (the King of the Hill strip's
   `multiplayer\hill\hill` bitmap, say) read their pixels from the disc's
   shared maps, which a built map names rather than copies. `h2 h1 cards`
   passes `--disc`, else `$H2_DISC`, else `disc/halo2.iso`; `h2 import halo1`
   passes the disc it imported with. With none, Studio says
   `no scene palette` and the hills draw in plain colour.
   `card.render` builds the level as the game builds it on load
   (`level_sandbox::build_file` under the level's native sandbox), opens it
   as Studio's source, turns on the Art preset, sets the card's lighting
   and draws the camera through `view::draw`, the renderer `view.snapshot`
   uses, without the gameplay labels or the live game's players. The built
   map stays in `studio/cards/` of the cache directory beside the picture.
   BSPs whose native world did not load are answered in `native_errors`,
   and `h2 h1 cards` stops on them.
4. The PNG goes to each destination; a destination with a package manifest
   beside it gets `[package] image = "preview.png"`.

`h2 import halo1` runs steps 1 to 4 for the levels it listed, unless
`--no-cards`.

## The card file

| Field | Meaning |
|---|---|
| `level` | the store stem; must be the file's name |
| `eye` | the camera's position, world units |
| `look_at` | the point looked at; or `yaw` and `pitch` |
| `yaw`, `pitch` | the facing in degrees: yaw from +x towards +y (Halo's facing), pitch up; -89..89 |
| `fov` | vertical field of view, degrees, 10..120 (default 60) |
| `lighting` | Studio's Lighting mode (`game`, `flat`, `lightmap`, `collision`; default `game`) |

Halo 1 levels have no time of day, so a card has no time field. Unknown
fields are refused. `CardCamera::orbit` turns a card into Studio's orbit
camera (target, yaw, pitch, distance), whose eye is the card's.

## Default cameras

`h2 h1 cards --init <halo1.iso | map.map>...` writes a card for each level
that has none, from its Halo 1 map (`h1_cards::level_inputs`: the
scenario's player starting locations and each BSP's world bounds), through
`card::default_camera`:

| Kind | Camera |
|---|---|
| Campaign | the first start, 0.92 units above its feet (eye height 0.62 plus 0.3), along its facing, pitched down 5 degrees |
| Multiplayer | the spawn with the highest distance x (1 + cos) / 2 to the spawns' centre (far out and facing it), lifted 0.15 of that distance (0.5..4 units) above eye height but kept 0.25 under the top of the smallest BSP holding it, looking at the centre at eye height |

The shipped cards (10 campaign levels, 13 disc multiplayer maps, 6 Custom
Edition maps) were made this way from the disc and the Custom Edition maps.

## Where the rendered cards go

The rendered cards stand in where a level has no `menu.png`.

| Level | Destination | Read by |
|---|---|---|
| Campaign | `<data>/campaigns/halo1/cards/<level>.png` | `game::campaign_cards` (the level select), Live (`live_halo1`) |
| Multiplayer | `<data>/tags/halo1/levels/<map>/preview.png` | the store level's package image (`game_core::new_maps`, `store_packages`): `map_list::preview_for` (the Select Map list) |

## Draw size

The UI draws on a 640x480 canvas scaled by `min(w/640, h/480)`; the
picture widget is 220x207 canvas units, so 660x621 pixels at 1440p and
880x828 at a 1920-pixel-tall window. The guest's bitmap stays 220x207 (the
tag, the `patch.lvl` record, `coordinates()`), and the native menu overlay
draws a 4x substitute kept from the 880x828 source in its place
(`game::hires`; [campaign-picker reference](../h1-runtime/notes/2026-12-05-campaign-picker-reference.md#pictures-campaign_cards), "Draw size and the 4x substitute",
[maps-new-maps.md](../../formats/content/maps-new-maps.md)).

## Interfaces

- `card.list {store?}`, `card.render {level, camera?, out?, size?, store?, halo2?, discard?}`: Studio's API ([agent-api-methods.md](../../apps/studio/agent-api/agent-api-methods.md)).
- `h2 h1 cards [--only LEVEL]... [--data DIR] [--disc ISO] [--socket PATH]`, `h2 h1 cards --init <sources>... [--to DIR] [--force]`.
- `h2 import halo1 [--no-cards]`.

## Rules and limits

- No GPU adapter: `card.render` answers `NO_GPU` and `h2 h1 cards` fails naming it, as it does when the editor is lost.
- A level whose card does not render (its build fails, its BSPs do not load, its entry does not read) is said by name with why, and the run goes on to the next card. `h2 h1 cards` then exits non-zero naming the levels; `h2 import halo1` prints them and finishes (the levels are in place). A card build over a file size limit names the `h2studio` binary that built it: a Halo 1 campaign level builds under the store campaign slot's limit (`0x2800_0000`, [asset-store.md](asset-store.md), "Build on load"), and an editor older than that rule refuses `a10` (312 MiB) at retail's `0x1180_0000`.
- A level the store lacks is skipped and said, or an error when `--only` names it.
- `card.render` replaces Studio's open source; over unsaved edits it is refused unless `discard` (`h2 h1 cards` passes it only to the editor it started).

## What's left

| Item | State | Where |
|---|---|---|
| Every card on the real store | not rendered; run `h2 h1 cards` and review the contact sheet | `h1_cards.rs` |
| Cameras | await review on a contact sheet | `card::default_camera` |
| Art preset shows placed objects the cards should leave out | not checked | `card.render` |
| `h2 package prepare` renders no cards | by design (runs in the boot); run `h2 h1 cards` after it | `h1_import_package.rs` |

## Related

- [asset-store.md](asset-store.md), [asset-store-levels.md](asset-store-levels.md): the store and the build on load.
- [campaign-picker.md](../h1-runtime/campaign-picker.md): the level select's pictures.
- [multiplayer-convert.md](multiplayer/multiplayer-convert.md): the packages.
