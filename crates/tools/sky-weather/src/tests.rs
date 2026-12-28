use sky_edit::{Backdrop, Clock, Fog, Kind, Op, Sky, presets};

use crate::{Amount, Pick, Row, USUAL, Weather, When, change, now, read};

const HOUR: f32 = 13.0;

/// A box in the level.
fn room() -> sky_edit::Volume {
    sky_edit::Volume { shape: sky_edit::Shape::Rectangle { at: [0.0, 0.0], size: [4.0, 4.0], turn: 0.0 }, floor: 0.0, ceiling: 3.0 }
}

fn made(sky: &Sky, weather: Weather, amount: f32) -> Sky {
    change(sky, &Pick::of(weather, amount), HOUR, &[]).expect("a weather").sky
}

fn pick(words: &str) -> Pick {
    let said = read(words);
    assert_eq!(said.unknown, Vec::<String>::new(), "{words:?}");
    said.pick
}

#[test]
fn every_weather_is_read_back_from_the_sky_it_made() {
    for (from, sky) in presets::all() {
        for weather in Weather::ALL {
            for step in 0..=10 {
                let amount = step as f32 / 10.0;
                let is = now(&made(&sky, weather, amount), HOUR);
                assert_eq!(is.weather, weather, "{from}, {amount}");
                assert!((is.amount - amount).abs() < 0.02, "{from}, {weather:?} {amount}: {}", is.amount);
            }
        }
    }
}

#[test]
fn a_pick_twice_changes_nothing_the_second_time() {
    for weather in Weather::ALL {
        let once = made(&Sky::default(), weather, USUAL);
        let twice = change(&once, &Pick::of(weather, USUAL), HOUR, &[]).expect("again");
        assert_eq!((twice.ops, twice.rows), (vec![], vec![]), "{weather:?}");
    }
}

#[test]
fn the_edits_are_the_sky_and_undo_to_the_one_before() {
    for weather in Weather::ALL {
        let was = presets::named("golden evening").expect("a preset");
        let to = change(&was, &Pick::of(weather, 0.5), HOUR, &[]).expect("a weather");
        let mut sky = was.clone();
        let mut back: Vec<Op> = to.ops.iter().map(|op| sky.apply(op).expect("an edit")).collect();
        assert_eq!(sky, to.sky);
        back.reverse();
        for op in &back {
            sky.apply(op).expect("undone");
        }
        assert_eq!(sky, was, "{weather:?}");
    }
}

#[test]
fn what_it_sets_is_said_when_nothing_is_different() {
    let once = made(&Sky::default(), Weather::Rain, USUAL);
    let again = change(&once, &Pick::of(Weather::Rain, USUAL), HOUR, &[Row::Fog]).expect("again");
    assert_eq!(again.sets.len(), Row::ALL.len() - 2);
    assert!(!again.sets.contains(&Row::Fog) && !again.sets.contains(&Row::Hour));
    let hour = change(&once, &pick("dusk"), HOUR, &[]).expect("dusk");
    assert_eq!(hour.sets, [Row::Hour]);
}

#[test]
fn rain_is_what_the_drawing_shows() {
    let sky = made(&Sky::default(), Weather::Rain, 0.7);
    let Some(Kind::Clouds(clouds)) = sky.layer("clouds").map(|l| &l.kind) else { panic!("clouds") };
    let at = |number| sky_edit::day::at(number, HOUR);
    assert!((at(&clouds.cover) - 0.92).abs() < 0.001);
    assert!((at(&sky.sun.strength) - 0.35).abs() < 0.001);
    assert!((at(&sky.wind.speed) - 6.0).abs() < 0.001);
    assert!((at(&sky.fog[0].starts) - 40.0).abs() < 0.001);
    assert_eq!(at(&sky.weather.lightning.often), 0.0);
}

