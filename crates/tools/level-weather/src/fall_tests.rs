use super::*;

const WHITE: [f32; 3] = [1.0; 3];

fn raining(amount: f32) -> Sky {
    let mut sky = Sky::default();
    sky.weather.rain.amount = amount.into();
    sky
}

fn one(sky: &Sky) -> Falling {
    falling(sky, 12.0, WHITE).0.expect("something falls")
}

fn floats(size: usize, set: &[(usize, f32)]) -> Vec<u8> {
    let mut out = vec![0; size];
    for (at, v) in set {
        put(&mut out, *at, *v);
    }
    out
}

#[test]
fn a_dry_sky_has_no_weather() {
    assert_eq!(falling(&Sky::default(), 12.0, WHITE), (None, None));
}

#[test]
fn heavier_rain_is_a_heavier_tag_of_the_disc() {
    let named = |amount| one(&raining(amount)).tag.path.rsplit('\\').next().unwrap();
    assert_eq!([0.1, 0.6, 1.0].map(named), ["light_rain_w", "dcr_rain_heavy", "dcr_rain_monsoon"]);
    let mut last = 0.0;
    for i in 1..=20 {
        let f = one(&raining(i as f32 / 20.0));
        let seen = f.opacity * f.tag.amount;
        assert!(seen >= last, "more rain is never less to see");
        last = seen;
    }
}

#[test]
fn of_rain_and_snow_the_heavier_falls_and_it_is_said() {
    let mut sky = raining(0.3);
    sky.weather.snow.amount = 0.8.into();
    let (f, note) = falling(&sky, 12.0, WHITE);
    assert_eq!(f.unwrap().tag.kind, Kind::Snow);
    assert!(note.unwrap().contains("the rain is left out"));
    assert_eq!(falling(&raining(0.3), 12.0, WHITE).1, None);
    sky.weather.ash.amount = 0.9.into();
    let (f, note) = falling(&sky, 12.0, WHITE);
    assert_eq!(f.unwrap().tag.kind, Kind::Ash);
    assert!(note.unwrap().contains("the ash falls and the snow and the rain are left out"));
}

#[test]
fn ash_is_the_specks_of_the_gas_mine_in_its_own_colour() {
    let mut sky = Sky::default();
    sky.weather.ash.amount = 0.7.into();
    let f = falling(&sky, 12.0, [0.6, 0.45, 0.3]).0.unwrap();
    assert!(f.tag.path.ends_with("alphagas"), "{}", f.tag.path);
    assert_eq!((f.opacity, f.speed, f.size, f.tint), (1.0, 1.0, 1.0, [0.6, 0.45, 0.3]));
}

#[test]
fn a_document_as_it_starts_keeps_the_tags_numbers() {
    let mut sky = raining(0.65);
    sky.wind.gusts = 0.3.into();
    let f = one(&sky);
    assert_eq!((f.opacity, f.speed, f.size, f.blows, f.gusts), (1.0, 1.0, 1.0, 1.0, 1.0));
    let was = floats(drops::SIZE, &[(0x18, 4.0), (0x24, 0.005), (0x28, 0.007), (0x70, 0.03), (0x74, 0.05), (0x78, 0.5)]);
    let mut now = was.clone();
    assert!(f.drops(&was, &mut now));
    assert_eq!(now, was);
}

#[test]
fn speed_size_wind_and_colour_go_into_the_tag() {
    let mut sky = raining(0.65);
    let usual = Weather::default().rain;
    sky.weather.rain.speed = (day::at(&usual.speed, 12.0) * 2.0).into();
    sky.weather.rain.size = usual.size * 2.0;
    sky.wind.speed = 3.0.into();
    sky.wind.towards = 90.0.into();
    sky.wind.gusts = 0.0.into();
    let (f, _) = falling(&sky, 12.0, [0.5, 0.4, 0.0]);
    let f = f.unwrap();
    let mut root = floats(root::SIZE, &[(0x14, 1.0), (0x28, 3.0), (0x54, 2.0)]);
    let disc = root.clone();
    assert!(f.blow(&disc, &mut root) && f.blow(&disc, &mut root), "twice is once");
    assert!(float(&root, 0x14).abs() < 1e-6 && (float(&root, 0x18) - 1.0).abs() < 1e-6, "it blows west");
    assert_eq!([0x24, 0x28, 0x54].map(|at| float(&root, at)), [9.0, 9.0, 0.0], "even, three times as strong");
    let mut plate = floats(plates::SIZE, &[(0x2c, -7.0), (0x48, 0.3), (0x88, 0.5), (0x98, 0.8), (0x9c, 0.8), (0xa0, 0.8)]);
    let disc = plate.clone();
    assert!(f.plates(&disc, &mut plate) && f.plates(&disc, &mut plate));
    assert_eq!([0x2c, 0x48, 0x88].map(|at| float(&plate, at)), [-14.0, 0.15, 0.5]);
    assert_eq!(float(&plate, 0x98), 0.4);
    assert!(float(&plate, 0xa0) > 0.0, "it never goes out");
    // The document's own colour stands in for the sky's.
    sky.weather.tint = Some([1.0, 0.0, 0.0].into());
    assert_eq!(one(&sky).tint, [1.0, 0.0, 0.0]);
}

#[test]
fn a_tag_cut_short_is_not_written() {
    let f = one(&raining(0.5));
    assert!(!f.blow(&[0; 0xb0], &mut [0; 8]) && !f.drops(&[0; 0x90], &mut [0; 0x90]) && !f.plates(&[0; 0x3a8], &mut [0; 0x90]));
}
