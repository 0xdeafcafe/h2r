//! The HUD plan on invented collections; the disc tier plans and writes
//! Guardian's HUDs (docs/tools/h3/hud.md).

use super::*;
use crate::tests::iso_path;

fn place(anchor: &str, origin: [f32; 2], offset: [f32; 2], scale: [f32; 2]) -> Placement {
    Placement { anchor: anchor.into(), origin, offset, scale }
}

fn widget(name: &str, shader: &str, input: &str, place: Option<Placement>, states: &[&str]) -> Widget {
    Widget {
        name: name.into(),
        text: false,
        layer: "inherited".into(),
        place,
        states: states.iter().map(|s| s.to_string()).collect(),
        shader: shader.into(),
        input_a: input.into(),
        bitmap: Some(H3Id(0xe000_0001)),
        sequence: 2,
        active_animation: None,
        string: None,
    }
}

fn collection(name: &str, class: &str, place: Option<Placement>, widgets: Vec<Widget>) -> Collection {
    Collection { name: name.into(), class: class.into(), place, widgets }
}

const SHIELD_STATES: [&str; 2] = ["window_state.f_720p_fullscreen", "unit_misc_state.shield_available"];

#[test]
fn a_shield_meter_is_a_meter_on_input_16_placed_from_its_collection() {
    let c = collection(
        "shield_meter",
        "shield",
        Some(place("top_center", [0.0, -1.0], [0.0, 0.0], [1.0, 1.0])),
        vec![widget(
            "meter",
            "meter_shield",
            "shield_amount",
            Some(place("parent", [0.0, -1.0], [4.0, -8.0], [2.0, 1.0])),
            &SHIELD_STATES,
        )],
    );
    let plan = plan_unit(&Chud { collections: vec![c] });
    assert!(plan.losses.is_empty(), "{:?}", plan.losses);
    let [p] = &plan.pieces[..] else { panic!("{:?}", plan.pieces) };
    assert_eq!(p.role, Role::Meter(input::SHIELD));
    // Top centre is Halo 2's centre, 240 up; the offset halves.
    assert_eq!((p.anchor, p.offset), (Anchor::Centre, (2, -244)));
    assert_eq!(p.registration, [0.5, 0.0], "origin (0, -1): centred across, top edge down");
    assert_eq!(p.scale, [1.0, 0.5]);
    assert_eq!(p.sequence, 2);
    assert_eq!(p.state, h1hud::STATE);
}

#[test]
fn what_the_plan_cannot_place_is_named_not_dropped() {
    let shield = |w: Widget| collection("shield_meter", "shield", Some(place("top_center", [0.0; 2], [0.0; 2], [1.0; 2])), vec![w]);
    let base = |name: &str, shader: &str, input: &str| {
        widget(name, shader, input, Some(place("parent", [0.0; 2], [0.0; 2], [1.0; 2])), &SHIELD_STATES)
    };
    // A widget of another resolution is not in the full-screen view and is no loss.
    let mut quarter = base("small", "simple", "zero");
    quarter.states = ["window_state.f_480i_quarterscreen", "unit_misc_state.shield_available"].map(String::from).into();
    // An overshield layer, a flash and a shader the plan has no role for.
    let mut over = base("over", "meter_shield", "shield_amount_3");
    over.states = ["window_state.f_720p_fullscreen", "unit_misc_state.overshield_3"].map(String::from).into();
    let mut flash = base("flash", "meter", "shield_amount");
    flash.active_animation = Some("ui\\chud\\animations\\invisible".into());
    let odd = base("odd", "medal", "zero");
    // A meter on an input Halo 2 has none for.
    let unknown = base("unknown", "meter", "weapon_zoom");
    let c = Chud {
        collections: vec![
            shield(quarter),
            shield(over),
            shield(flash),
            shield(odd),
            shield(unknown),
            collection("firebomb_grenade", "fire_grenade", None, vec![]),
            collection("messages", "messages", None, vec![]),
        ],
    };
    let plan = plan_unit(&c);
    assert!(plan.pieces.is_empty());
    let all = plan.losses.join("\n");
    for want in ["overshield layer", "a flash", "shader medal", "meter input weapon_zoom", "Halo 2 has no state for this grenade"] {
        assert!(all.contains(want), "{want}: {all}");
    }
    assert!(!all.contains("small"), "{all}");
    assert_eq!(plan.losses.len(), 5, "{all}");
}

