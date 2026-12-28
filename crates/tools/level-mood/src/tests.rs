use sky_edit::{Backdrop, Clouds, Cut, Fog, Kind, Layer, Path, Piece, Sky, Wash, way};
use water_edit::{Halo, Waters};

use super::*;

fn level(sky: Sky) -> Level {
    Level { sky, wash: Wash::default(), water: None, lamps: Vec::new(), picture: Picture::default() }
}

/// A sky as the disc has one: a sun that stands still, and scenery all round.
fn disc() -> Level {
    let piece = |id: &str, at| Layer::new(id, Kind::Piece(Piece::new(Cut::Own { mesh: id.into() }, at)));
    let mut sky = Sky {
        backdrop: Backdrop::Plain([0.0; 3].into()),
        horizon: false,
        layers: vec![piece("dome", [0.0, 0.0, 1.0]), piece("cliffs", [90.0, 0.0, 4.0])],
        ..Sky::default()
    };
    sky.day.path = Path::Fixed { azimuth: 40.0, up: 50.0 };
    (sky.sun.redden, sky.sun.size) = (0.0.into(), 0.0.into());
    sky.light.above = Some([0.4, 0.42, 0.45].into());
    sky.light.below = Some([0.4, 0.42, 0.45].into());
    sky.fog.push(Fog::everywhere("air", 20.0, 500.0, 0.4));
    level(sky)
}

fn full(mood: Mood) -> Ask {
    Ask { strong: 1.0, ..Ask::of(mood) }
}

fn first(before: &Level, ask: &Ask) -> Level {
    change(before, before, before, ask, &[]).level
}

