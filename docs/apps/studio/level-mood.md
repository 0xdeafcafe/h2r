# Moods

Status: Built. Not seen in a window or in the game.
Code: `crates/tools/level-mood/src/` (`Mood`, `Row`, `change`, `read`, `card`), `crates/tools/level-mood/src/kinds.rs` (the numbers), `crates/tools/sky-edit/src/wash.rs` (`Wash`), `crates/platform/sky-light/src/grade.rs` (`Grade`); in Studio `crates/apps/studio/src/app/mood.rs` (`mood_set`, `mood_show`, `mood_words`), `crates/apps/studio/src/app/mood/own.rs` (a person's own), `crates/apps/studio/src/ui/screens/world/sky/mood.rs` (the tab), `crates/apps/studio/src/api/level_mood.rs` (`level_mood.*`).
Tests: `crates/tools/level-mood/src/tests.rs`, `crates/apps/studio/src/app/mood_tests.rs`, `crates/apps/studio/src/api/tests/level_mood_tests.rs`, `a_mood_card_sets_the_whole_look_in_one_step_and_the_level_names_it`.
Switch: none.

One pick changes the whole look of a level, in one step of Undo:

| Row | What a mood sets | On an original Xbox |
|---|---|---|
| Hour | how high the sun stands. A sun with a path goes to the hour that has that height, a fixed one keeps its direction | another way |
| Sky's tint, temperature, brightness | the level's own sky, piece by piece. The pieces stay | the same |
| Clouds | cover, height, size and raggedness | another way |
| Sun | strength, colour and glow. At night a moon where the sun would be | another way |
| Sky light | what the sky gives beside the sun, and the gradient behind the pieces | another way |
| Fog | where it begins, where it is thickest, how much it hides. Its colour is the sky's, each way its own | the same |
| Rain, snow, ash, lightning | how much of each | Halo 2's flat sheets, no lightning |
| Wind | speed and gusts | another way |
| Water, sound | the look of the level's own water; a looping sound of the disc's | left out |
| Lamps | the hue of the lights placed in the level ([lamps](#lamps)) | the same |
| Picture, contrast, colour | the exposure in stops; the grade of the map | left out |

The tab's band **Original Xbox** lists the rows by `Row::on_xbox`. The export does
not read that list: a change to what it writes needs a change there too.

## A mood is light

A mood gives the sun one hue and the light of the sky another, so what faces
the sun and what does not differ in colour. It never lays one colour over the
picture. The tests of `level-mood` hold each of the twelve to this:

| Guard | Why |
|---|---|
| Sun and shade differ in hue by a least amount in moods with a sun | a flat wash has one hue |
| The tint over the level's own sky is limited | grass stays green, rock grey |
| The range from dark to bright is kept | blacks and highlights stay |
| Saturation is bounded | no poster colours |
| Players stand out from the ground, at night too | multiplayer levels stay readable |

They measure the crate's own small valley (`picture.rs`), which the cards also
show. It is a stand-in with one sun and one sky, not the renderer.

## The twelve

Bright day, Golden hour, Cold morning, Moody, Moonlit night, Big storm, Deep
fog, Dust, Ash fall, Winter, Tropical and After the rain. `Mood::about` has a
line for each.

**How strong** goes from the level as it was (0) to the whole mood (1); 0.85
with none given. **Mix in another** blends a second mood into the first. What
cannot be blended, such as the sound, comes from the larger share.

## Lamps

`lamp.rs` moves the two colours of each light tag that a placed light has, and
`app/mood/lamps.rs` writes them, in the mood's own step of Undo.

| A lamp | |
|---|---|
| How bright it is | stays |
| Its hue | goes at most 0.8 of the way to the mood's. The stronger the lamp's own colour, the less it goes, so a red light by a red base stays red |
| Two lights of one tag | change together, as in the game |
| A light tag that is still to come, or that cannot be written | is left alone. With no other lamp the row is off and says so |
| Its light in the baked lightmap | stays until the level's light is baked again |

The row has the hue as a colour to set by hand. The colours are the tags', so
Save keeps them as it keeps any change of a tag.

## What stays

| | |
|---|---|
| The level's own sky | always. A mood starts from the sky the level has, or the one it was built with (`App::sky_to_change`), and refuses with the reason when that cannot be read. A weather card does the same |
| What was changed by hand since the pick | when the strength or the mix changes. The row says it was changed, and its arrow puts the mood's own back |
| A locked row | whatever is picked. The Water row's lock is **Goes with the mood** in the [Water pane](water-and-sky.md#how-it-looks), the other way round |
| Water the level came with | always. Only a style and a shore can be set on it, so a mood changes the level's own water and says that it leaves the rest |
| What was added by hand, or taken away | clouds, fogs and layers are matched one by one |

Another mood starts again from the level as it was before the first one, so
moods do not pile up. **Take the mood off** goes back there and keeps what was
changed by hand.

## Your own

**Keep as my mood** at the foot of the tab keeps how the level looks as a mood
beside the twelve, on every level: its light, sky, clouds, fog, weather, wind,
lamps, sound and picture, what was changed by hand among them. The level stays as it
is.

| | |
|---|---|
| Read off the level | the numbers a mood is made of (`Own::of` in `own.rs`), at the hour the level has. The pieces of its sky, its lights and its ground stay with the level; of its lamps it has the hue they have together |
| Water | the look most of the level's own water has. A level with none keeps a mood that leaves water as it is |
| Given | all of it, not 85%: it is how a level looked. It is mixed, locked and made weaker like the twelve |
| Kept in | `studio/my-moods.json` in Studio's data folder (`app/mood/own.rs`), in the browser in the page's own files. It is no part of a level or a package |
| **My moods** | a row for each: its name to type over, and a way to take it away. Undo does not bring one back |

A level keeps all of the mood it was given, so it opens the same for a person
who never kept that one, and after it is taken off the cards.

**Give it to…** has the level's mood wait and goes to the list of levels. The
level that is opened next gets it, as strong and with the same mix, as one step
of that level's Undo. What was changed by hand does not go with it: keep the
look as a mood of your own first. The tab says what waits, and the button takes
it back until then. A level that cannot take a mood says why, and the mood
waits no more.

## Kept with the level

`sources/<map>/mood.json`, beside the level's `sky.json`, is written as the
mood changes (`Held` in `app/mood.rs`, `level_docs`). It has the mood, how
strong it is, the mix and the locks, and the level as it was before the mood
and as the mood left it. A level that is opened again therefore says which mood
it has, can have it made weaker or taken off, and still marks what was changed
by hand. A lock is a step of Undo of its own.

How the picture is drawn (exposure, contrast, colour) goes to the level's
environment file at the same time. A level's fog and the colours of its lamps
are written by Save: a mood whose fog or lamps were never saved says on opening
that they were changed by hand.

A `mood.json` that does not read is left as it is. The tab says why, and gives
no mood until it is mended or taken away. A recipe of a map does not share the
file: the look is in `sky.json`, without the name of the mood.

## The tab

**Mood** is the first tab of **Sky and weather**
([water-and-sky.md](water-and-sky.md#the-sky-tool)), and the first row of the
level's list says which mood it has.

| From the top | Does |
|---|---|
| Words, and **Set it** or Return | "moody at dusk with a rough sea": a mood, with an hour, a weather or a water beside it |
| Twelve cards | pointing at one shows its sky in the level's picture until the pointer leaves. A press gives it to the level |
| **How strong** | one drag is one step of Undo |
| **Mix in another** | a second mood and how much of it |
| **What Golden hour set** | a row for each thing, with a lock and an arrow back |
| **Original Xbox** | what goes across the same, another way or not at all |
| **My moods** | [your own](#your-own), to name and to take away. There once one is kept |
| **Keep as my mood**, **Give it to…** | [the same](#your-own). They stay in sight at the foot |

A row that does nothing here is off and says why. Under Retail lighting there
are no clouds, fog or weather of ours and no grade, so those rows are off.

## Contrast and colour

`Grade` in the level's environment document has `contrast` (0 to 0.5) and
`colour` (0.5 to 1.3). They replace the two numbers of the same name in the
renderer's Glamour pass, for that map and under Evolve only
([glamour.md](../../engine/native-render/post/glamour.md)). A map that sets
neither is drawn as it was, and its document has no `grade`. Studio's own
picture has no Glamour pass, so both are seen in the game only.

## By an agent

| Method | Does |
|---|---|
| `level_mood.list` | the moods and the rows, by the names the other calls take |
| `level_mood.state` | the mood the open level has, and each row |
| `level_mood.set` | gives one, changes how strong it is or the mix, locks rows, or takes it off with `mood: null` |
| `level_mood.words` | the same by words |
| `level_mood.adjust` | the tint, temperature, brightness, lamps, contrast and colour by hand |
| `level_mood.keep` | keeps how the level looks as a mood of the person's own |
| `level_mood.rename`, `level_mood.remove` | names one of those, or takes it away. They need no level |
| `level_mood.give` | has the level's mood wait for the level that `doc.open` opens next |

## Where the numbers come from

The numbers in `kinds.rs` are chosen, not computed. These are what they were
chosen by:

| Light | Measured | Source |
|---|---|---|
| Sun at sunrise and sunset | 1,850 K | [Colour temperature](https://en.wikipedia.org/wiki/Color_temperature) |
| Daylight, sun overhead | 5,500 to 6,000 K | the same |
| Overcast | 6,500 K | the same |
| Clear blue sky | 15,000 to 27,000 K | the same |
| Sunlight against shade under a blue sky | 111,000 and 20,000 lux | [Daylight](https://en.wikipedia.org/wiki/Daylight) |
| Overcast midday, extreme storm | 1,000 to 2,000 and under 200 lux | the same |
| Full moon | 0.25 lux | the same |
| Golden hour | sun from 6 degrees up to 4 below | [PhotoPills](https://www.photopills.com/articles/mastering-golden-hour-blue-hour-magic-hours-and-twilights) |

Moonlit night is far brighter than a full moon, so that players can be seen.
Golden hour has its sun at 10 degrees, above the measured band, so that more of
the ground is lit.

## Limits

- The cards show a small valley, not the open level.
- Pointing at a card shows its sky, not its exposure or its grade.
- A mood changes no lamp that is an effect or a glowing surface.

## Not verified

- How any of the twelve looks in the renderer, on any level.
- How Evolve's own strengthening of the sun adds to Golden hour's warmth.