/// Warm, dim and brown, and nothing else falls with it.
#[test]
fn ash_is_a_dim_warm_light_in_a_brown_haze() {
    let mut was = Sky::default();
    was.weather.rain.amount = 0.5.into();
    let sky = made(&was, Weather::Ash, USUAL);
    let at = |number| sky_edit::day::at(number, HOUR);
    assert!(at(&sky.weather.ash.amount) > 0.5 && at(&sky.weather.rain.amount) == 0.0);
    assert!(at(&sky.sun.strength) < 0.35 && at(&sky.fog[0].starts) < 20.0);
    let light = sky.at(HOUR, 0.0, None).expect("a sky").light();
    let [red, green, blue] = light.horizon;
    assert!(red > 1.2 * green && green > 1.2 * blue, "{:?}", light.horizon);
    let stopped = change(&sky, &pick("stop the ash"), HOUR, &[]).expect("none").sky;
    assert_eq!(at(&stopped.weather.ash.amount), 0.0);
}

#[test]
fn a_locked_row_stays_as_it_is() {
    let was = presets::named("golden evening").expect("a preset");
    let pick = Pick { hour: Some(When::Night), ..Pick::of(Weather::Storm, 1.0) };
    let every = change(&was, &pick, HOUR, &Row::ALL).expect("all locked");
    assert_eq!((every.ops.len(), &every.sky), (0, &was));
    for row in Row::ALL {
        let to = change(&was, &pick, HOUR, &[row]).expect("one locked");
        assert!(!to.rows.contains(&row), "{row:?}: {:?}", to.rows);
        assert_eq!(to.rows.len(), Row::ALL.len() - 1, "{row:?}: {:?}", to.rows);
    }
}

#[test]
fn the_moon_the_stars_and_a_fog_of_the_authors_stay() {
    let mut was = presets::named("night under the ring").expect("a preset");
    let den = Fog { area: sky_edit::Area::Inside(room()), ..Fog::everywhere("den", 1.0, 5.0, 0.9) };
    was.apply(&Op::PutFog { fog: den.clone(), at: None }).expect("a fog of its own");
    let to = made(&was, Weather::Rain, 1.0);
    for id in ["stars", "moon", "ring", "hills"] {
        assert_eq!(to.layer(id), was.layer(id), "{id}");
    }
    assert!(to.fog.contains(&den));
    assert_eq!(to.fog.len(), was.fog.len());
}

#[test]
fn a_sky_with_no_clouds_is_given_some() {
    let was = presets::named("space").expect("a preset");
    let to = change(&was, &Pick::of(Weather::Rain, 0.7), HOUR, &[]).expect("rain");
    assert!(to.rows.contains(&Row::Clouds));
    assert_eq!(to.sky.layers.iter().filter(|l| matches!(l.kind, Kind::Clouds(_))).count(), 1);
}

#[test]
fn only_one_layer_of_clouds_leads() {
    let mut was = Sky::default();
    let mut high = was.layer("clouds").cloned().expect("clouds");
    high.id = "high".into();
    was.apply(&Op::PutLayer { layer: high, at: None }).expect("two layers");
    let to = made(&was, Weather::Clear, 1.0);
    assert_eq!(now(&to, HOUR).weather, Weather::Clear);
}

#[test]
fn a_colour_behind_the_sky_stays_and_that_is_said() {
    let was = Sky { backdrop: Backdrop::Plain([0.1, 0.0, 0.1].into()), ..Sky::default() };
    let to = change(&was, &Pick::of(Weather::Rain, 0.7), HOUR, &[]).expect("rain");
    assert_eq!(to.sky.backdrop, was.backdrop);
    assert_eq!(to.notes.len(), 1);
}

