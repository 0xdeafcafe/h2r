# Halo 3 level info: names, descriptions, pictures and teams

Status: Built. `h2 import halo3` writes each multiplayer level's name, description and picture from Halo 3's own menu files, and its teams per game type from the converted scenario; the map list shows them. Not yet seen in game.
Code: `crates/games/h3-map/src/level_info.rs` (`LevelInfo`, `RallyPoint`, `read_rally_points`, `picture_jpeg`, `read_info`, `read_picture`, `fallback_picture`), `crates/games/h3-map/src/finder.rs` (`level_picture`), `crates/games/h3-import/src/h3_store_info.rs` (`read`, `info_of`), `crates/games/h3-convert/src/scenario.rs` (`Report::game_type_teams`), `crates/formats/level-store/src/level.rs` (`LevelInfo`, `preview_path`), `crates/extensions/game-core/src/new_maps.rs` (`store_packages`). Tests: `h1-store/tests/it.rs` (`a_levels_picture_is_stored_as_a_bitmap_and_reads_back`), `game-core/src/new_maps/tests.rs` (`a_store_levels_map_picture_is_its_list_picture_over_preview_files`), `h3-map/src/level_info_tests.rs` (invented files and disc campaign and multiplayer records), `h3-import/src/h3_store_info.rs`, `h3-convert/src/scenario_tests.rs`, `h1-store/tests/it.rs`, `game-core/src/new_maps/tests.rs`.
Switch: none.

```mermaid
flowchart LR
  info["maps/info/&lt;map&gt;.mapinfo (levl)"] --> read[h3_map::level_info::read_info]
  blf["maps/images/m_&lt;map&gt;.blf (mapi)"] --> pic[read_picture: the JPEG]
  read --> menu[cmd-h1 h3_store_info::read]
  pic --> menu
  scnr[converted scenario] --> teams[Report::game_type_teams]
  menu --> entry["halo3/levels/&lt;stem&gt;.toml [info]"]
  teams --> entry
  menu --> jpg["halo3/levels/&lt;stem&gt;/preview.jpg"]
  menu --> bitm["halo3\\level_pictures\\&lt;stem&gt;.bitm"]
  entry --> list[game_core::new_maps: the map list's entry]
  jpg --> list
  bitm --> list
  bitm --> map["the built map's bitm tag"]
```

## Where the disc keeps it

Halo 3 keeps campaign and multiplayer menu data in two chunked files beside its maps. Both start with a `_blf` header chunk (`0x30` bytes), followed by chunks of `signature, size (with the 12-byte header), version (u16, u16)`, then `_eof`. All integers are big-endian.

| File | Chunk | Body, from the chunk's start |
|---|---|---|
| `maps/info/<map>.mapinfo` | `levl` 3.1 | `+0xc` map id (u32); `+0x14` 12 names of 32 UTF-16BE units; `+0x314` 12 descriptions of 128 units; `+0xf14` the picture's file stem (256 ASCII); `+0x1014` the scenario's name (256) |
| `maps/images/<picture>.blf` | `mapi` 1.1 | `+0x10` the picture's byte count (u32) and `+0x14` a JPEG |

The 12 text slots are English, Japanese, German, French, Spanish, Mexican Spanish, Italian, Korean, Traditional and Simplified Chinese, Portuguese, Polish (`h3_map::level_info::LANGUAGES`). A slot with no text is empty. The map list holds 9 languages (`content::manifest::LANGUAGES`); the import takes the slots of the same languages (`h3_store_info::CODES`) and drops the two Spanish and Chinese variants the list has no row for.

The eleven multiplayer levels each have both files ([import.md](import.md), "The maps"). Campaign inventory matches the map IDs against `halo3.campaign` and reads the picture named by each mission.

The DLC maps (loose in `h3x/`, `halo3-dlc`) come with no `.blf`. Studio's Open level picker shows the official picture for those from the checkout, `content/map-images/halo3/<stem>.jpg` (`level_info::FALLBACK_PICTURES`, `fallback_picture`; `SOURCES.tsv` beside them names each URL). `h3_map::finder::level_picture` keeps the order: the import's `preview.jpg`, the disc's `.blf`, the official picture.

## Campaign rally points

`h3_map::level_info::read_rally_points` reads the mission's `.mapinfo` from the disc.
`LevelInfo::rally_points` accepts the same file as bytes. The `levl` 3.1 chunk
holds four insertion records at `+0x1130`, each `0xf08` bytes long.

| Within a record | Meaning |
|---|---|
| `+0` | Enabled byte |
| `+2` | Initial zone set, big-endian u16 |
| `+8` | Twelve names of 32 UTF-16BE units each |
| `+0x308` | Twelve descriptions of 128 UTF-16BE units each |

