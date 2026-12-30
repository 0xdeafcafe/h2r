# Weather: rain, snow, ash and lightning in the air

Status: Partial. The frame graph draws it from a sky document or a level's own weather tag. It has not been looked at in a game, and its cost has not been measured.
Code: `crates/engine/native-render/src/falling.rs` (`Level`, `Weather`, `Falling::apply`), `falling/roofs.rs` (`Roofs`), `falling.wgsl`, `air_shown.wgsl`, `lightning.rs` (`Storm`, `Strike`), `frame_graph.rs` (`Walk::falling`); `crates/extensions/level-air/src/lib.rs` (`LevelAir`, `of_tag`); `crates/extensions/game-render/src/level_air.rs`; `crates/extensions/game-core/src/sound_feed/weather.rs`.
Switch: `graphics.soften_flashes`; `pass.weather` leaves it out, with the original's sheets.

Under Evolve what falls is drawn as things in the air round the eye, lit by all
the light there is. Retail draws the original's flat sheets and none of this,
whatever is in force (`falling::drawn_with`). A frame never has both: while
this stands in, the sheets are left out (`falling::stands_in`).

```text
 clock, wind ─► how far the air has carried each kind
                    │
 number of a drop ──┴─► its place in a box that goes with the eye ─► roof? ─► its light ─► a quad
```

| Part | What |
|---|---|
| Near | drops, flakes and ashes in two boxes, 8 and 24 units wide, a quad each. One that leaves a box by a side comes in at the other. Nothing is stored: a place comes from the number, the clock and the eye |
| Far | upright sheets past the boxes, three each way over the ground from 10 units off. They stand still in the world, each with a pattern the air carries, so heavy rain is seen at a distance |
| Rain | streaks along the way they go past the eye |
| Snow | flakes that drift aside as they fall |
| Ash | flakes that tumble slowly. Under a warm tint an eighth of them are embers, which give light |
| Wind | the document's, with gusts. Each kind takes its share of it (`taken`) |
| Its light | the sun or moon, the sky and the ground's light as the mist has them (`Light::noted`), the eight lamps that matter most at the eye, the game's own among them, and lightning |
| Hidden by | the scene's depth, softly near a surface; the mist gathered in front of it; the document's fog |
| Place in the frame | after the mist, in one pass, `Weather composite`, for each game view |

## How bright it is

What falls and the mist are stored by one curve, `1 - e^(-0.9x)`
(`air_shown.wgsl`, `air_shown`). A sky of the level's own, and the ground under
it, are drawn by a gamma of 2.2, which shows the same light far brighter.

```text
 sun, sky and ground light on the thing ─► air_by_day ─┐
 lamps, lightning, a mist's own glow ──────────────────┴─► air_shown ─► the scene
```

| Light | How it is shown |
|---|---|
| By day under a sky of the level's own | as that sky shows it: `x^(1/2.2)` to 0.8 of white, then bending so that it never quite reaches white (`air_as_sky`) |
| At night under one | by the exposure alone. Mists made for a night have the brightness they were made with |
| Between the two | by how bright the light from above is: none of it at a luma of 0.03, all of it from 0.1 (`own_light::by_day`). A rainy noon has 0.18 and a sun on the horizon 0.1 |
| The hour's light, on any other level | by the exposure alone |
| Snow that is the level's own (its `weat` tag's) | white by the sky's curve whatever the hour, as the original's flakes are (`falling::Level::lit`) |
| Lamps, lightning, embers, a mist's glow | by the exposure alone, on every level |

| At 13:00 | Snow, of 255 | Rain | Mist, the sun behind the eye | The sky over the horizon |
|---|---|---|---|---|
| Clear | 175, 186, 209 | 154, 167, 191 | 116, 131, 151 | 183, 200, 217 |
| Rain clouds | 93, 95, 98 | 82, 85, 89 | 60, 65, 70 | 122, 127, 133 |

These are worked out from the sky's light, and are of a thing that hides all
behind it. Under a deck of cloud a flake is darker than the sky, since half of
the light about it is the ground's. The clouds do the same with the sky's light
on them (`clouds::light::seen_as_sky`). `air_shown/tests.rs` holds the numbers.

## Budget

| Clouds row | Most things drawn, all kinds together | Sheets each way |
|---|---|---|
| On or Off | 16,384 | 3 |
| Fast | 8,192 | 2 |

The most fall at an amount of 1, and fewer in proportion. The numbers are a
view's, so four players draw four times as many.

The cost is worked out and not measured (**S**; the pass clock
`Weather composite` would show it). At 2560 by 1440 heavy rain is about 1.3
million pixels of streaks and one draw over all 3.7 million of the view, which
reads up to six patterns a pixel for each kind that falls. The sheets are most
of it. Fast has half the streaks and four patterns. A strike adds two draws over
the view while it is seen.

## Roofs

Nothing falls under a roof. `Roofs` holds the highest thing over each cell of
the level, worked out once as a BSP loads from its opaque triangles
(`level_air::roofs_of`), at most 1024 cells a side (4 MB). A drop, a sheet and
the flash ask it of their own place, so rain stops at any roof and is seen
through a door from inside.