#[test]
fn an_ammo_meter_reads_the_rounds_and_a_count_is_a_loss() {
    let panel = collection(
        "ammo_area",
        "weapon_stats",
        Some(place("top_right", [0.0; 2], [12.0, -8.0], [1.0; 2])),
        vec![
            widget("meter", "meter", "weapon_ammo_loaded", Some(place("parent", [1.0, 0.0], [-4.0, 50.0], [1.0; 2])), &[]),
            widget("divider", "simple", "zero", Some(place("parent", [-1.0, -1.0], [-126.0, 7.0], [1.0; 2])), &[]),
            Widget { text: true, bitmap: None, string: Some("chud_out_a".into()), ..widget("ammo_count", "text_simple", "weapon_ammo_reserve", None, &[]) },
        ],
    );
    let plan = plan_weapon(&Chud { collections: vec![panel] });
    let roles: Vec<_> = plan.pieces.iter().map(|p| (p.name.as_str(), p.role)).collect();
    assert_eq!(
        roles,
        [("meter", Role::Meter(input::ROUNDS)), ("divider", Role::Static), ("ammo_count", Role::Count(input::RESERVE_COUNT))]
    );
    assert_eq!(plan.pieces[2].bitmap, None);
    assert_eq!(plan.pieces[0].anchor, Anchor::TopRight);
    assert_eq!(plan.pieces[0].offset, (4, 21), "(12 - 4, -8 + 50), halved");
    assert_eq!(plan.pieces[0].registration, [1.0, 0.5]);
    assert_eq!(plan.pieces[0].state, h1hud::ACTIVE_WEAPON_STATE);
    assert!(plan.losses.is_empty(), "{:?}", plan.losses);
}

#[test]
fn a_kudos_count_is_a_loss_and_a_grenade_count_reads_its_type() {
    let kudos = Widget {
        text: true,
        bitmap: None,
        string: Some("chud_out_a".into()),
        ..widget("kudos", "text_simple", "impulse_value", None, &[])
    };
    let mut count = Widget {
        text: true,
        bitmap: None,
        string: Some("chud_out_a".into()),
        ..widget("grenade_count", "text_simple", "grenade_count", Some(place("parent", [0.0; 2], [22.0, 23.0], [1.0; 2])), &[])
    };
    count.layer = "inherited".into();
    let schematic = widget("schematic", "simple", "zero", Some(place("parent", [-1.0, -1.0], [35.0, 9.0], [1.0; 2])), &[]);
    let frag = collection("frag_grenade", "grenades", Some(place("grenade_human", [0.0; 2], [-12.0, -8.0], [1.0; 2])), vec![schematic.clone(), count.clone(), kudos.clone()]);
    let plasma = collection("plasma_grenade", "grenades", Some(place("grenade_plasma", [0.0; 2], [-12.0, -8.0], [1.0; 2])), vec![count, kudos]);
    let plan = plan_unit(&Chud { collections: vec![frag, plasma] });
    let counts: Vec<_> = plan.pieces.iter().filter_map(|p| match p.role { Role::Count(i) => Some(i), _ => None }).collect();
    assert_eq!(counts, [input::GRENADE_COUNT, input::GRENADE_COUNT + 1]);
    assert_eq!(plan.pieces[0].role, Role::Static);
    assert_eq!(plan.pieces[0].state, h1hud::GRENADE_STATES[0]);
    assert_eq!(plan.pieces[2].state, h1hud::GRENADE_STATES[1]);
    assert_eq!(plan.pieces[0].anchor, Anchor::TopLeft);
    assert_eq!(plan.losses.len(), 2, "{:?}", plan.losses);
    assert!(plan.losses.iter().all(|l| l.contains("impulse_value")), "{:?}", plan.losses);
}

#[test]
fn a_crosshair_is_centred_and_flashes_are_left_out() {
    let cross = collection(
        "crosshair",
        "crosshair",
        None,
        vec![widget("ar_crosshair", "crosshair", "autoaim", Some(place("crosshair", [0.0; 2], [0.0; 2], [1.18, 1.18])), &["weapon_armed_state.right_hand"])],
    );
    let mut flashes = collection("warning_flashes_spartan", "weapon_stats", None, vec![widget("w", "simple", "zero", None, &[])]);
    flashes.widgets[0].layer = "flashes".into();
    let plan = plan_weapon(&Chud { collections: vec![cross, flashes] });
    assert_eq!(plan.pieces.len(), 1);
    assert_eq!(plan.pieces[0].anchor, Anchor::Centre);
    assert_eq!(plan.pieces[0].scale, [0.59, 0.59]);
    assert_eq!(plan.losses.len(), 1);
}

#[test]
fn a_negative_scale_is_a_mirror_and_a_zero_one_is_a_loss() {
    let panel = |scale: [f32; 2]| {
        collection(
            "panel",
            "weapon_stats",
            Some(place("top_left", [0.0; 2], [0.0; 2], [1.0; 2])),
            vec![widget("scematic", "simple", "zero", Some(place("parent", [1.0, -1.0], [-2.0, -6.0], scale)), &[])],
        )
    };
    let plan = plan_weapon(&Chud { collections: vec![panel([-1.0, 1.0])] });
    assert_eq!((plan.pieces[0].scale, plan.pieces[0].flags), ([0.5, 0.5], 1));
    let plan = plan_weapon(&Chud { collections: vec![panel([1.0, -1.0])] });
    assert_eq!(plan.pieces[0].flags, 2);
    let plan = plan_weapon(&Chud { collections: vec![panel([0.0, 1.0])] });
    assert!(plan.pieces.is_empty() && plan.losses[0].contains("scale"), "{:?}", plan.losses);
}

