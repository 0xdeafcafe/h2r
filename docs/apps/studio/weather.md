# Weather in a level

Status: Partly built. Rain and snow are in the level and an original Xbox draws them. Retail and Evolve do not, and rain has no sound.
Code: `crates/tools/level-weather/src/lib.rs` (`now`, `Level`), `crates/tools/workspace/src/weather.rs` (`lay`, `lay_weather`), `crates/apps/level-view/src/weather.rs` (`Weather`). Tests: beside each, and `crates/tools/workspace/tests/weather_on_disc.rs`.
Switch: none.

The rain or snow of a sky document ([water and sky](water-and-sky.md)) goes
into a level as Halo 2's own weather: a `weat` tag, the clusters it falls in
and the places kept dry. The tag is the disc's, read from the person's own copy
when the level is built and scaled by the document's numbers. Nothing of it is
in the repo. Rain never falls where the level has a roof: when in doubt, a
place is dry.

## How it works

```text
 sky document ─► level_weather::now ─► the disc's weat, scaled ─┐
 the level's collision ─► Level::outside ─► wet clusters ───────┼─► each BSP
                          Level::dry ─────► weather polyhedra ──┘
```

| Step | Is |
|---|---|
| Which tag | the disc's rain or snow nearest in weight to the document's amount (`fall::TAGS`: three of rain, two of snow) |
| Its numbers | multiplied by the document's over the usual ones, so a document that changes nothing but the amount has the disc's speed and size |
| Its colour | `weather.tint`, or the light low over the document's horizon |
| Its wind | the document's way; strength and gusts by its share of the wind |
| Where it falls | clusters with a sky that have open ground under it |
| Where it does not | under every surface of the collision a person could stand under, as boxes, and in the document's own dry places |

| In the structure | At | Written |
|---|---|---|
| Weather palette | `0x84` | one entry more, naming the tag |
| Weather polyhedra | `0x8c` | the dry places |
| Clusters, weather index | `0x9c`, `+0x76` | the entry, or none |

| Level | Laid by |
|---|---|
| One of the disc's | the package's `skybox` item, with the rest of the sky (`skybox_item::apply`) |
| One made here | the map's build, after its clouds (`starter_map::sky::lay_weather`) |
| Any, weather alone | a `skybox` item whose file ends in `.weather.json` |

### The sheets

The game draws rain as sheets as large as the view, with drops between them.
`crates/platform/weather-plates` moves the sheets as the original's update
`0x00037260` does: the air in front of the eye falls and blows, and the eye
goes through it.

### In the picture

Under Evolve the World draws the document as the game does
([weather in the air](../../engine/native-render/post/weather.md)), and it is dry
under the level's roofs. Under Retail it draws the sheets from the same
document, with the tag read from the tag tree on a thread of its own. Nothing
falls while the eye is in one of the document's dry places. The roofs' dry
places are worked out by a build and the sheets do not have them, so indoors
Retail still shows rain before the eye.

## Rules and limits

| Rule | Test |
|---|---|
| At most 32 dry places in a structure: the game gathers them on its stack and does not count | `a_document_full_of_places_is_still_no_more_than_the_game_takes` |
| Too many are joined, never dropped, so ground beside them is dry too. The build says how many | the same |
| A level with weather of its own keeps where it falls and where it is dry | `a_level_keeps_the_weather_it_has_where_it_has_it` |
| A document with neither rain nor snow leaves the level as it is, its own rain too | `a_dry_document_changes_nothing` |
| Rain and snow together: the heavier falls, and the build says so | `level_weather::fall` tests |
| With no such tag on the disc the level is built without, and the build says why | `a_disc_without_the_weather_says_so_and_leaves_the_level` |
| A number with keys is taken at the hour the map stands at | |

Not in a level: lightning and thunder, and the sound of rain. A cluster has one
background sound, so rain's would take the place of the level's own.

## Evidence

- **E** The game's cap on dry places: `0x00038450` keeps 32 pointers at its `esp+0x5c`.
- **E** The update of the sheets (`0x00037260`), their first state (`0x00036f50`) and the wind (`0x0004b3d0`) have no caller in the recompiled game. `scene_extract::weather` reads what they write, which is zero in every file, so Retail and Evolve draw a sheet with no colour. Neither draws the drops (`0x000391f0`).

## Not verified

- No level with this weather has been looked at in a game, on an original Xbox or in Studio's World.
- Whether the sheets at the document's usual numbers look as heavy as its amount says.

## Related

- [Water and sky](water-and-sky.md), [fog and mist](design/fog.md)
- [Particles and weather in the renderer](../../engine/native-render/objects/native-particles.md)