#[test]
fn a_low_sun_is_warm_in_fair_weather_and_not_in_rain() {
    let horizon = |weather, hour| {
        let Backdrop::Gradient(g) = made(&Sky::default(), weather, 0.7).backdrop else { panic!("a gradient") };
        sky_edit::day::at(&g.horizon, hour)
    };
    let redder = |c: [f32; 3]| c[0] - c[2];
    assert!(redder(horizon(Weather::Fair, 17.6)) > 0.3);
    assert!(redder(horizon(Weather::Fair, 12.0)) < 0.0);
    assert!(redder(horizon(Weather::Rain, 17.6)) < 0.0);
}

#[test]
fn a_clock_that_runs_goes_on_from_the_hour() {
    let was = presets::named("a day that runs").expect("a preset");
    let pick = Pick { hour: Some(When::Dusk), ..Pick::default() };
    let to = change(&was, &pick, HOUR, &[]).expect("dusk");
    assert_eq!(to.rows, [Row::Hour]);
    let Clock::Runs { from, minutes } = to.sky.day.clock else { panic!("it runs") };
    assert!((from - 18.167).abs() < 0.01 && minutes == 24.0);
}

#[test]
fn a_level_can_still_be_seen_at_dusk() {
    let pick = Pick { weather: Some(Weather::Rain), hour: Some(When::Dusk), ..Pick::default() };
    let dusk = change(&Sky::default(), &pick, HOUR, &[]).expect("rain at dusk").sky;
    let above = |hour: f32| {
        let light = dusk.drawn(hour, 0.0, sky_edit::Pictures::default()).expect("it draws").light();
        light.above.iter().sum::<f32>()
    };
    let hour = dusk.day.hour(0.0);
    assert!(dusk.day.sun(hour)[2] < 0.0, "the sun is gone");
    assert!(above(hour) > 0.15 * above(12.0) && above(hour) < 0.6 * above(12.0), "{} of {}", above(hour), above(12.0));
    assert!(above(hour + 1.0) < 0.1 * above(hour), "an hour on it is night");
}

#[test]
fn what_changed_over_the_day_and_does_not_any_more_is_said() {
    let was = presets::named("a day that runs").expect("a preset");
    let to = change(&was, &Pick::of(Weather::Rain, 0.7), HOUR, &[]).expect("rain");
    assert!(to.notes.iter().any(|note| note.contains("over the day")), "{:?}", to.notes);
    let plain = change(&Sky::default(), &Pick::of(Weather::Fair, 0.7), HOUR, &[]).expect("fair");
    assert_eq!(plain.notes, Vec::<String>::new());
}

#[test]
fn more_and_less_go_from_what_there_is() {
    let light = made(&Sky::default(), Weather::Rain, 0.3);
    let more = change(&light, &pick("more rain"), HOUR, &[]).expect("more").sky;
    assert!((now(&more, HOUR).amount - 0.55).abs() < 0.02);
    let harder = change(&light, &pick("make it harder"), HOUR, &[]).expect("harder").sky;
    assert_eq!(now(&harder, HOUR).weather, Weather::Rain);
    assert!((now(&harder, HOUR).amount - 0.55).abs() < 0.02);
}

#[test]
fn stopping_the_rain_leaves_the_rest() {
    let was = made(&Sky::default(), Weather::Rain, 0.8);
    let to = change(&was, &pick("stop the rain"), HOUR, &[]).expect("dry");
    assert_eq!(to.rows, [Row::Falls]);
    assert_eq!(now(&to.sky, HOUR).weather, Weather::Overcast);
}

