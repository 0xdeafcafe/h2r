//! Plain words as a pick: "raining at dusk", "a light snow", "stormy night".
//! There is no guessing. A word that means nothing here is named back.

use crate::{Amount, Pick, Row, Weather, When};

/// What words came to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Said {
    pub pick: Pick,
    /// The words that mean nothing here, as they were written.
    pub unknown: Vec<String>,
}

impl Said {
    /// The unknown words as one line, or none.
    pub fn problem(&self) -> Option<String> {
        let words: Vec<String> = self.unknown.iter().map(|word| format!("\u{201c}{word}\u{201d}")).collect();
        let (last, first) = words.split_last()?;
        let named = if first.is_empty() { last.clone() } else { format!("{} and {last}", first.join(", ")) };
        let what = if self.pick.is_empty() { "Nothing was changed: I do not know" } else { "I do not know" };
        Some(format!("{what} {named}. Try a weather and a time, such as \u{201c}light rain at dusk\u{201d}"))
    }
}

/// One thing a word can mean.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Means {
    Weather(Weather),
    /// A weather with so much of it in the word: a drizzle, a downpour.
    So(Weather, f32),
    /// So much of what is said next, or of what was said last.
    Much(f32),
    More(f32),
    Hour(When),
    /// A wind in world units a second.
    Wind(f32),
    Lightning,
    /// There is to be none of what is said next.
    No,
    /// A joining word, which ends a "no".
    And,
    Nothing,
}

use Means::{And, Hour, Lightning, More, Much, No, Nothing, So, Wind};

const fn of(weather: Weather) -> Means {
    Means::Weather(weather)
}

/// Words that mean something together, tried before each word alone. The
/// longest come first.
const TOGETHER: &[(&[&str], Means)] = &[
    (&["middle", "of", "the", "night"], Hour(When::Midnight)),
    (&["middle", "of", "the", "day"], Hour(When::Noon)),
    (&["cats", "and", "dogs"], Much(1.0)),
    (&["thunder", "and", "lightning"], Lightning),
    (&["lightning", "and", "thunder"], Lightning),
    (&["crack", "of", "dawn"], Hour(When::Dawn)),
    (&["thunder", "storm"], of(Weather::Storm)),
    (&["thunder", "storms"], of(Weather::Storm)),
    (&["rain", "storm"], of(Weather::Storm)),
    (&["snow", "storm"], So(Weather::Snow, 1.0)),
    (&["ash", "storm"], So(Weather::Ash, 1.0)),
    (&["ash", "cloud"], of(Weather::Ash)),
    (&["golden", "hour"], Hour(When::Evening)),
    (&["blue", "hour"], Hour(When::Dusk)),
    (&["first", "light"], Hour(When::Dawn)),
    (&["day", "break"], Hour(When::Dawn)),
    (&["sun", "rise"], Hour(When::Sunrise)),
    (&["sun", "set"], Hour(When::Sunset)),
    (&["sun", "down"], Hour(When::Sunset)),
    (&["sun", "up"], Hour(When::Sunrise)),
    (&["early", "morning"], Hour(When::Sunrise)),
    (&["late", "morning"], Hour(When::At(11.0))),
    (&["early", "afternoon"], Hour(When::At(13.5))),
    (&["late", "afternoon"], Hour(When::At(16.5))),
    (&["early", "evening"], Hour(When::Evening)),
    (&["late", "evening"], Hour(When::Dusk)),
    (&["late", "at", "night"], Hour(When::Night)),
    (&["at", "night"], Hour(When::Night)),
    (&["mid", "day"], Hour(When::Noon)),
    (&["high", "noon"], Hour(When::Noon)),
    (&["day", "time"], Hour(When::At(13.0))),
    (&["night", "time"], Hour(When::Night)),
    (&["partly", "cloudy"], of(Weather::Fair)),
    (&["partly", "sunny"], of(Weather::Fair)),
    (&["mostly", "sunny"], of(Weather::Fair)),
    (&["mostly", "clear"], of(Weather::Fair)),
    (&["mostly", "cloudy"], So(Weather::Cloudy, 0.9)),
    (&["some", "clouds"], of(Weather::Fair)),
    (&["some", "cloud"], of(Weather::Fair)),
    (&["few", "clouds"], So(Weather::Fair, 0.2)),
    (&["broken", "clouds"], of(Weather::Cloudy)),
    (&["broken", "cloud"], of(Weather::Cloudy)),
    (&["blue", "sky"], of(Weather::Clear)),
    (&["blue", "skies"], of(Weather::Clear)),
    (&["grey", "sky"], of(Weather::Overcast)),
    (&["grey", "skies"], of(Weather::Overcast)),
    (&["a", "little"], Much(0.3)),
    (&["a", "bit"], Much(0.3)),
    (&["a", "lot"], Much(1.0)),
    (&["a", "touch"], Much(0.15)),
];