The reader skips mission start in slot zero and disabled slots.
Each `RallyPoint` keeps the original ordinal for the scenario's
`game_insertion_point_get` branch. Its text uses the same language slots as the mission.

The initial zone loads before the [insertion script](campaign.md#campaign-insertions).
The script can switch zones and sets its own progression index.
For example, Tsavo Highway's Alpha selects slot 1, preloads zone 3,
switches to zone 4 and sets `s_insertion_index` to 7.

The disc test `disc_campaign_rally_points_keep_their_initial_zones_and_descriptions`
covers all nine playable missions, the intro, the epilogue and Guardian.

## What the entry keeps

| Entry field | Source | Used by |
|---|---|---|
| `[info.names]`, by list language code | `levl` names | `new_maps::store_packages`: `[package] name` is the English one, `[list] name` the rest |
| `[info.descriptions]` | `levl` descriptions | likewise |
| `[[info.rally_points]]` | Enabled campaign insertion records, excluding mission start | The importer preserves `ordinal`, `initial_zone`, `names` and `descriptions` in source order. Launch requires the matching insertion script. |
| `halo3\level_pictures\<stem>.bitm` | `mapi` JPEG covered to 220x207 (`content::map_list::picture_rgba`), as a Halo 2 `bitm` (`h1_store::picture`) | the built map carries it; `new_maps` reads it first (below) |
| `preview.jpg` in the level's folder | `mapi` JPEG, as it is | `level_store::preview_path`: `preview.png` first, then `preview.jpg`; the list scales it to the 220x207 preview when the level has no `bitm` |
| `[info] teams` (16 bytes) | the converted scenario | the list entry's team counts, below |

A language the disc has no text for takes the English text in the list (`Entry::for_manifest`). A file the disc lacks or does not read is a printed note (`menu data: ...`) and the level is listed by its stem with Halo 1's generated card, never by a name made up. A Halo 1 level carries no `[info]` (it keeps its cards, `h2 h1 cards`); the entry's `info` is the place every game's import writes this data.

## The picture in the map

A built map has no slot of its own for a picture, so the import stores it as a bitmap tag, `halo3\level_pictures\<stem>` (`level_store::picture::key`): one linear A8R8G8B8 image of 256x256 (`map::flat_bitmap`) with the 220x207 picture in its top-left corner and one sprite naming that corner. No tag names it, so a build adds it as a root of its own (`workspace::level_sandbox::build_file`, `SANDBOX_BUILD_VERSION` 8) and the map carries it. The map list's install (`new_maps::install`) reads the same tag from the store (`level_store::picture::read`) before it looks at `preview.png` or `preview.jpg`; a level with no such tag (every Halo 1 level, a Halo 3 one imported before converter 86) keeps the files. The list reads the store, not a built image, because an image exists only after its level has been loaded once under a sandbox.

## Teams

The list entry's 16 bytes are the most teams each game type takes, indexed by the game engine number. Retail Halo 2 holds 8 for the modes that need nothing placed, 2 or 4 for the flag and bomb modes, and 0 for a mode the map lacks (a few maps lack Juggernaut). The import counts what the converted scenario has (`Report::game_type_teams`, from `Report::start_teams`, `flag_teams` and `flags`); the flags byte is 0.

| Engine number | Game type | Takes | Teams |
|---|---|---|---|
| 1 | CTF | a CTF flag spawn | the teams of the flag spawns |
| 2, 5, 6, 7 | Slayer, Race, 6 (retail Headhunter; the rules scripts' engine), Juggernaut | a starting location | the teams of the starts |
| 3 | Oddball | an oddball spawn | the teams of the starts |
| 4 | King of the Hill | a hill | the teams of the starts |
| 8 | Territories | a territory | the teams of the starts |
| 9 | Assault | a bomb spawn | the teams of the bomb spawns |

A set of teams counts the non-neutral ones, at most 8; only neutral markers serve every team (8). A mode without what it takes is 0. Race and engine 6 need markers Halo 3 maps do not convert to; the list holds 8 for them on every retail map, so they follow Slayer.

## Not verified

- **S** The retail flags byte (`+0xc50` of a list slot) is 0 on all but one retail map; its meaning is not known, so imported levels write 0.
- **S** The picture's size on the disc is not checked against the list's frame; a level whose picture does not decode is named by `new_maps` and listed with the generated card.
- The disc tiers (`disc_the_eleven_multiplayer_levels_have_their_names_descriptions_and_pictures`, `disc_every_multiplayer_map_is_listed_with_its_menu_data`) have not been run.