#[test]
fn a_collection_with_no_anchor_at_all_is_a_loss() {
    let c = collection("shield_meter", "shield", None, vec![widget("meter", "meter", "shield_amount", None, &SHIELD_STATES)]);
    let plan = plan_unit(&Chud { collections: vec![c] });
    assert!(plan.pieces.is_empty());
    assert!(plan.losses[0].contains("no anchor"), "{:?}", plan.losses);
}

// The owner's disc.

type Guardian = h3map::H3Map<xiso::FileSlice<std::io::BufReader<std::fs::File>>>;

fn guardian() -> Option<Guardian> {
    let Some(path) = iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return None;
    };
    let img = std::io::BufReader::new(std::fs::File::open(path).expect("open the disc image"));
    Some(h3map::disc::open_map(img, "maps/guardian.map").unwrap())
}

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardians_player_hud_plans_a_shield_meter_and_its_frame() {
    let Some(mut m) = guardian() else { return };
    let id = m.find_tag("ui\\chud\\spartan", h3map::FourCc::new("chdt").unwrap()).unwrap();
    let chud = read(&mut m, id).unwrap();
    assert_eq!(chud.collections.len(), 22);
    let shield = &chud.collections[1];
    assert_eq!((shield.name.as_str(), shield.class.as_str()), ("shield_meter", "shield"));
    assert_eq!(shield.widgets[0].name, "flahsy");
    assert_eq!(shield.widgets[2].name, "meter");
    assert_eq!(shield.widgets[2].shader, "meter_shield");
    assert_eq!(shield.widgets[2].input_a, "shield_amount");
    let plan = plan_unit(&chud);
    let meter = plan.pieces.iter().find(|p| p.name == "meter").expect("the shield meter");
    assert_eq!(meter.role, Role::Meter(input::SHIELD));
    assert!(plan.pieces.len() > 3, "{} pieces", plan.pieces.len());
    assert!(plan.pieces.iter().any(|p| matches!(p.role, Role::Count(i) if i == input::GRENADE_COUNT)), "a frag count");
    // Written: every piece one widget, a meter left out without a ramp.
    let (none, skipped) = nhdt(&m, &plan, "ui\\chud\\spartan", "halo3\\", &Shaders::default(), |_, _| None).unwrap();
    let meters = plan.pieces.iter().filter(|p| matches!(p.role, Role::Meter(_))).count();
    assert_eq!(skipped.len(), meters);
    assert_eq!(none.key.path, "halo3\\ui\\chud\\spartan_h3_hud");
    let (all, skipped) = nhdt(&m, &plan, "ui\\chud\\spartan", "halo3\\", &Shaders::default(), |_, k| Some(k.clone())).unwrap();
    assert!(skipped.is_empty());
    let widgets = |o: &Out| {
        o.root.fixups.iter().find_map(|f| match &f.kind {
            map::build::FixupKind::Block { count, .. } if f.offset == 0x08 => Some(*count),
            _ => None,
        })
    };
    assert_eq!(widgets(&all), Some(plan.pieces.iter().filter(|p| p.bitmap.is_some()).count() as u32));
    assert_eq!(widgets(&all).unwrap() - widgets(&none).unwrap(), meters as u32, "the meters add their widgets");
}

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_every_guardian_weapon_hud_plans_and_writes() {
    let Some(mut m) = guardian() else { return };
    let ids = m.tags_of_group(h3map::FourCc::new("chdt").unwrap());
    let (mut huds, mut pieces, mut meters) = (0, 0, 0);
    for id in ids {
        let name = m.tag_name(id).unwrap().to_owned();
        let chud = read(&mut m, id).unwrap_or_else(|e| panic!("{name}: {e}"));
        if !chud.collections.iter().any(|c| c.class == "weapon_stats") {
            continue;
        }
        let plan = plan_weapon(&chud);
        for p in &plan.pieces {
            assert!(p.offset.0.abs() < 1280 && p.offset.1.abs() < 720, "{name}: {p:?}");
            assert!(p.scale.iter().all(|s| s.is_finite() && *s > 0.0), "{name}: {p:?}");
            assert!(p.flags < 4, "{name}: {p:?}");
            meters += usize::from(matches!(p.role, Role::Meter(_)));
        }
        nhdt(&m, &plan, &name, "halo3\\", &Shaders::default(), |_, k| Some(k.clone())).unwrap_or_else(|e| panic!("{name}: {e}"));
        pieces += plan.pieces.len();
        huds += 1;
    }
    eprintln!("{huds} weapon HUDs, {pieces} pieces, {meters} meters");
    assert!(huds > 20 && pieces > huds && meters > 0);
}