| Case | What happens |
|---|---|
| A dry place of the document | a roof at its ceiling over its outline, so what is under it is dry too |
| Things that move, scenery, glass and leaves | no roof |
| A level's own snow or ash, in a room its BSP gives a weather | the walls of that room are no roof, so it falls under a cliff that leans over (`level_air::drift_roofs_of`); the rooms with none and the pieces placed in the level are |
| Two floors open to the side | dry: only the highest thing counts |
| A picture in Studio | the drawn surfaces of the level's collision |

## Lightning

```text
 second of play + seed ─► Storm::strike ─► at, azimuth, distance, strength ─► flash ─► thunder at distance / 112.5
```

The strikes come from the game's tick and the document's seed, so every player
in a game sees the same ones, and a film has them again. The sum is the
document's own (`sky_edit::Sky::strikes`). They stand round the eye that sees
them.

| Part | How |
|---|---|
| Flicker | two to four strokes in 0.6 seconds (`Strike::glow`) |
| Lights | what falls, the mist, the sky and its clouds, and what of the level is open to the sky, less from further off |
| Bolt | drawn for a strike nearer than 700 units |

The clouds are lit as they lie in the picture, not from inside. The flash
throws no shadows.

### Soften flashes

Settings > Video > Display > Soften Flashes, off by default, is for people a
flash can harm. A strike then swells and goes once over 1.4 seconds, a quarter
as bright, with no flicker (`falling::soften_flashes`). The bolt dims with it.

## From the sky document

`content::air_doc` reads the weather, the wind and the fog of a sky document
([water and sky](../../../apps/studio/water-and-sky.md)). Numbers with keys are
taken at the clock's hour, or at noon with no clock.

| Level | Its weather |
|---|---|
| Made here | the document in its package (`Package::air`) |
| Of the disc, with a package's `skybox` item | the item's document, given with `level_air::install_packaged`; else the copy the map carries (`sky\weather`, [weather in a level](../../../apps/studio/weather.md#two-kinds-of-weather)) |
| Of the disc, with a `weat` tag of its own | that tag, by `of_tag` |
| Of the disc, with neither | none |

A document that says nothing of weather leaves a level its own.

`of_tag` goes by the words of the tag's name: rain, monsoon or drizzle; snow,
snowfall or blizzard; ash, embers, soot, spores or debris. A name that says none
of these (Lockout's `lockout`) goes by the kind of the tag's own particle
systems (`+0x6c`: snow, rain, rain splash, debris).

The tag gives the
speed and the wind. It falls only in a view whose scene has the original's
sheets, and comes and goes over half a second. Any other tag (a gas mine's, an
underwater haze) keeps the original's sheets under Evolve too.

## In the game

`level_air::ensure` reads the document once a map load, `built` takes a BSP's
roofs and its own weather as it loads, and `frame` puts them in force again when
the hour, the level's lights or the BSP change.

The browser host hands its packages' documents over (`web-runtime/src/content.rs`,
`mount`). The native boot does not, so there a disc level has the copy in its
map, which has no fog in it. To hand them over, in
`crates/apps/boot/src/packages.rs`, `at_boot`, beside the fog documents
([mist.md](mist.md#from-the-fog-document)):

```rust
game::level_air::install_packaged(set.loaded.iter().flat_map(|l| {
    use content::package::{Kind, Maps};
    let skies = l.package.manifest.items.iter().filter(|i| i.kind == Kind::Skybox);
    skies.filter_map(move |i| match &i.maps {
        Maps::Names(names) => Some((names.first()?.clone(), l.files.get(i.source.as_deref()?)?)),
        Maps::Scope(_) => None,
    })
}));
```

Studio's level process draws a document's weather with the same code
(`crates/apps/level-view/src/weather.rs`, `InTheAir`). It has no lamps there, and
a disc level's own weather is not in that picture.

## Sound

Heard only from the player's own disc, by the name of a tag, beside the level's
background sound and never in its place. It plays while the document's weather is
drawn and the game goes on.

| Sound | From |
|---|---|
| The one the document names | its tag, in the loaded map or in one of four levels with such sounds (`NAMED`) |
| Rain, wind | loops of the disc's levels, as loud as the rain and the wind are |
| Thunder | a crack for a near strike and a roll for a far one, so long after it as sound takes |

A disc that has none of them is silent, and the log says so once. A level's own
`weat` has its sounds in the level already.

## Not drawn

- Wet or white ground. It needs a term in the world and object materials: the
  roofs' map, how far a surface faces up, and a darker and shinier, or whiter,
  answer to the light. A pass over the finished picture would darken water and
  moving things too.
- Splashes where drops land.
- Shadows on what falls: a drop in the shade of a wall takes the sun.
- Transparents that draw after this pass lie over the rain.

## Related

[mist.md](mist.md), [clouds.md](clouds.md), [the original's weather](../objects/native-particles.md), [weather in a level](../../../apps/studio/weather.md).