fn luma(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// How strong a colour is, 0 grey to 1.
fn strong(c: [f32; 3]) -> f32 {
    let (most, least) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
    if most <= 0.0 { 0.0 } else { (most - least) / most }
}

#[test]
fn names_and_keys_come_back() {
    for mood in Mood::ALL {
        assert_eq!(Mood::named(mood.name()), Some(mood));
        assert_eq!(Mood::named(mood.key()), Some(mood));
        assert!(water_edit::Look::presets().iter().any(|look| look.name == kinds::water(mood)));
    }
    for row in Row::ALL {
        assert_eq!(Row::named(row.key()), Some(row));
    }
}

#[test]
fn every_mood_is_one_a_sky_takes_and_keeps_the_levels_own() {
    for before in [level(Sky::default()), disc()] {
        for mood in Mood::ALL {
            let is = first(&before, &full(mood));
            is.sky.check().unwrap_or_else(|why| panic!("{}: {why}", mood.name()));
            for had in &before.sky.layers {
                let has = is.sky.layer(&had.id).unwrap_or_else(|| panic!("{} lost {}", mood.name(), had.id));
                assert_eq!(has.strength, had.strength, "nothing shows through a piece that did not");
                assert!(!has.hidden);
            }
        }
    }
}

#[test]
fn none_of_a_mood_is_the_level_as_it_was() {
    for before in [level(Sky::default()), disc()] {
        assert_eq!(first(&before, &Ask { strong: 0.0, ..Ask::of(Mood::BigStorm) }), before);
        let on = first(&before, &full(Mood::BigStorm));
        let off = change(&before, &on, &on, &Ask { strong: 0.0, ..Ask::of(Mood::BigStorm) }, &[]).level;
        assert_eq!(off, before, "and going back to none takes away what it added");
    }
}

#[test]
fn one_mood_after_another_is_the_second_alone() {
    for before in [level(Sky::default()), disc()] {
        let night = first(&before, &full(Mood::MoonlitNight));
        let day = change(&before, &night, &night, &full(Mood::BrightDay), &[]).level;
        assert_eq!(day, first(&before, &full(Mood::BrightDay)));
    }
}

#[test]
fn a_mood_mixed_with_itself_is_that_mood() {
    let before = disc();
    let same = first(&before, &Ask { mix: Some((Mood::Dust.into(), 0.4)), ..full(Mood::Dust) });
    let alone = first(&before, &full(Mood::Dust));
    assert_eq!(same.sky.sun, alone.sky.sun);
    assert_eq!(same.sky.fog, alone.sky.fog);
    let other = first(&before, &Ask { mix: Some((Mood::BigStorm.into(), 0.4)), ..full(Mood::GoldenHour) });
    let rain = sky_edit::day::at(&other.sky.weather.rain.amount, 12.0);
    assert!(rain > 0.1, "some of the storm's rain is in it: {rain}");
    assert_eq!(other.sky.weather.sound, None, "and the sound is the larger share's");
}

/// How strong a mood is changes on every frame of a drag, and each is told of
/// the hand's changes by what the one before left.
#[test]
fn a_change_by_hand_is_still_one_after_the_strength_changed() {
    let before = level(Sky::default());
    let mut last = first(&before, &full(Mood::GoldenHour));
    let mut now = last.clone();
    now.sky.wind.speed = 7.0.into();
    now.sky.layers.push(Layer::new("more", Kind::Clouds(Clouds::default())));
    for strong in [0.9, 0.6, 0.3] {
        let hand = changed(&last, &now);
        assert_eq!(hand, [Row::Clouds, Row::Wind], "at {strong}");
        let made = change(&before, &last, &now, &Ask { strong, ..Ask::of(Mood::GoldenHour) }, &hand).level;
        assert_eq!(made.sky.wind.speed, now.sky.wind.speed, "at {strong}");
        last = left(&last, &now, &made, &hand);
        now = made;
    }
}

#[test]
fn locked_rows_and_changes_by_hand_stay() {
    let before = level(Sky::default());
    let golden = first(&before, &full(Mood::GoldenHour));
    let mut now = golden.clone();
    now.sky.wind.speed = 7.0.into();
    now.sky.layers.push(Layer::new("more", Kind::Clouds(Clouds::default())));
    assert_eq!(changed(&golden, &now), [Row::Clouds, Row::Wind]);
    let less = change(&before, &golden, &now, &Ask::of(Mood::GoldenHour), &[Row::Wind]).level;
    assert_eq!(less.sky.wind.speed, now.sky.wind.speed);
    assert!(less.sky.layer("more").is_some(), "what was added by hand stays");
    let next = change(&before, &golden, &now, &full(Mood::BigStorm), &[]).level;
    assert_ne!(next.sky.wind.speed, now.sky.wind.speed, "another mood brings its own wind");
    let locked = change(&before, &golden, &now, &full(Mood::BigStorm), &[Row::Fog, Row::Hour, Row::Light]).level;
    assert_eq!((&locked.sky.fog, locked.sky.day), (&now.sky.fog, now.sky.day));
    assert_eq!((&locked.sky.backdrop, &locked.sky.light.above), (&now.sky.backdrop, &now.sky.light.above));
}

#[test]
fn a_piece_moved_by_hand_stays_there_and_takes_the_next_mood() {
    let before = disc();
    let golden = first(&before, &full(Mood::GoldenHour));
    let mut now = golden.clone();
    let cliffs = now.sky.layers.iter_mut().find(|l| l.id == "cliffs").unwrap();
    let Kind::Piece(piece) = &mut cliffs.kind else { panic!() };
    piece.at[2] = 9.0.into();
    let night = change(&before, &golden, &now, &full(Mood::MoonlitNight), &[]).level;
    let cliffs = night.sky.layer("cliffs").unwrap();
    let Kind::Piece(piece) = &cliffs.kind else { panic!() };
    assert_eq!(piece.at[2], 9.0.into());
    assert_eq!(cliffs.tint, first(&before, &full(Mood::MoonlitNight)).sky.layer("cliffs").unwrap().tint);
    now.sky.layers.retain(|l| l.id != "cliffs");
    let gone = change(&before, &golden, &now, &full(Mood::MoonlitNight), &[]).level;
    assert!(gone.sky.layer("cliffs").is_none(), "one taken away does not come back");
}

#[test]
fn a_sky_worn_by_hand_goes_on_from_there() {
    let before = disc();
    let last = first(&before, &full(Mood::Dust));
    let now = last.wear(Wash { bright: 0.4, ..last.wash });
    assert_eq!(changed(&last, &now), [Row::Brightness]);
    let next = change(&before, &last, &now, &Ask::of(Mood::Dust), &[Row::Brightness]).level;
    assert_eq!(next.wash.bright, 0.4);
    let day = change(&before, &last, &now, &full(Mood::BrightDay), &[]).level;
    let (is, right) = (day.sky.layer("dome").unwrap(), first(&before, &full(Mood::BrightDay)));
    assert_eq!(is.tint, right.sky.layer("dome").unwrap().tint);
}

#[test]
fn a_sun_that_stands_still_only_goes_up_and_down() {
    let is = first(&disc(), &full(Mood::GoldenHour));
    assert!(matches!(is.sky.day.path, Path::Fixed { azimuth, up } if azimuth == 40.0 && (up - 10.0).abs() < 1e-3));
    let is = first(&level(Sky::default()), &full(Mood::GoldenHour));
    let hour = is.sky.day.hour(0.0);
    let up = is.sky.day.sun(hour)[2].asin().to_degrees();
    assert!(hour > 12.0 && (up - 10.0).abs() < 0.2, "{up} degrees up at {hour}");
}

#[test]
fn water_that_is_poured_after_a_mood_is_in_the_next_one() {
    use water_edit::{Body, Look, Op, Shape};
    let before = disc();
    let last = first(&before, &full(Mood::BigStorm));
    let shape = Shape::Rectangle { at: [0.0; 2], size: [8.0; 2], turn: 0.0, z: 1.0 };
    let river = Body { id: "a".into(), look: "river".into(), of: Halo::Halo3, shape, floats: true, flow: [0.0; 2], deep: 4.0, under: Default::default() };
    let mut water = Waters::default();
    water.apply(&Op::Put { body: river, at: None }).unwrap();
    let now = Level { water: Some(water.clone()), ..last.clone() };
    assert!(changed(&last, &now).is_empty(), "pouring water changes no look");
    let Change { level: next, water: poured, .. } = change(&before, &last, &now, &full(Mood::BigStorm), &[]);
    let is = next.water.clone().unwrap();
    assert_eq!(is.bodies, water.bodies);
    assert_eq!(is.look("river").unwrap(), Look { name: "river".into(), ..Look::preset("sea").unwrap() });
    // Taken off, it is as it was poured.
    let before = Level { water: poured, ..before };
    let none = change(&before, &next, &next, &Ask { strong: 0.0, ..full(Mood::BigStorm) }, &[]).level;
    assert_eq!(none.water.unwrap().look("river"), Look::preset("river"));
    // A look that is changed by hand says so.
    let mut hand = is;
    hand.apply(&Op::PutLook { look: Look { clarity: 1.0, ..hand.look("river").unwrap() }, at: None }).unwrap();
    assert_eq!(changed(&next, &Level { water: Some(hand), ..next.clone() }), [Row::Water]);
}

#[test]
fn water_keeps_its_names_and_whose_it_is() {
    let mut water = Waters::default();
    water.level.of = Halo::Halo3;
    let before = Level { water: Some(water.clone()), ..disc() };
    let is = first(&before, &full(Mood::BigStorm)).water.unwrap();
    is.check().unwrap();
    assert_eq!(is.level, water.level);
    let (had, has) = (water.look(&water.level.look).unwrap(), is.look(&water.level.look).unwrap());
    assert_eq!(has.name, had.name);
    let sea = water_edit::Look::presets().remove(0);
    assert!((has.waves.height - sea.waves.height).abs() < 1e-6);
}

#[test]
fn words_are_read_and_unknown_ones_named() {
    let said = read("moody at dusk with a rough sea");
    assert_eq!((said.mood, said.water), (Some(Mood::Moody), Some("sea")));
    assert!(said.beside.hour.is_some() && said.unknown.is_empty(), "{said:?}");
    assert_eq!(read("After the rain").mood, Some(Mood::AfterTheRain));
    assert_eq!(read("a little dust").strong, Some(0.4));
    let said = read("golden hour with penguins");
    assert_eq!(said.mood, Some(Mood::GoldenHour));
    assert!(said.problem().unwrap().contains("penguins"));
}

/// What a mood looks like in numbers, for the guards.
struct Seen {
    /// Light on what faces the sun or the moon, on what faces away from it,
    /// and on the ground.
    lit: [f32; 3],
    shade: [f32; 3],
    ground: [f32; 3],
    /// Overhead and at the horizon.
    top: [f32; 3],
    horizon: [f32; 3],
    /// The card's pixels.
    card: Vec<[f32; 3]>,
}

fn seen(mood: Mood) -> Seen {
    let is = first(&level(Sky::default()), &full(mood));
    let now = is.sky.at(is.sky.day.hour(0.0), 0.0, None).unwrap();
    let light = now.light();
    let to = light.casts().map_or([1.0, 0.0, 0.0], |lamp| lamp.way);
    let flat = (to[0] * to[0] + to[1] * to[1]).sqrt().max(1e-3);
    let card = card(mood, 120, 75).unwrap();
    // With no clouds, so that the sky itself is read.
    let mut bare = is.sky.clone();
    bare.layers.retain(|l| !matches!(l.kind, Kind::Clouds(_)));
    let bare = bare.at(bare.day.hour(0.0), 0.0, None).unwrap();
    let clear = |up: f32| {
        let mut ways: Vec<[f32; 3]> = (0..24).map(|k| bare.colour_without_sun(way(k as f32 * 15.0, up))).collect();
        ways.sort_by(|a, b| luma(*a).total_cmp(&luma(*b)));
        ways[ways.len() / 2]
    };
    Seen {
        lit: light.on([to[0] / flat, to[1] / flat, 0.0]),
        shade: light.on([-to[0] / flat, -to[1] / flat, 0.0]),
        ground: light.on([0.0, 0.0, 1.0]),
        top: clear(70.0),
        horizon: clear(2.0),
        card: card.chunks_exact(4).map(|p| std::array::from_fn(|c| f32::from(p[c]) / 255.0)).collect(),
    }
}

const SUNNY: [Mood; 5] = [Mood::BrightDay, Mood::GoldenHour, Mood::ColdMorning, Mood::Tropical, Mood::AfterTheRain];

/// Red over blue: how warm a colour is.
fn warm(c: [f32; 3]) -> f32 {
    c[0] / c[2].max(1e-4)
}

#[test]
fn the_sun_and_the_shade_have_hues_of_their_own() {
    for mood in SUNNY {
        let Seen { lit, shade, .. } = seen(mood);
        let apart = warm(lit) / warm(shade);
        assert!(apart > 1.3, "{}: lit {lit:?} and shade {shade:?} are {apart} apart", mood.name());
        assert!(warm(shade) < 1.0, "{}: shade is blue: {shade:?}", mood.name());
    }
    let golden = seen(Mood::GoldenHour);
    assert!(warm(golden.lit) / warm(golden.shade) > 2.0, "{:?} {:?}", golden.lit, golden.shade);
}

#[test]
fn no_mood_is_one_hue_over_all_of_the_sky() {
    for mood in Mood::ALL {
        let wash = first(&level(Sky::default()), &full(mood)).wash.colour();
        let limit = if mood == Mood::MoonlitNight { 0.55 } else { 0.35 };
        assert!(strong(wash) <= limit, "{}: the level's own sky is tinted {}", mood.name(), strong(wash));
    }
    let Seen { top, horizon, .. } = seen(Mood::GoldenHour);
    assert!(warm(horizon) > 1.5 && warm(top) < 0.8, "amber {horizon:?} under blue {top:?}");
    for mood in SUNNY {
        let Seen { top, horizon, .. } = seen(mood);
        assert!(warm(top) < 0.8 * warm(horizon), "{}: {top:?} over {horizon:?}", mood.name());
    }
}

#[test]
fn grass_stays_green_and_rock_grey() {
    for mood in Mood::ALL {
        let Seen { ground, .. } = seen(mood);
        let grass: [f32; 3] = std::array::from_fn(|c| [0.10, 0.16, 0.05][c] * ground[c]);
        assert!(grass[1] > grass[0] && grass[1] > grass[2], "{}: grass is {grass:?}", mood.name());
        // The light a level came with is multiplied by this.
        let limit = if mood == Mood::MoonlitNight { 0.6 } else { 0.4 };
        assert!(strong(ground) < limit, "{}: the ground's light is {ground:?}", mood.name());
    }
}

#[test]
fn a_picture_has_darks_and_brights_and_quiet_colours() {
    for mood in Mood::ALL {
        let Seen { card, .. } = seen(mood);
        let mut bright: Vec<f32> = card.iter().map(|c| luma(*c)).collect();
        bright.sort_by(f32::total_cmp);
        let (dark, light) = (bright[bright.len() / 50], bright[bright.len() * 49 / 50]);
        let least = if matches!(mood, Mood::DeepFog) { 0.15 } else { 0.25 };
        assert!(light - dark > least, "{}: from {dark} to {light}", mood.name());
        assert!(light > 0.35, "{}: its brightest is {light}", mood.name());
        let middle = bright[bright.len() / 2];
        assert!((0.15..0.85).contains(&middle), "{}: its middle is {middle}", mood.name());
        let mean = card.iter().map(|c| strong(*c)).sum::<f32>() / card.len() as f32;
        assert!(mean < 0.55, "{}: its colours are {mean} strong", mood.name());
    }
}

/// A red and a blue player 40 world units off, on grass, in the shade.
#[test]
fn players_stand_out_in_every_mood() {
    for mood in Mood::ALL {
        let is = first(&level(Sky::default()), &full(mood));
        let now = is.sky.at(is.sky.day.hour(0.0), 0.0, None).unwrap();
        let (light, veils) = (now.light(), now.veils());
        let (fog, hides) = veils.between([0.0, 0.0, 1.0], [40.0, 0.0, 1.0], 0.0);
        let drawn = |paint: [f32; 3], facing: [f32; 3]| {
            let on = light.on(facing);
            let seen = std::array::from_fn(|c| kinds::mix(paint[c] * on[c], fog[c], hides).max(0.0).powf(1.0 / 2.2));
            graded(&is.picture, seen)
        };
        let ground = drawn([0.10, 0.13, 0.06], [0.0, 0.0, 1.0]);
        for player in [[0.42, 0.03, 0.025], [0.03, 0.08, 0.42]] {
            let player = drawn(player, [-1.0, 0.0, 0.0]);
            let apart = (0..3).map(|c| (player[c] - ground[c]).powi(2)).sum::<f32>().sqrt();
            assert!(apart > 0.07, "{}: {player:?} on {ground:?} is {apart} apart", mood.name());
        }
    }
}

/// What two numbers differ by, over how big they are.
fn apart(a: f32, b: f32) -> f32 {
    (a - b).abs() / a.abs().max(b.abs()).max(1.0)
}

#[test]
fn a_look_that_is_kept_gives_another_level_the_same_one() {
    let hour = |sky: &Sky| sky.day.hour(0.0);
    let at = |n: &sky_edit::Number, sky: &Sky| sky_edit::day::at(n, hour(sky));
    let things: [(&str, &dyn Fn(&Sky) -> f32); 8] = [
        ("sun", &|sky| at(&sky.sun.strength, sky)),
        ("wind", &|sky| at(&sky.wind.speed, sky)),
        ("rain", &|sky| at(&sky.weather.rain.amount, sky)),
        ("fog", &|sky| at(&sky.fog[0].thickest, sky)),
        ("moon", &|sky| at(&sky.light.moon, sky)),
        ("hour", &hour),
        ("overhead", &|sky| luma(sky.at(hour(sky), 0.0, None).unwrap().light().above)),
        ("horizon", &|sky| luma(sky.at(hour(sky), 0.0, None).unwrap().light().horizon)),
    ];
    let before = level(Sky::default());
    for mood in Mood::ALL {
        let is = first(&before, &full(mood));
        let own = Own::of("my-1".into(), "Mine".into(), &is);
        let again = first(&before, &Ask::of(own));
        for (what, of) in things {
            let (was, now) = (of(&is.sky), of(&again.sky));
            assert!(apart(was, now) < 0.05, "{}: its {what} was {was} and is {now}", mood.name());
        }
        assert_eq!((again.wash, again.picture), (is.wash, is.picture), "{}", mood.name());
        assert_eq!(again.sky.weather.sound, is.sky.weather.sound);
    }
}

#[test]
fn a_mood_of_ones_own_is_known_by_what_it_is_made_of() {
    let is = first(&level(Sky::default()), &full(Mood::Dust));
    let own = Own::of("my-1".into(), "Mine".into(), &is);
    let mut named = own.clone();
    named.name = "Red dawn".into();
    let named = Which::from(named);
    assert!(named.is(&own.clone().into()), "another name is the same mood");
    let other = first(&level(Sky::default()), &full(Mood::Winter));
    let other = Own::of("my-1".into(), "Mine".into(), &other);
    assert!(!named.is(&other.into()), "two people's first moods are not one");
    assert_eq!(Ask::of(named).water(), None, "a level with no water of its own says nothing of water");
    assert_eq!((Ask::of(Mood::Dust).strong, Ask::of(own).strong), (USUAL, 1.0));
}

#[test]
fn lamps_go_some_way_to_the_moods_hue_and_stay_as_bright() {
    let lamp = |tag: &str, upper: [f32; 3]| Lamp { tag: tag.into(), lower: [0.0; 3], upper };
    let before = Level { lamps: vec![lamp("white", [0.8; 3]), lamp("red", [0.9, 0.0, 0.0])], ..disc() };
    let moody = first(&before, &full(Mood::Moody));
    let [white, red] = &moody.lamps[..] else { panic!() };
    assert!(white.upper[0] > white.upper[2] + 0.2, "a white lamp is warm: {:?}", white.upper);
    assert!((white.upper[0] - 0.8).abs() < 1e-5, "and as bright");
    assert_eq!((red, white.lower), (&before.lamps[1], [0.0; 3]), "a lamp with a colour of its own keeps it");

    let mut now = moody.clone();
    now.lamps[0].upper = [0.2, 0.2, 0.8];
    now.lamps.push(lamp("new", [0.5; 3]));
    assert_eq!(changed(&moody, &now), [Row::Lamps]);
    let kept = change(&before, &moody, &now, &full(Mood::BigStorm), &[Row::Lamps]).level;
    assert_eq!(kept.lamps, now.lamps);
    let off = change(&before, &moody, &now, &Ask { strong: 0.0, ..full(Mood::Moody) }, &[]);
    assert_eq!(off.level.lamps[..2], before.lamps[..]);
    assert_eq!(off.lamps[2], now.lamps[2], "one placed since is as it was placed");

    let own = Own::of("my-1".into(), "Mine".into(), &moody);
    assert!(Ask::of(own).lamps().is_some());
    let none = Own::of("my-2".into(), "None".into(), &disc());
    assert_eq!(first(&before, &Ask::of(none)).lamps, before.lamps, "a level with no lamps says nothing of them");
}
