//! Plain words as a mood: "moody at dusk with a rough sea". What is no mood
//! and no water is read as an hour or a weather (`sky_weather::read`), and a
//! word that means nothing is named back.

use sky_weather::Pick;

use crate::Mood;

/// What words came to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Said {
    pub mood: Option<Mood>,
    /// How strong, when that was said.
    pub strong: Option<f32>,
    /// A look of water, by its name.
    pub water: Option<&'static str>,
    /// An hour or a weather beside the mood.
    pub beside: Pick,
    /// The words that mean nothing here, as they were written.
    pub unknown: Vec<String>,
}

impl Said {
    pub fn is_empty(&self) -> bool {
        self.mood.is_none() && self.water.is_none() && self.beside.is_empty()
    }

    /// The unknown words as one line, or none.
    pub fn problem(&self) -> Option<String> {
        let words: Vec<String> = self.unknown.iter().map(|word| format!("\u{201c}{word}\u{201d}")).collect();
        let (last, first) = words.split_last()?;
        let named = if first.is_empty() { last.clone() } else { format!("{} and {last}", first.join(", ")) };
        let what = if self.is_empty() { "Nothing was changed: I do not know" } else { "I do not know" };
        Some(format!("{what} {named}. Try a mood, an hour and a water, such as \u{201c}moody at dusk with a rough sea\u{201d}"))
    }
}

/// Words that name a mood, the longest first.
const MOODS: &[(&[&str], Mood)] = &[
    (&["after", "the", "rain"], Mood::AfterTheRain),
    (&["after", "the", "storm"], Mood::AfterTheRain),
    (&["after", "rain"], Mood::AfterTheRain),
    (&["bright", "day"], Mood::BrightDay),
    (&["sunny", "day"], Mood::BrightDay),
    (&["golden", "hour"], Mood::GoldenHour),
    (&["cold", "morning"], Mood::ColdMorning),
    (&["frosty", "morning"], Mood::ColdMorning),
    (&["moonlit", "night"], Mood::MoonlitNight),
    (&["big", "storm"], Mood::BigStorm),
    (&["deep", "fog"], Mood::DeepFog),
    (&["thick", "fog"], Mood::DeepFog),
    (&["dust", "storm"], Mood::Dust),
    (&["ash", "fall"], Mood::AshFall),
    (&["golden"], Mood::GoldenHour),
    (&["moody"], Mood::Moody),
    (&["brooding"], Mood::Moody),
    (&["gloomy"], Mood::Moody),
    (&["moonlit"], Mood::MoonlitNight),
    (&["moonlight"], Mood::MoonlitNight),
    (&["dust"], Mood::Dust),
    (&["dusty"], Mood::Dust),
    (&["ashfall"], Mood::AshFall),
    (&["winter"], Mood::Winter),
    (&["wintry"], Mood::Winter),
    (&["tropical"], Mood::Tropical),
];

const WATERS: &[(&[&str], &str)] = &[
    (&["rough", "sea"], "sea"),
    (&["rough", "water"], "sea"),
    (&["calm", "water"], "lake"),
    (&["clear", "water"], "shallows"),
    (&["ice", "melt"], "ice melt"),
    (&["sea"], "sea"),
    (&["ocean"], "sea"),
    (&["lake"], "lake"),
    (&["river"], "river"),
    (&["marsh"], "marsh"),
    (&["swamp"], "marsh"),
    (&["shallows"], "shallows"),
];

const STRONG: &[(&[&str], f32)] = &[
    (&["a", "touch", "of"], 0.25),
    (&["a", "little"], 0.4),
    (&["slightly"], 0.4),
    (&["half"], 0.5),
    (&["very"], 1.0),
    (&["fully"], 1.0),
];

/// Takes the first of `table` that is in `words` out of them.
fn taken<T: Copy>(words: &mut Vec<String>, table: &[(&[&str], T)]) -> Option<T> {
    table.iter().find_map(|(said, means)| {
        let at = words.windows(said.len()).position(|w| w.iter().zip(*said).all(|(a, b)| a.eq_ignore_ascii_case(b)))?;
        words.drain(at..at + said.len());
        Some(*means)
    })
}

/// What `words` ask for.
pub fn read(words: &str) -> Said {
    let trimmed = |word: &str| word.trim_matches(|c: char| !c.is_alphanumeric() && c != '%').to_owned();
    let mut left: Vec<String> = words.split_whitespace().map(trimmed).filter(|word| !word.is_empty()).collect();
    let mood = taken(&mut left, MOODS);
    let water = taken(&mut left, WATERS);
    // Without a mood an amount is the weather's.
    let strong = mood.and_then(|_| taken(&mut left, STRONG));
    let rest = sky_weather::read(&left.join(" "));
    Said { mood, strong, water, beside: rest.pick, unknown: rest.unknown }
}
