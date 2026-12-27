use super::*;
use content_kit::stage::fixture;
use tags::defs::Record;
use tags::repo::{TagSource, closure};

fn bounds(record: &Record, name: &str) -> f32 {
    let Some(Val::List(pair)) = record.get(name) else { panic!("Missing {name}") };
    let [Val::Float(lo), Val::Float(hi)] = pair.as_slice() else { panic!("Invalid {name}") };
    assert_eq!(lo, hi);
    *lo
}

struct Mark {
    start: f32,
    life: f32,
    radius: f32,
    alpha: u8,
}

/// Follow the installed references all the way to the compressed pictures.
fn marks(layer: &mut Layer<'_>, kind: Pulse) -> Vec<Mark> {
    let root = key(kind);
    let tags = closure(layer, std::slice::from_ref(&root)).unwrap();
    assert!(tags.missing.is_empty(), "{:?}", tags.missing);
    let defs = Defs::builtin();
    let effect = defs::decode(defs.group(EFFE).unwrap(), tags.get(&root).unwrap()).unwrap();
    let held = matches!(kind, Pulse::Roll | Pulse::Skid);
    assert_eq!(effect.get("loop_start_event"), Some(&Val::Int(if held { 0 } else { -1 })));
    assert_eq!(effect.at("locations[0].marker"), Some(&Val::String(Str::Index(0x0600_022b))));
    if !held {
        assert_eq!(effect.at("locations[1].marker"), Some(&Val::text("forward")));
    }
    let Some(Val::Block(events)) = effect.get("events") else { panic!("Missing events") };
    let mut time = 0.0;
    let mut marks = Vec::new();
    for event in events {
        let Some(Val::Block(parts)) = event.get("parts") else { panic!("Missing parts") };
        assert_eq!(parts.len(), if held { 1 } else { 2 });
        let Some(Val::Ref { target: Target::Key(key), .. }) = parts[0].get("reference") else {
            panic!("Missing decal")
        };
        assert_eq!(key.group, DECA);
        for (i, part) in parts.iter().enumerate() {
            assert_eq!(part.get("location"), Some(&Val::Int(i as i64)));
            assert_eq!(part.get("type_group"), Some(&Val::Int(DECA.as_u32().into())));
            assert_eq!(part.get("reference"), Some(&reference(key.clone())));
            assert_eq!(bounds(part, "radius_modifier_bounds"), 1.0);
        }
        let decal = defs::decode(defs.group(DECA).unwrap(), tags.get(key).unwrap()).unwrap();
        let life = bounds(&decal, "lifetime_bounds");
        assert!(life > 0.0);
        assert_eq!(bounds(&decal, "decay_time_bounds"), life);
        assert_eq!(decal.get("layer"), Some(&Val::Int(1)));
        let Some(Val::Ref { target: Target::Key(bitmap), .. }) = decal.get("bitmap") else {
            panic!("Missing bitmap")
        };
        assert_eq!(bitmap.group, BITM);
        let tree = tags.get(bitmap).unwrap().tree().unwrap();
        let raw = layer.raw(&tree.raws[0]).unwrap();
        // DXT5's first endpoint is the maximum alpha in a 4x4 block.
        let across = SIDE as usize / 4;
        let mut blocks = raw[..across * across * 16].chunks_exact(16).map(|block| block[0]);
        assert_eq!(blocks.next(), Some(0), "clear corner");
        let alpha = blocks.max().unwrap();
        assert!(alpha > 0 && alpha < 128);
        let centre = raw[(across / 2 * across + across / 2) * 16];
        assert_eq!(centre > 0, held || marks.is_empty(), "a glow fills its centre and a ring leaves it clear");
        time += bounds(event, "delay_bounds");
        marks.push(Mark { start: time, life, radius: bounds(&decal, "radius"), alpha });
        time += bounds(event, "duration_bounds");
    }
    marks
}

#[test]
fn impacts_spread_and_fade_in_a_second() {
    let (mut src, _) = fixture::make();
    let mut layer = Layer::new(&mut src);
    install(&mut layer, false).unwrap();
    let touch = marks(&mut layer, Pulse::Touch);
    let land = marks(&mut layer, Pulse::Land);
    for pulse in [&touch, &land] {
        assert_eq!(pulse.len(), RINGS + 1);
        assert_eq!(pulse[0].start, 0.0);
        for pair in pulse[1..].windows(2) {
            assert!(pair[0].start < pair[1].start && pair[1].start < pair[0].start + pair[0].life);
            assert!(pair[0].radius < pair[1].radius);
            assert!(pair[0].alpha > pair[1].alpha);
        }
        let last = pulse.last().unwrap();
        assert!((last.start + last.life - 1.0).abs() < TICK);
    }
    assert!(land.iter().zip(&touch).all(|(l, t)| l.radius > t.radius));
}

#[test]
fn wheel_marks_are_short_and_skids_are_brighter() {
    let (mut src, _) = fixture::make();
    let mut layer = Layer::new(&mut src);
    install(&mut layer, false).unwrap();
    let roll = marks(&mut layer, Pulse::Roll);
    let skid = marks(&mut layer, Pulse::Skid);
    for trail in [&roll, &skid] {
        assert!(trail.len() > 1);
        assert!(trail.windows(2).all(|pair| pair[1].start > pair[0].start && pair[1].start < pair[0].start + pair[0].life));
    }
    assert!(roll[0].life < skid[0].life && skid[0].life < 0.4);
    assert!(roll[0].alpha < skid[0].alpha);
}

#[test]
fn reduced_motion_installs_only_faint_glows() {
    let (mut src, _) = fixture::make();
    {
        let mut layer = Layer::new(&mut src);
        install(&mut layer, true).unwrap();
        for kind in [Pulse::Touch, Pulse::Roll, Pulse::Skid, Pulse::Land] {
            let glow = marks(&mut layer, kind);
            assert_eq!(glow.len(), 1);
            assert!(glow[0].alpha <= 25 && glow[0].life < 0.2);
        }
        assert!(!layer.keys().iter().any(|k| k.path.contains(r"\ring_")));
    }
    assert!(src.keys().iter().all(|k| !k.path.starts_with(ROOT)));
}