#[test]
fn a_weather_by_many_names() {
    let same = [
        ("clear", Weather::Clear),
        ("clear skies", Weather::Clear),
        ("Sunny!", Weather::Clear),
        ("a sunny day", Weather::Clear),
        ("no clouds", Weather::Clear),
        ("cloudless", Weather::Clear),
        ("blue sky", Weather::Clear),
        ("fair weather", Weather::Fair),
        ("partly cloudy", Weather::Fair),
        ("some clouds", Weather::Fair),
        ("cloudy", Weather::Cloudy),
        ("clouds, please", Weather::Cloudy),
        ("broken cloud", Weather::Cloudy),
        ("overcast", Weather::Overcast),
        ("grey skies", Weather::Overcast),
        ("gloomy", Weather::Overcast),
        ("not sunny", Weather::Overcast),
        ("rain", Weather::Rain),
        ("I want it to be raining", Weather::Rain),
        ("make it rain", Weather::Rain),
        ("let it rain", Weather::Rain),
        ("a rainy day", Weather::Rain),
        ("overcast and raining", Weather::Rain),
        ("rain under grey skies", Weather::Rain),
        ("storm", Weather::Storm),
        ("a thunderstorm", Weather::Storm),
        ("thunder storm", Weather::Storm),
        ("thunder and lightning", Weather::Storm),
        ("rain and lightning", Weather::Storm),
        ("add lightning", Weather::Storm),
        ("snow", Weather::Snow),
        ("ash", Weather::Ash),
        ("ashfall", Weather::Ash),
        ("embers", Weather::Ash),
        ("a volcano", Weather::Ash),
        ("ash is falling", Weather::Ash),
        ("it's snowing", Weather::Snow),
        ("make it snow", Weather::Snow),
        ("mist", Weather::Mist),
        ("foggy", Weather::Mist),
        ("mist everywhere", Weather::Mist),
    ];
    for (words, weather) in same {
        let pick = pick(words);
        assert_eq!((pick.weather, pick.hour), (Some(weather), None), "{words:?}");
    }
}

#[test]
fn how_much_of_it() {
    let same = [
        ("light rain", Weather::Rain, 0.3),
        ("raining lightly", Weather::Rain, 0.3),
        ("heavy rain", Weather::Rain, 1.0),
        ("raining hard", Weather::Rain, 1.0),
        ("raining cats and dogs", Weather::Rain, 1.0),
        ("a bit of rain", Weather::Rain, 0.3),
        ("a lot of rain", Weather::Rain, 1.0),
        ("drizzle", Weather::Rain, 0.1),
        ("a downpour", Weather::Rain, 1.0),
        ("pouring rain", Weather::Rain, 1.0),
        ("rain 40%", Weather::Rain, 0.4),
        ("40% rain", Weather::Rain, 0.4),
        ("light snow", Weather::Snow, 0.3),
        ("flurries", Weather::Snow, 0.2),
        ("a blizzard", Weather::Snow, 1.0),
        ("snow storm", Weather::Snow, 1.0),
        ("ash storm", Weather::Ash, 1.0),
        ("light ash", Weather::Ash, 0.3),
        ("thick fog", Weather::Mist, 1.0),
        ("a thin mist", Weather::Mist, 0.3),
        ("a storm with heavy rain", Weather::Storm, 1.0),
    ];
    for (words, weather, amount) in same {
        let pick = pick(words);
        assert_eq!((pick.weather, pick.amount), (Some(weather), Amount::Of(amount)), "{words:?}");
    }
}

#[test]
fn hours_in_words_and_by_the_clock() {
    let same = [
        ("raining at dusk", When::Dusk),
        ("stormy night", When::Night),
        ("misty morning", When::Morning),
        ("snow at midnight", When::Midnight),
        ("rain in the middle of the night", When::Midnight),
        ("clear, early morning", When::Sunrise),
        ("golden hour", When::Evening),
        ("cloudy sunset", When::Sunset),
        ("first light", When::Dawn),
        ("noon", When::Noon),
        ("rain at 6pm", When::At(18.0)),
        ("rain at 6 pm", When::At(18.0)),
        ("rain at 6:30pm", When::At(18.5)),
        ("rain at 6.30 pm", When::At(18.5)),
        ("18:30", When::At(18.5)),
        ("snow around 7", When::At(7.0)),
        ("7 o'clock", When::At(7.0)),
        ("12am", When::At(0.0)),
        ("12 pm", When::At(12.0)),
        ("at 24:00", When::At(0.0)),
    ];
    for (words, when) in same {
        assert_eq!(pick(words).hour, Some(when), "{words:?}");
    }
    assert_eq!(pick("dusk").weather, None);
    assert_eq!(pick("a rainy day").hour, None);
}