fn word(word: &str) -> Option<Means> {
    Some(match word {
        "clear" | "clears" | "clearing" | "cloudless" | "sunny" | "sunshine" | "sun" | "bright" | "unclouded" => {
            of(Weather::Clear)
        }
        "fair" | "fine" | "pleasant" | "nice" => of(Weather::Fair),
        "cloud" | "clouds" | "cloudy" | "clouded" | "cloudier" => of(Weather::Cloudy),
        "overcast" | "grey" | "gray" | "gloomy" | "dull" | "dreary" => of(Weather::Overcast),
        "rain" | "rains" | "raining" | "rainy" | "rained" | "rainfall" | "wet" | "rainier" => of(Weather::Rain),
        "drizzle" | "drizzling" | "drizzly" | "spitting" => So(Weather::Rain, 0.1),
        "shower" | "showers" | "showery" => So(Weather::Rain, 0.4),
        "pouring" | "downpour" | "torrential" | "bucketing" | "monsoon" | "deluge" => So(Weather::Rain, 1.0),
        "storm" | "storms" | "stormy" | "storming" | "thunderstorm" | "thunderstorms" | "rainstorm" | "tempest" => {
            of(Weather::Storm)
        }
        "snow" | "snows" | "snowing" | "snowy" | "snowfall" | "snowed" | "wintry" => of(Weather::Snow),
        "flurry" | "flurries" => So(Weather::Snow, 0.2),
        "blizzard" | "snowstorm" | "whiteout" => So(Weather::Snow, 1.0),
        "ash" | "ashes" | "ashy" | "ashfall" | "smoky" | "volcano" | "volcanic" => of(Weather::Ash),
        "ember" | "embers" | "cinders" => So(Weather::Ash, 0.3),
        "eruption" | "erupting" => So(Weather::Ash, 1.0),
        "mist" | "misty" | "mists" | "fog" | "foggy" | "fogs" => of(Weather::Mist),
        "haze" | "hazy" => So(Weather::Mist, 0.0),
        "murky" => So(Weather::Mist, 0.8),
        "thunder" | "lightning" | "thundery" | "thundering" => Lightning,

        "light" | "lightly" | "slight" | "slightly" | "gentle" | "gently" | "soft" | "softly" | "little" | "thin"
        | "faint" | "patchy" => Much(0.3),
        "medium" | "moderate" | "moderately" | "normal" => Much(0.6),
        "heavy" | "heavily" | "hard" | "thick" | "thickly" | "dense" | "strong" | "strongly" | "very" | "big"
        | "really" | "severe" | "violent" | "extreme" | "lots" | "wild" => Much(1.0),
        "half" => Much(0.5),
        "full" | "fully" | "completely" | "totally" => Much(1.0),
        "more" | "heavier" | "harder" | "thicker" | "stronger" | "worse" => More(0.25),
        "less" | "lighter" | "thinner" | "weaker" | "softer" | "fewer" => More(-0.25),

        "windy" | "wind" | "winds" | "blustery" | "gusty" | "blowing" => Wind(7.0),
        "breeze" | "breezy" => Wind(3.0),
        "gale" | "gales" | "hurricane" | "howling" => Wind(15.0),
        "calm" | "still" | "windless" => Wind(0.0),

        "dawn" | "daybreak" => Hour(When::Dawn),
        "sunrise" | "sunup" => Hour(When::Sunrise),
        "morning" => Hour(When::Morning),
        "noon" | "midday" | "lunchtime" => Hour(When::Noon),
        "afternoon" => Hour(When::Afternoon),
        "daytime" | "daylight" => Hour(When::At(13.0)),
        "evening" => Hour(When::Evening),
        "sunset" | "sundown" => Hour(When::Sunset),
        "dusk" | "twilight" | "gloaming" | "nightfall" => Hour(When::Dusk),
        "night" | "nighttime" | "tonight" | "dark" => Hour(When::Night),
        "midnight" => Hour(When::Midnight),

        "no" | "not" | "without" | "stop" | "stops" | "never" | "remove" | "isnt" | "dont" | "off" => No,
        "and" | "with" | "but" | "then" | "plus" | "under" | "in" | "at" | "on" => And,

        "it" | "its" | "is" | "be" | "being" | "been" | "make" | "makes" | "let" | "lets" | "a" | "an" | "the" | "to"
        | "of" | "i" | "id" | "im" | "want" | "would" | "like" | "please" | "some" | "set" | "put" | "give" | "me"
        | "my" | "this" | "that" | "there" | "should" | "have" | "has" | "add" | "day" | "days" | "sky" | "skies"
        | "weather" | "level" | "map" | "outside" | "now" | "go" | "going" | "get" | "gets" | "turn" | "start"
        | "starts" | "starting" | "time" | "hour" | "around" | "about" | "just" | "up" | "for" | "so" | "falling"
        | "fall" | "coming" | "down" | "everywhere" | "feel" | "look" | "looks" | "change" | "try" | "can" | "you"
        | "we" | "over" | "during" | "by" | "while" | "bit" | "much" | "into" | "clock" | "oclock"
        | "all" | "conditions" | "scene" | "early" | "late" | "maybe" => Nothing,
        _ => return None,
    })
}

