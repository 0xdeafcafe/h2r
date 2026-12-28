# Weather in one pick

Status: Built. Nothing here has been seen in a window.
Code: `crates/tools/sky-weather/src/` (`Pick`, `read`, `change`, `now`), `crates/tools/sky-weather/src/kinds.rs` (the numbers); in Studio `crates/apps/studio/src/app/weather.rs` (`weather_set`, `weather_words`, `weather_show`), `crates/apps/studio/src/ui/screens/world/sky/weather.rs` (the tab), `crates/apps/studio/src/app/commands/bar/said.rs` (the search), `crates/apps/studio/src/api/level_sky.rs` (`level_sky.weather`).
Tests: `crates/tools/sky-weather/src/`, `a_weather_card_sets_all_of_the_sky_in_one_step_and_a_locked_row_stays`, `words_for_the_weather_and_the_water_are_a_row_of_their_own`; the walk `make_it_rain_in_one_pick`.
Switch: none.

One pick, or a few plain words, sets everything a weather is made of in the
level's sky document ([water-and-sky.md](water-and-sky.md), "The sky"):

| Row | What a weather sets | What stays |
|---|---|---|
| Hour | only when the words name one | how the clock runs, the sun's way |
| Clouds | cover, height, size, raggedness and drift of the nearest layer of clouds, which is added when there is none | its tint, its seed, stars, moon, ring and pieces |
| Sun | strength and the glow round it | colour, size, reddening |
| Sky light | the gradient, with a horizon that is warm under a low sun in fair weather; the light from above and below | a picture behind the sky, which is dimmed and tinted, and a plain colour |
| Fog | the fog that is everywhere, added when there is none | every fog with a place of its own |
| Wind | speed and gusts | the way it blows |
| Rain, snow and ash | how much of each | how a drop looks, and the dry places |
| Lightning | strikes a minute | how bright, how far, thunder |
| Sound | a looping sound of the disc's for Storm and Snow, none for the others | |

The nine are Clear, Fair, Cloudy, Overcast, Rain, Storm, Snow, Ash and Mist, each
from 0 (a little) to 1 (all of it), and 0.7 when nobody says. A locked row is
left alone. `change` answers the edits, for one step of Undo, the rows they
change, and in words what did not go.

`now` reads a document's weather back: what falls says it first, then mist,
then how much of the sky the clouds cover.

Ash is a dim, warm light: brown at the horizon, so the haze is brown too, slow
flakes and hardly a wind.

Halo 2 has rain in its levels and no looping sound that is only rain, so Rain
names none. Ash has none either.

The changes start from the sky the level has. A level of the disc with none of
its own document yet starts from the sky it was built with, so its skybox stays
(`App::sky_to_change`). When that sky cannot be read the weather is refused, with
the reason, and nothing changes. To change the whole look at once there are
[moods](level-mood.md).

## The Weather tab

The second of the five tabs of **Sky and weather**
([water-and-sky.md](water-and-sky.md#the-sky-tool)).

| From the top | Does |
|---|---|
| Words, and **Set it** or Return | what they ask for; what was not known is named under them |
| Nine cards | pointing at one shows it in the level's picture until the pointer leaves. A press gives it to the level |
| **How much** | the same weather, more or less of it. One drag is one step of Undo |
| **Time of day** | the day line, the hour and whether the day runs |
| **What Rain set** | a row for each thing it changed, to change by itself |

**Lock** beside the tabs has a tick for each row a weather is to
leave alone. A line under the rows says which look
of the game has what: Evolve all of it, Retail and an original Xbox Halo 2's own
flat sheets and no lightning.

The search knows the same words: "make it rain" or "stormy night" is its first
row. An agent has `level_sky.weather`
([the agent API](agent-api/agent-api-extensions.md#sky-and-water-of-a-level)).
In the level's list the row **Sky and weather** says the weather and the hour.
Under it are **Rain**, **Snow** or **Ash** while one falls, **Clouds** and **Fog**, and
each opens its tab.

## The bar over the picture

| | Does |
|---|---|
| **From the level**, **From outside** | on the Clouds tab, in the place of **Drag turns**: moves the picture out until the whole level is in it with the sky over it, and back to where it was, or to a player start, looking up (`app/sky_from.rs`) |
| **Run the day** | starts or pauses the clock |
| **Hold to see before** | the sky from before its last change, in the picture for as long as the button or Space is down (`App::sky_before`). Its tooltip says which: "Rain, 18:50". The level keeps its own. It is off with no change to look behind, and when the level had the sky it was built with |

It shows the sky and its light. The mist of a level of the disc and the clouds
with depth stay as they are, as with a card that is pointed at.

In the picture's corner stand the weather, the hour and, while something falls,
how many places stay dry: "Dry in 14 places". The row **Dry under roofs** has
the same number. It is a build's own count (`workspace::dry_places`) of the
level as it was last saved, made on a thread of its own; until it is there the
row says "Counting". The browser has no such row.

An agent looks from either with `view.camera {from}`, and reads `before` and
`dry` in `level_sky.state`.

## Words

`read` knows words and no sentences, and needs no AI. What it does not know it
names back, and does the rest.

| Kind | Examples |
|---|---|
| A weather | "raining", "stormy", "thunder and lightning", "sunny", "grey skies", "foggy", "ashfall", "volcano" |
| With an amount in it | "drizzle", "downpour", "blizzard", "flurries", "embers", "eruption" |
| An amount, before or after | "light rain", "raining hard", "rain 40%", "a bit of snow" |
| More or less than there is | "more rain", "harder", "less" |
| An hour | "at dusk", "misty morning", "golden hour", "at 6:30pm", "18:50" |
| Beside the weather | "rain and fog", "snow with lightning", "very windy", "calm" |
| None of it | "stop the rain", "a storm without lightning", "no clouds" |

Dawn, sunrise, evening, sunset and dusk go by when the level's own sun rises
and sets.