#[test]
fn weathers_go_together() {
    let rain = pick("rain and fog at dawn");
    assert_eq!((rain.weather, rain.hour), (Some(Weather::Rain), Some(When::Dawn)));
    assert_eq!(rain.fog, Some(0.4));
    assert_eq!(rain.amount, Amount::Kept);
    let both = pick("light rain with thick fog");
    assert_eq!((both.amount, both.fog), (Amount::Of(0.3), Some(1.0)));
    let snow = pick("snow with lightning");
    assert_eq!((snow.weather, snow.lightning), (Some(Weather::Snow), Some(4.0)));
    let dry = pick("a storm without rain");
    assert_eq!((dry.weather, dry.without), (Some(Weather::Storm), vec![Row::Falls]));
    let quiet = pick("a storm with no lightning, at night");
    assert_eq!((quiet.weather, quiet.hour), (Some(Weather::Storm), Some(When::Night)));
    assert_eq!(quiet.without, [Row::Lightning]);
}

#[test]
fn a_wind_of_its_own() {
    assert_eq!(pick("windy").wind, Some(7.0));
    assert!(pick("very windy").wind > pick("windy").wind);
    assert!(pick("a light wind").wind < pick("windy").wind);
    assert_eq!(pick("calm").wind, Some(0.0));
    assert_eq!(pick("no wind").without, [Row::Wind]);
    let snow = pick("heavy snow and a light wind");
    assert_eq!((snow.weather, snow.amount), (Some(Weather::Snow), Amount::Of(1.0)));
    let to = change(&Sky::default(), &pick("windy"), HOUR, &[]).expect("a wind");
    assert_eq!(to.rows, [Row::Clouds, Row::Wind]);
}

#[test]
fn words_that_mean_nothing_are_named_back() {
    let said = read("purple rain with Elephants");
    assert_eq!(said.pick.weather, Some(Weather::Rain));
    assert_eq!(said.unknown, ["purple", "Elephants"]);
    assert!(said.problem().expect("a problem").contains("\u{201c}purple\u{201d} and \u{201c}Elephants\u{201d}"));
    let none = read("raptors");
    assert!(none.pick.is_empty());
    assert!(none.problem().expect("a problem").starts_with("Nothing was changed"));
    assert_eq!(read("").problem(), None);
    assert_eq!(read("rain at 27:00").unknown, ["27:00"]);
    assert_eq!(read("rain 7").unknown, ["7"]);
}

#[test]
fn names_and_keys_are_found_again() {
    for weather in Weather::ALL {
        assert_eq!(Weather::named(&weather.name().to_uppercase()), Some(weather));
    }
    for row in Row::ALL {
        assert_eq!(Row::named(row.key()), Some(row));
    }
}

#[test]
fn a_sky_made_of_scenery_keeps_every_piece_and_is_lit_by_the_weather() {
    let piece = sky_edit::Piece::new(sky_edit::Cut::Own { mesh: "dome".into() }, [0.0, 0.0, 1.0]);
    let dome = sky_edit::Layer::new("dome", Kind::Piece(piece));
    let was = Sky { backdrop: Backdrop::Plain([0.0; 3].into()), horizon: false, layers: vec![dome.clone()], ..Sky::default() };
    let is = change(&was, &Pick::of(Weather::Rain, 0.7), 13.0, &[]).unwrap().sky;
    assert_eq!(is.layer("dome"), Some(&dome));
    let above = is.at(13.0, 0.0, None).unwrap().light().above;
    assert!(above.iter().all(|v| *v > 0.05), "the light is not the black behind it: {above:?}");
}