/// Words in the order they were written, each as it was and as it is looked
/// for.
fn split(words: &str) -> Vec<(String, String)> {
    let part = |c: char| c.is_whitespace() || matches!(c, ',' | ';' | '!' | '?' | '(' | ')' | '"' | '/' | '-' | '\u{201c}' | '\u{201d}');
    let pieces = words.split(part).map(|word| word.trim_end_matches(['.', ':'])).filter(|word| !word.is_empty());
    pieces.map(|word| (word.to_owned(), word.to_lowercase().replace(['\'', '\u{2019}'], ""))).collect()
}

/// A share: `70%`.
fn share(word: &str) -> Option<f32> {
    let of: f32 = word.strip_suffix('%')?.parse().ok()?;
    (0.0..=100.0).contains(&of).then_some(of / 100.0)
}

/// An hour by the clock: `18:50`, `6pm`, `6.30pm`, or `6` before `pm` or
/// `oclock`. Answers how many words it took.
fn clock(word: &str, next: Option<&str>, after_at: bool) -> Option<(f32, usize)> {
    let half = |word: &str| word.strip_suffix("am").map(|n| (n.to_owned(), 0.0)).or(word.strip_suffix("pm").map(|n| (n.to_owned(), 12.0)));
    let (digits, noon, took) = match (half(word), next) {
        (Some((digits, noon)), _) => (digits, Some(noon), 1),
        (None, Some("am")) => (word.to_owned(), Some(0.0), 2),
        (None, Some("pm")) => (word.to_owned(), Some(12.0), 2),
        (None, Some("oclock")) => (word.to_owned(), None, 2),
        (None, _) if after_at || word.contains(':') => (word.to_owned(), None, 1),
        _ => return None,
    };
    let (hours, minutes) = digits.split_once([':', '.']).unwrap_or((&digits, "0"));
    let (hours, minutes): (u32, u32) = (hours.parse().ok()?, minutes.parse().ok()?);
    if minutes >= 60 {
        return None;
    }
    let hours = match noon {
        Some(_) if !(1..=12).contains(&hours) => return None,
        Some(noon) => (hours % 12) as f32 + noon,
        None if hours <= 24 => hours as f32,
        None => return None,
    };
    Some(((hours + minutes as f32 / 60.0) % 24.0, took))
}

/// What an amount or a "no" that was just said is of.
#[derive(Clone, Copy, PartialEq)]
enum Of {
    Weather(Weather),
    Wind,
    Fog,
}

/// Reads words. Nothing that was understood is lost by a word that was not.
pub fn read(words: &str) -> Said {
    let words = split(words);
    let mut heard = Heard::default();
    let mut unknown = Vec::new();
    let mut n = 0;
    while n < words.len() {
        let rest: Vec<&str> = words[n..].iter().map(|(_, word)| word.as_str()).collect();
        let together = TOGETHER.iter().find(|(all, _)| rest.starts_with(all));
        if let Some((all, means)) = together {
            heard.take(*means);
            n += all.len();
            continue;
        }
        let after_at = n > 0 && matches!(words[n - 1].1.as_str(), "at" | "around" | "about");
        if let Some((hour, took)) = clock(rest[0], rest.get(1).copied(), after_at) {
            heard.take(Hour(When::At(hour)));
            n += took;
            continue;
        }
        match share(rest[0]).map(Much).or_else(|| word(rest[0])) {
            Some(means) => heard.take(means),
            None => unknown.push(words[n].0.clone()),
        }
        n += 1;
    }
    Said { pick: heard.pick(), unknown }
}

/// What was heard so far.
#[derive(Default)]
struct Heard {
    /// Each weather with how much of it was said.
    weathers: Vec<(Weather, Option<f32>)>,
    more: Option<f32>,
    hour: Option<When>,
    wind: Option<f32>,
    lightning: bool,
    without: Vec<Row>,
    /// An amount that waits for what it is of.
    much: Option<f32>,
    /// What an amount that comes after it is of.
    last: Option<Of>,
    no: bool,
    /// There is a "no cloud" in it.
    cloudless: bool,
}

