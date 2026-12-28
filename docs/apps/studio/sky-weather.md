# Weather in one pick

Status: Partly built. Nothing here has been seen in a window.
Code: `crates/tools/sky-weather/src/` (`Pick`, `read`, `change`, `now`), `crates/tools/sky-weather/src/kinds.rs` (the numbers).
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
| Rain and snow | how much of each | how a drop looks, and the dry places |
| Lightning | strikes a minute | how bright, how far, thunder |
| Sound | a looping sound of the disc's for Storm and Snow, none for the others | |

The eight are Clear, Fair, Cloudy, Overcast, Rain, Storm, Snow and Mist, each
from 0 (a little) to 1 (all of it), and 0.7 when nobody says. A locked row is
left alone. `change` answers the edits, for one step of Undo, the rows they
change, and in words what did not go.

`now` reads a document's weather back: what falls says it first, then mist,
then how much of the sky the clouds cover.

Halo 2 has rain in its levels and no looping sound that is only rain, so Rain
names none.

## Words

`read` knows words and no sentences, and needs no AI. What it does not know it
names back, and does the rest.

| Kind | Examples |
|---|---|
| A weather | "raining", "stormy", "thunder and lightning", "sunny", "grey skies", "foggy" |
| With an amount in it | "drizzle", "downpour", "blizzard", "flurries" |
| An amount, before or after | "light rain", "raining hard", "rain 40%", "a bit of snow" |
| More or less than there is | "more rain", "harder", "less" |
| An hour | "at dusk", "misty morning", "golden hour", "at 6:30pm", "18:50" |
| Beside the weather | "rain and fog", "snow with lightning", "very windy", "calm" |
| None of it | "stop the rain", "a storm without lightning", "no clouds" |

Dawn, sunrise, evening, sunset and dusk go by when the level's own sun rises
and sets.
