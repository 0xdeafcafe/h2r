# Halo 3 level info: names, descriptions, pictures and teams

Status: Built. `h2 import halo3` writes each multiplayer level's name, description and picture from Halo 3's own menu files, and its teams per game type from the converted scenario; the map list shows them. Not yet seen in game.
Code: `crates/games/h3-map/src/level_info.rs` (`LevelInfo`, `picture_jpeg`, `read_info`, `read_picture`), `crates/apps/cmd-h1/src/h3_store_info.rs` (`read`, `info_of`), `crates/games/h3-convert/src/scenario.rs` (`Report::game_type_teams`), `crates/games/h1-store/src/level.rs` (`LevelInfo`, `preview_path`), `crates/extensions/game-core/src/new_maps.rs` (`store_packages`). Tests: `h3-map/src/level_info_tests.rs` (invented files; the disc tier reads the 11 multiplayer levels), `cmd-h1/src/h3_store_info.rs`, `h3-convert/src/scenario_tests.rs`, `h1-store/tests/it.rs`, `game-core/src/new_maps/tests.rs`.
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
  entry --> list[game_core::new_maps: the map list's entry]
  jpg --> list
```

## Where the disc keeps it

Halo 3 keeps each multiplayer level's menu data in two chunked files beside its maps, not in a tag of `mainmenu.map`. Both start with a `_blf` header chunk (`0x30` bytes), then chunks of `signature, size (with the 12-byte header), version (u16, u16)`, then `_eof`. All integers are big-endian.

| File | Chunk | Body, from the chunk's start |
|---|---|---|
| `maps/info/<map>.mapinfo` | `levl` 3.1 | `+0xc` map id (u32); `+0x14` 12 names of 32 UTF-16BE units; `+0x314` 12 descriptions of 128 units; `+0xf14` the picture's file stem (256 ASCII); `+0x1014` the scenario's name (256) |
| `maps/images/m_<map>.blf` | `mapi` 1.1 | `+0x10` the picture's byte count (u32); `+0x14` a JPEG |

The 12 text slots are English, Japanese, German, French, Spanish, Mexican Spanish, Italian, Korean, Traditional and Simplified Chinese, Portuguese, Polish (`h3_map::level_info::LANGUAGES`). A slot with no text is empty. The map list holds 9 languages (`content::manifest::LANGUAGES`); the import takes the slots of the same languages (`h3_store_info::CODES`) and drops the two Spanish and Chinese variants the list has no row for.

The eleven multiplayer levels each have both files. Campaign levels have a `.mapinfo` too; the import reads only the multiplayer ones.

## What the entry keeps

| Entry field | Source | Used by |
|---|---|---|
| `[info.names]`, by list language code | `levl` names | `new_maps::store_packages`: `[package] name` is the English one, `[list] name` the rest |
| `[info.descriptions]` | `levl` descriptions | likewise |
| `preview.jpg` in the level's folder | `mapi` JPEG, as it is | `h1_store::preview_path`: `preview.png` first, then `preview.jpg`; the list scales it to the 220x207 preview |
| `[info] teams` (16 bytes) | the converted scenario | the list entry's team counts, below |

A language the disc has no text for takes the English text in the list (`Entry::for_manifest`). A file the disc lacks or does not read is a printed note (`menu data: ...`) and the level is listed by its stem with Halo 1's generated card, never by a name made up. A Halo 1 level carries no `[info]` (it keeps its cards, `h2 h1 cards`); the entry's `info` is the place every game's import writes this data.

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
- The disc tier (`disc_the_eleven_multiplayer_levels_have_their_names_descriptions_and_pictures`) has not been run.