impl Heard {
    fn take(&mut self, means: Means) {
        match means {
            Nothing => {}
            And => self.no = false,
            No => self.no = true,
            Much(much) => {
                self.settle();
                self.much = Some(much);
            }
            More(more) => self.more = Some(more),
            Hour(when) => {
                self.no = false;
                self.hour = Some(when);
            }
            Wind(speed) => self.windy(speed),
            Lightning if self.no => self.none_of(Row::Lightning),
            Lightning => {
                self.lightning = true;
                self.much = None;
            }
            Means::Weather(weather) if self.no => self.no_weather(weather),
            So(weather, _) if self.no => self.no_weather(weather),
            Means::Weather(weather) => {
                let much = self.much.take();
                self.weather(weather, much);
            }
            So(weather, usual) => {
                let much = self.much.take().unwrap_or(usual);
                self.weather(weather, Some(much));
            }
        }
    }

    fn weather(&mut self, weather: Weather, much: Option<f32>) {
        self.last = Some(if weather == Weather::Mist { Of::Fog } else { Of::Weather(weather) });
        self.weathers.push((weather, much));
    }

    fn windy(&mut self, speed: f32) {
        if self.no {
            return self.none_of(Row::Wind);
        }
        self.wind = Some(blowing(speed, self.much.take()));
        self.last = Some(Of::Wind);
    }

    fn none_of(&mut self, row: Row) {
        self.no = false;
        self.much = None;
        self.without.push(row);
    }

    fn no_weather(&mut self, weather: Weather) {
        match weather {
            Weather::Rain | Weather::Snow | Weather::Ash => self.none_of(Row::Falls),
            Weather::Mist => self.none_of(Row::Fog),
            Weather::Storm => {
                self.none_of(Row::Falls);
                self.none_of(Row::Lightning);
            }
            Weather::Cloudy | Weather::Overcast => {
                self.none_of(Row::Clouds);
                self.cloudless = true;
            }
            Weather::Clear | Weather::Fair => {
                self.no = false;
                self.weathers.push((Weather::Overcast, None));
            }
        }
    }

    /// An amount nothing came after is of what came before it.
    fn settle(&mut self) {
        let (Some(much), Some(last)) = (self.much.take(), self.last) else { return };
        match last {
            Of::Wind => self.wind = self.wind.map(|speed| blowing(speed, Some(much))),
            Of::Fog => self.amount(Weather::Mist, much),
            Of::Weather(weather) => self.amount(weather, much),
        }
    }

    fn amount(&mut self, weather: Weather, much: f32) {
        for (_, amount) in self.weathers.iter_mut().filter(|(w, _)| *w == weather) {
            *amount = Some(much);
        }
    }

    fn pick(mut self) -> Pick {
        let loose = self.last.is_none().then_some(self.much).flatten();
        self.settle();
        let had = |weather: Weather| self.weathers.iter().find(|(w, _)| *w == weather).copied();
        // The weather that says the most leads, and what goes with it goes in.
        const LEADS: [Weather; 8] = [
            Weather::Storm,
            Weather::Ash,
            Weather::Snow,
            Weather::Rain,
            Weather::Overcast,
            Weather::Cloudy,
            Weather::Fair,
            Weather::Clear,
        ];
        let lead = LEADS.into_iter().find_map(had);
        let mist = had(Weather::Mist);
        let mut fog = None;
        let (mut weather, mut amount) = (None, None);
        match (lead, mist) {
            (Some((lead, much)), mist) => {
                // Heavy rain in a storm is a heavy storm.
                let much = much.or_else(|| had(Weather::Rain).filter(|_| lead == Weather::Storm).and_then(|(_, much)| much));
                (weather, amount) = (Some(lead), much);
                fog = mist.map(|(_, much)| much.unwrap_or(0.4));
            }
            (None, Some((_, much))) => (weather, amount) = (Some(Weather::Mist), much),
            (None, None) => {}
        }
        let mut lightning = None;
        if self.lightning {
            match weather {
                Some(Weather::Storm) => {}
                Some(Weather::Snow | Weather::Ash) => lightning = Some(4.0),
                Some(Weather::Rain) | None => weather = Some(Weather::Storm),
                Some(_) => lightning = Some(4.0),
            }
        }
        if weather.is_none() && self.cloudless {
            weather = Some(Weather::Clear);
            self.without.retain(|row| *row != Row::Clouds);
        }
        let amount = match (amount.or(loose), self.more) {
            (Some(much), _) => Amount::Of(much),
            (None, Some(more)) => Amount::By(more),
            (None, None) => Amount::Kept,
        };
        Pick { weather, amount, hour: self.hour, fog, wind: self.wind, lightning, without: self.without }
    }
}

/// A wind of `speed` as strong as was said: as it is when nothing was.
fn blowing(speed: f32, much: Option<f32>) -> f32 {
    match much {
        Some(much) => speed * (0.4 + much),
        None => speed,
    }
}
