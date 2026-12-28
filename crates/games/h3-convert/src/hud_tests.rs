//! The HUD plan on invented collections; the disc tier plans and writes
//! Guardian's HUDs (docs/games/h3/hud.md).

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
        flashing_animation: None,
        animation: None,
        string: None,
        font: None,
        mirror: [false; 2],
        render: if shader == "meter_single_color" { row_render(0.4) } else { Render::default() },
    }
}

/// A score row meter's render data as the disc's scoreboard has it: the
/// unfilled alpha in `custom_scalar_b`, named by `scalar_output_d`.
fn row_render(unfilled: f32) -> Render {
    let mut r = Render::default();
    r.scalars[3] = "custom_scalar_b".into();
    r.custom_scalars[1] = unfilled;
    r
}

fn collection(name: &str, class: &str, place: Option<Placement>, widgets: Vec<Widget>) -> Collection {
    Collection { name: name.into(), class: class.into(), place, states: BTreeSet::new(), widgets }
}

const SHIELD_STATES: [&str; 2] = ["window_state.f_480i_fullscreen", "unit_misc_state.shield_available"];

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
    // Top centre is half the frame across from the top left; offsets and
    // scales take 544 / 920.
    assert_eq!((p.anchor, p.offset), (Anchor::TopLeft, (274, -5)), "((460 + 4), -8) * 0.591");
    assert_eq!(p.registration, [0.5, 0.0], "origin (0, -1): centred across, top edge down");
    assert_eq!(p.scale, [2.0 * SCALE, SCALE]);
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
    over.states = ["window_state.f_480i_fullscreen", "unit_misc_state.overshield_3"].map(String::from).into();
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
    for want in ["unit_misc_state.overshield_3, which Halo 2", "one shield meter (input 16 past 1", "a flash", "shader medal", "meter input weapon_zoom", "a grenade collection at an anchor"] {
        assert!(all.contains(want), "{want}: {all}");
    }
    assert!(!all.contains("small"), "{all}");
    assert_eq!(plan.losses.len(), 5, "{all}");
}

#[test]
fn a_charge_meter_reads_the_free_charge_input() {
    let panel = collection(
        "ammo_area",
        "weapon_stats",
        Some(place("top_right", [0.0; 2], [12.0, -8.0], [1.0; 2])),
        vec![widget("charge", "meter", "weapon_charge", Some(place("parent", [1.0, 0.0], [-4.0, 50.0], [1.0; 2])), &[])],
    );
    let plan = plan_weapon(&Chud { collections: vec![panel] });
    assert_eq!(plan.pieces.iter().map(|p| p.role).collect::<Vec<_>>(), [Role::Meter(input::CHARGE)]);
    assert_eq!(input::CHARGE, 0x2a);
    assert!(plan.losses.is_empty(), "{:?}", plan.losses);
}

#[test]
fn an_ammo_meter_reads_the_rounds_and_a_count_its_input() {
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
    assert_eq!(plan.pieces[0].offset, (5, 25), "(12 - 4, -8 + 50) * 0.591");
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
    let hilight = widget("hilight", "simple", "grenade_selected", Some(place("parent", [-1.0, -1.0], [8.0, 3.0], [1.0; 2])), &["unit_misc_state.human_gren_selected"]);
    let frag = collection("frag_grenade", "grenades", Some(place("grenade_human", [0.0; 2], [-12.0, -8.0], [1.0; 2])), vec![schematic.clone(), hilight, count.clone(), kudos.clone()]);
    let plasma = collection("plasma_grenade", "grenades", Some(place("grenade_plasma", [0.0; 2], [-12.0, -8.0], [1.0; 2])), vec![count, kudos]);
    let plan = plan_unit(&Chud { collections: vec![frag, plasma] });
    let counts: Vec<_> = plan.pieces.iter().filter_map(|p| match p.role { Role::Count(i) => Some(i), _ => None }).collect();
    assert_eq!(counts, [input::GRENADE_COUNT, input::GRENADE_COUNT + 1]);
    assert_eq!(plan.pieces[0].role, Role::Static);
    // Every type shows; only the selected one's highlight is gated.
    assert_eq!(plan.pieces[0].state, h1hud::STATE);
    assert_eq!((plan.pieces[1].name.as_str(), plan.pieces[1].state), ("hilight", h1hud::GRENADE_STATES[0]));
    assert_eq!(plan.pieces[2].state, h1hud::STATE);
    assert_eq!(plan.pieces[0].anchor, Anchor::TopLeft);
    // Each type at its own anchor, 53 virtual pixels apart.
    assert_eq!(plan.pieces[2].offset, (8, 0), "frag ink centred at (8, 11)");
    assert_eq!(plan.pieces[3].offset, (39, 0), "plasma ink centred at (39, 11)");
    assert_eq!(plan.losses.len(), 2, "{:?}", plan.losses);
    assert!(plan.losses.iter().all(|l| l.contains("impulse_value")), "{:?}", plan.losses);
}

#[test]
fn grenade_counts_centre_in_the_left_half_of_each_selection_frame() {
    let slots = ["grenade_human", "grenade_plasma", "grenade_brute", "grenade_fire"];
    let count = Widget {
        text: true,
        bitmap: None,
        string: Some("chud_out_a".into()),
        ..widget("count", "text_simple", "grenade_count", Some(place("parent", [0.0; 2], [22.0, 23.0], [1.0; 2])), &[])
    };
    let (top, bottom) = h1hud::TEXT_DIGIT_INK;
    for (slot, anchor) in slots.into_iter().enumerate() {
        let c = collection("slot", "grenades", Some(place(anchor, [0.0; 2], [-12.0, -8.0], [1.0; 2])), vec![]);
        let i = count_input(&count, Some(slot as u8)).unwrap();
        let number = piece(&c, &count, Role::Count(i), h1hud::STATE).unwrap();
        let left = (slot as f32 * GRENADE_ANCHOR_OFFSET * SCALE).round() as i16;
        assert_eq!((number.offset.0 - left, number.offset.1 + (top + bottom) / 2), (8, 11), "{anchor}");
    }
}

#[test]
fn text_origin_registers_the_ink_and_leaves_the_sprite_in_place() {
    let c = collection("ammo_area", "weapon_stats", Some(place("top_right", [0.0; 2], [12.0, -8.0], [1.0; 2])), vec![]);
    for (origin, justify, ink) in [(-1.0, 0, 5), (0.0, 1, 11), (1.0, 2, 17)] {
        let at = place("parent", [origin; 2], [-155.0, 19.0], [1.0; 2]);
        let sprite = widget("icon", "simple", "zero", Some(at), &[]);
        let icon = piece(&c, &sprite, Role::Static, h1hud::STATE).unwrap();
        let text = Widget { text: true, bitmap: None, ..sprite };
        let count = piece(&c, &text, Role::Count(input::RESERVE_COUNT), h1hud::STATE).unwrap();
        assert_eq!(icon.offset, (-85, 7));
        assert_eq!(count.justify, justify);
        assert_eq!((count.offset.0, count.offset.1 + ink), icon.offset);
    }
}

#[test]
fn the_spike_and_firebomb_take_the_slot_two_and_three_inputs_and_highlight_bits() {
    let count = |slot: &str| Widget {
        text: true,
        bitmap: None,
        string: Some("chud_out_a".into()),
        ..widget(slot, "text_simple", "grenade_count", Some(place("parent", [0.0; 2], [22.0, 23.0], [1.0; 2])), &[])
    };
    let schematic = widget("schematic", "simple", "zero", Some(place("parent", [-1.0, -1.0], [35.0, 9.0], [1.0; 2])), &[]);
    let hilight = |flag: &str| widget("hilight", "simple", "grenade_selected", Some(place("parent", [-1.0, -1.0], [8.0, 3.0], [1.0; 2])), &[flag]);
    let spike = collection("spike_grenade", "spike_grenade", Some(place("grenade_brute", [0.0; 2], [0.0; 2], [1.0; 2])), vec![schematic.clone(), hilight("unit_misc_state.claymore_gren_selected"), count("c")]);
    let fire = collection("fire_grenade", "fire_grenade", Some(place("grenade_fire", [0.0; 2], [0.0; 2], [1.0; 2])), vec![schematic, hilight("unit_misc_state.fire_gren_selected"), count("c")]);
    let plan = plan_unit(&Chud { collections: vec![spike, fire] });
    assert!(plan.losses.is_empty(), "{:?}", plan.losses);
    let counts: Vec<_> = plan.pieces.iter().filter_map(|p| match p.role { Role::Count(i) => Some(i), _ => None }).collect();
    assert_eq!(counts, [input::HIGH_GRENADE_COUNT, input::HIGH_GRENADE_COUNT + 1]);
    let states: Vec<_> = plan.pieces.iter().map(|p| p.state).collect();
    assert_eq!(states, [h1hud::STATE, HIGH_GRENADE_STATES[0], h1hud::STATE, h1hud::STATE, HIGH_GRENADE_STATES[1], h1hud::STATE]);
    // The show bits are the ones the engine answers: 0x4000 and 0x8000 of word A.
    assert_eq!(u16::from_le_bytes([HIGH_GRENADE_STATES[0][0], HIGH_GRENADE_STATES[0][1]]), 0x4000);
    assert_eq!(u16::from_le_bytes([HIGH_GRENADE_STATES[1][0], HIGH_GRENADE_STATES[1][1]]), 0x8000);
    // Each at its own anchor: the firebomb 53 virtual pixels right of the spike, which is 106 from the frag.
    assert_eq!(plan.pieces[0].anchor, Anchor::TopLeft);
    assert!(plan.pieces[3].offset.0 > plan.pieces[0].offset.0, "{:?}", plan.pieces);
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
    // The whole sprite and the halves it splits into while dual wielding.
    assert_eq!(plan.pieces.iter().map(|p| p.half).collect::<Vec<_>>(), [None, Some(Half::Right), Some(Half::Left)]);
    assert_eq!(plan.pieces[0].anchor, Anchor::Centre);
    assert_eq!(plan.pieces[0].scale, [1.18 * SCALE, 1.18 * SCALE]);
    assert_eq!(plan.losses.len(), 1);
}

#[test]
fn the_normal_crosshair_keeps_its_hand_and_zoom_gates_without_tracking_overlays() {
    let point = |name, states: &[&str]| {
        widget(name, "crosshair", "autoaim", Some(place("crosshair", [0.0; 2], [0.0, -4.0], [1.18; 2])), states)
    };
    let mut cross = collection("crosshair", "crosshair", None, vec![
        point("ordinary", &[
            "weapon_armed_state.right_hand",
            "weapon_armed_state.left_hand",
            "weapon_crosshair_state.enemy",
            "weapon_crosshair_state.normal",
        ]),
        point("track", &["weapon_crosshair_state.plasma_track"]),
        point("target", &["weapon_crosshair_state.enemy"]),
    ]);
    cross.states.insert("unit_zoom_state.unzoomed".into());
    let plan = plan_weapon(&Chud { collections: vec![cross] });
    let whole: Vec<_> = plan.pieces.iter().filter(|p| p.half.is_none()).collect();
    let [p] = &whole[..] else { panic!("{plan:?}") };
    assert_eq!(p.name, "ordinary");
    assert!(weapon_visible(p, 0x40, 1) && weapon_visible(p, 0x40, 2));
    assert!(!weapon_visible(p, 0x40, 4) && !weapon_visible(p, 0x80, 1) && !weapon_visible(p, 0x100, 2));
    assert!(plan.losses.iter().any(|s| s.contains("plasma_track")));
    assert!(plan.losses.iter().any(|s| s.contains("weapon_crosshair_state.enemy")));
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
    assert_eq!((plan.pieces[0].scale, plan.pieces[0].flags), ([SCALE, SCALE], 1));
    let plan = plan_weapon(&Chud { collections: vec![panel([1.0, -1.0])] });
    assert_eq!(plan.pieces[0].flags, 2);
    let plan = plan_weapon(&Chud { collections: vec![panel([0.0, 1.0])] });
    assert!(plan.pieces.is_empty() && plan.losses[0].contains("scale"), "{:?}", plan.losses);
}

#[test]
fn a_mirror_flag_draws_the_sprite_again_flipped_across_its_point() {
    let mut bar = widget("middle_bar", "really_simple", "zero", Some(place("parent", [1.02, 1.0], [0.0, 350.0], [1.0; 2])), &[]);
    bar.mirror = [true, false];
    let mut mask = widget("scope", "simple", "zero", Some(place("crosshair", [-1.0, -1.0], [0.0; 2], [1.5, 1.5])), &[]);
    mask.mirror = [true, true];
    let ring = collection("motion_tracker", "motion_sensor", Some(place("center", [0.0; 2], [0.0; 2], [1.0; 2])), vec![bar]);
    let plan = plan_unit(&Chud { collections: vec![ring] });
    let got: Vec<_> = plan.pieces.iter().map(|p| (p.registration, p.flags, p.offset)).collect();
    assert_eq!(got, [([1.01, 1.0], 0, (272, 411)), ([1.0 - 1.01, 1.0], 1, (272, 411))], "a bar each side of the centre");
    let scope = collection("scope_mask", "crosshair", None, vec![mask]);
    let plan = plan_weapon(&Chud { collections: vec![scope] });
    let flags: Vec<_> = plan.pieces.iter().filter(|p| p.half.is_none()).map(|p| (p.registration, p.flags)).collect();
    assert_eq!(flags, [([0.0, 0.0], 0), ([1.0, 0.0], 1), ([0.0, 1.0], 2), ([1.0, 1.0], 3)], "four quadrants");
}

#[test]
fn the_centre_anchors_are_placed_from_the_frames_corners() {
    let at = |anchor: &str| {
        let c = collection("c", "shield", Some(place(anchor, [0.0; 2], [0.0; 2], [1.0; 2])), vec![widget("meter", "meter", "shield_amount", None, &SHIELD_STATES)]);
        let p = plan_unit(&Chud { collections: vec![c] }).pieces.remove(0);
        (p.anchor, p.offset, p.fit)
    };
    assert_eq!(at("top_center"), (Anchor::TopLeft, (272, 0), tags::hud_fit::TOP));
    assert_eq!(at("center"), (Anchor::TopLeft, (272, 204), tags::hud_fit::CENTRE));
    assert_eq!(at("center2"), at("center"));
    assert_eq!(at("bottom_center"), (Anchor::BottomLeft, (272, 0), tags::hud_fit::BOTTOM));
    assert_eq!(at("crosshair"), (Anchor::Centre, (0, 0), 0));
    assert_eq!(at("bottom_right"), (Anchor::BottomRight, (0, 0), 0));
}

// Halo 2 accepts any show word, then vetoes the widget on any hide word.
fn weapon_visible(p: &Piece, zoom: u16, slot: u16) -> bool {
    let word = |i: usize| u16::from_le_bytes([p.state[i], p.state[i + 1]]);
    (word(0) & zoom != 0 || word(4) & slot != 0) && word(8) & zoom == 0 && word(12) & slot == 0
}

#[test]
fn a_scope_intersects_the_collections_and_widgets_zoom_and_slot_words() {
    let sprite = |name, states: &[&str]| widget(name, "simple", "zero", None, states);
    let mut scope = collection("scope", "crosshair", Some(place("crosshair", [0.0; 2], [0.0; 2], [1.0; 2])), vec![
        sprite("mask", &[]),
        sprite("5x", &["unit_zoom_state.unzoomed", "unit_zoom_state.zoom_lvl_1"]),
        sprite("10x", &["unit_zoom_state.zoom_lvl_2"]),
        sprite("hidden", &["hidden_state.zoomed"]),
        sprite("wrong hand", &["weapon_armed_state.left_hand"]),
    ]);
    scope.states = ["unit_zoom_state.zoom_lvl_1", "unit_zoom_state.zoom_lvl_2", "weapon_armed_state.right_hand"].map(String::from).into();
    let plan = plan_weapon(&Chud { collections: vec![scope] });
    assert_eq!(plan.losses.len(), 2, "{:?}", plan.losses);
    let shown = |a, c| plan.pieces.iter().filter(|p| weapon_visible(p, a, c)).map(|p| p.name.as_str()).collect::<Vec<_>>();
    assert!(shown(0x40, 1).is_empty());
    assert_eq!(shown(0x80, 1), ["mask", "5x"]);
    assert_eq!(shown(0x100, 1), ["mask", "10x"]);
    assert!(shown(0x80, 2).is_empty() && shown(0x100, 4).is_empty());
}

#[test]
fn the_left_ammo_panel_draws_only_on_its_own_pass_and_respects_hidden_zoom() {
    let mut panel = collection("ammo_area_left", "weapon_stats", Some(place("top_left", [0.0; 2], [0.0; 2], [1.0; 2])), vec![
        widget("meter", "meter", "weapon_ammo_loaded", None, &["weapon_armed_state.left_hand", "weapon_armed_state.right_hand"]),
    ]);
    panel.states = ["weapon_armed_state.left_hand", "hidden_state.zoomed"].map(String::from).into();
    let plan = plan_weapon(&Chud { collections: vec![panel] });
    let [meter] = &plan.pieces[..] else { panic!("{:?}", plan.losses) };
    assert_eq!(meter.role, Role::Meter(input::ROUNDS));
    assert!(weapon_visible(meter, 0x40, 2));
    assert!(!weapon_visible(meter, 0x40, 1) && !weapon_visible(meter, 0x40, 4));
    assert!(!weapon_visible(meter, 0x80, 2) && !weapon_visible(meter, 0x100, 2));
}

#[test]
fn weapon_pictures_keep_each_pass_and_leave_the_other_panel_sprites_alone() {
    let panel = |name, picture, hand, x| {
        collection(name, "weapon_stats", Some(place("top_right", [0.0; 2], [x, 6.0], [1.0; 2])), vec![
            widget(picture, "simple", "zero", Some(place("parent", [1.0, -1.0], [0.0; 2], [0.7; 2])), &[hand, "hidden_state.zoomed"]),
            widget("divider", "simple", "zero", None, &[hand]),
        ])
    };
    let plan = plan_weapon(&Chud { collections: vec![
        panel("ammo_area", "scematic", "weapon_armed_state.right_hand", -20.0),
        panel("ammo_area_left", "schematic", "weapon_armed_state.left_hand", -40.0),
        panel("backpack", "scematic", "weapon_armed_state.backpack", -60.0),
    ] });
    assert!(plan.losses.is_empty(), "{:?}", plan.losses);
    for (pair, slot) in plan.pieces.chunks_exact(2).zip([1, 2, 4]) {
        let picture = &pair[0];
        assert_eq!(picture.role, Role::WeaponPicture);
        assert_eq!(pair[1].role, Role::Static);
        assert_eq!(picture.offset, pair[1].offset);
        assert_eq!((picture.registration, picture.scale, picture.sequence), ([1.0, 0.0], [0.7 * SCALE; 2], 2));
        for pass in [1, 2, 4] {
            assert_eq!(weapon_visible(picture, 0x40, pass), pass == slot);
            assert!(!weapon_visible(picture, 0x80, pass));
        }
    }
    assert_eq!(plan.pieces.len(), 6);
}

#[test]
fn a_stowed_weapons_icon_shows_on_the_backpack_pass_and_unsupported_gates_are_losses() {
    let mut backpack = collection("backpack", "weapon_stats", Some(place("top_right", [0.0; 2], [0.0; 2], [1.0; 2])), vec![
        widget("scematic", "simple", "zero", Some(place("parent", [1.0, -1.0], [0.0, 72.0], [0.7, 0.7])), &["unit_zoom_state.unzoomed", "weapon_armed_state.backpack", "hidden_state.zoomed"]),
    ]);
    backpack.states = ["unit_zoom_state.unzoomed", "weapon_armed_state.backpack"].map(String::from).into();
    let cross = collection("crosshair", "crosshair", None, vec![
        widget("headshot", "crosshair", "autoaim", Some(place("crosshair", [0.0; 2], [0.0; 2], [1.0; 2])), &["weapon_armed_state.right_hand", "weapon_crosshair_state.enemy_headshot"]),
        widget("scope_crosshair", "simple", "zero", Some(place("crosshair", [0.0; 2], [0.0; 2], [1.0; 2])), &["unit_zoom_state.zoom_lvl_1"]),
    ]);
    let plan = plan_weapon(&Chud { collections: vec![backpack, cross] });
    let [p, scope] = &plan.pieces[..] else { panic!("{:?}", plan.pieces) };
    assert_eq!(p.name, "scematic");
    assert!(weapon_visible(p, 0x40, 4) && !weapon_visible(p, 0x40, 1) && !weapon_visible(p, 0x80, 4));
    assert!(weapon_visible(scope, 0x80, 1) && !weapon_visible(scope, 0x100, 1));
    let all = plan.losses.join("\n");
    assert!(all.contains("enemy_headshot") && !all.contains("zoom_lvl_1"), "{all}");
    // The sensor's range labels: the 25 m one shows, the others are losses.
    let label = |name: &str, range: &str| widget(name, "simple", "zero", Some(place("parent", [-1.0, 1.0], [87.0, 2.0], [0.8, 0.8])), &[range]);
    let sensor = collection("motion_tracker", "motion_sensor", Some(place("bottom_left", [0.0; 2], [5.0, 3.0], [1.0; 2])), vec![
        label("motion_tracker_25m", "hindsight_state.sensor_range_25m"),
        label("motion_tracker_75m", "hindsight_state.sensor_range_75m"),
    ]);
    let plan = plan_unit(&Chud { collections: vec![sensor] });
    assert_eq!(plan.pieces.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["motion_tracker_25m"]);
    assert!(plan.losses[0].contains("sensor_range_75m"), "{:?}", plan.losses);
}

/// A widget Halo 3 lists for every multiplayer game draws under the Halo 3
/// sandbox (a multiplayer HUD); one for the campaign, a single game type or
/// Forge alone is a named loss, not drawn.
/// The helmet frame's corner plates drew as big translucent panels at the
/// top corners (lab capture); they are named losses, whole, in the full-screen
/// view only, and the rest of the unit HUD is unaffected.
#[test]
fn the_helmet_frame_is_a_named_loss_not_corner_panels() {
    let frame = |name: &str, states: &[&str]| {
        widget(name, "really_simple", "zero", Some(place("parent", [2.73, -1.0], [0.0; 2], [1.0; 2])), states)
    };
    let mut corners = frame("corners_480i", &["window_state.f_480i_fullscreen"]);
    corners.mirror = [true, false];
    let top = collection("in_helmet_top", "undefined_use_parent", Some(place("top_center", [0.0; 2], [0.0; 2], [1.0; 2])), vec![
        corners,
        frame("corners_720", &["window_state.f_720p_fullscreen"]),
    ]);
    let bottom = collection("in_helmet_bottom", "undefined_use_parent", Some(place("bottom_center", [0.0; 2], [0.0; 2], [1.0; 2])), vec![
        frame("middle_bar_480i", &["window_state.f_480i_fullscreen"]),
    ]);
    let plan = plan_unit(&Chud { collections: vec![top, bottom] });
    assert!(plan.pieces.is_empty(), "{:?}", plan.pieces);
    let all = plan.losses.join("\n");
    assert!(all.contains("in_helmet_top / corners_480i") && all.contains("in_helmet_bottom / middle_bar_480i"), "{all}");
    assert!(!all.contains("corners_720"), "another view's widget is no loss: {all}");
    assert_eq!(plan.losses.len(), 2, "{all}");
}

#[test]
fn a_widget_for_any_multiplayer_game_draws_and_the_campaigns_does_not() {
    let at = Some(place("parent", [0.0; 2], [0.0; 2], [1.0; 2]));
    let panel = collection("ammo_area", "weapon_stats", Some(place("top_right", [0.0; 2], [0.0; 2], [1.0; 2])), vec![
        widget("any_mp", "simple", "zero", at.clone(), &["game_state.multi_ffa", "game_state.multi_team", "game_state.mp_slayer"]),
        widget("team_only", "simple", "zero", at.clone(), &["game_state.multi_team", "game_state.mp_ctf"]),
        widget("campaign", "simple", "zero", at.clone(), &["game_state.campaign_solo", "game_state.campaign_coop"]),
        widget("one_type", "simple", "zero", at.clone(), &["game_state.mp_ctf"]),
        widget("forge", "simple", "zero", at, &["game_state.mp_sandbox"]),
    ]);
    let plan = plan_weapon(&Chud { collections: vec![panel] });
    let drawn: Vec<_> = plan.pieces.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(drawn, ["any_mp", "team_only"]);
    let all = plan.losses.join("\n");
    for lost in ["campaign_solo", "mp_ctf", "mp_sandbox"] {
        assert!(all.contains(lost), "{lost}: {all}");
    }
    assert_eq!(plan.losses.len(), 3, "{all}");
}

#[test]
fn halo_3s_sensor_centre_in_halo_2s_frame() {
    assert_eq!(sensor_centre(), [33, -35], "(55, 630 - 690) * 544 / 920");
    assert_eq!(FRAME[0] / VIRTUAL[0], FRAME[1] / VIRTUAL[1], "both 4:3: one scale");
}

#[test]
fn a_collection_with_no_anchor_at_all_is_a_loss() {
    let c = collection("shield_meter", "shield", None, vec![widget("meter", "meter", "shield_amount", None, &SHIELD_STATES)]);
    let plan = plan_unit(&Chud { collections: vec![c] });
    assert!(plan.pieces.is_empty());
    assert!(plan.losses[0].contains("no anchor"), "{:?}", plan.losses);
}

// The owner's disc.

type Guardian = h3_map::H3Map<xiso::FileSlice<std::io::BufReader<std::fs::File>>>;

fn guardian() -> Option<Guardian> {
    let Some(path) = iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return None;
    };
    let img = std::io::BufReader::new(std::fs::File::open(path).expect("open the disc image"));
    Some(h3_map::disc::open_map(img, "maps/guardian.map").unwrap())
}

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardians_player_hud_plans_a_shield_meter_and_its_frame() {
    let Some(mut m) = guardian() else { return };
    let id = m.find_tag("ui\\chud\\spartan", h3_map::FourCc::new("chdt").unwrap()).unwrap();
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
    assert_eq!(meter.fit, tags::hud_fit::TOP);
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
    // Every piece with a bitmap, and the damage glow's marker.
    assert!(plan.damage_glow);
    assert_eq!(widgets(&all), Some(plan.pieces.iter().filter(|p| p.bitmap.is_some()).count() as u32 + 1));
    assert_eq!(widgets(&all).unwrap() - widgets(&none).unwrap(), meters as u32, "the meters add their widgets");
}

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_every_guardian_weapon_hud_plans_and_writes() {
    let Some(mut m) = guardian() else { return };
    let ids = m.tags_of_group(h3_map::FourCc::new("chdt").unwrap());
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

/// The constants the plan takes from `ui\chud\globals`: the 480i view's
/// virtual frame, its sensor centre, and the grenade anchors' step.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_the_globals_give_the_view_the_plan_takes() {
    let Some(mut m) = guardian() else { return };
    let id = m.find_tag("ui\\chud\\globals", h3_map::FourCc::new("chgd").unwrap()).unwrap();
    let t = m.read_typed(id).unwrap();
    let g = &t.root.block("hud_globals").unwrap()[0];
    assert_eq!(g.float("grenade_anchor_offset"), Some(GRENADE_ANCHOR_OFFSET));
    let view = g
        .block("curvature_infos")
        .unwrap()
        .iter()
        .find(|c| c.flag_names("resolution_flags").unwrap() == ["f_480i_fullscreen"])
        .expect("a 480i full-screen view");
    assert_eq!([view.int("virtual_width"), view.int("virtual_height")], [Some(920), Some(690)]);
    assert_eq!(VIRTUAL, [920.0, 690.0]);
    assert_eq!(view.floats("sensor_origin"), Some(&[55.0, 630.0][..]));
    assert_eq!(SENSOR_ORIGIN, [55.0, 630.0 - 690.0]);
}

/// Guardian's player HUD in Halo 2's frame: the shield centred at the top,
/// the frag and plasma grenades side by side at the top left, the tracker
/// at the bottom left, no helmet frame, and no widget
/// gated by a state Halo 2 cannot tell drawn.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardians_player_hud_is_laid_out_as_halo_3s() {
    let Some(mut m) = guardian() else { return };
    let id = m.find_tag("ui\\chud\\spartan", h3_map::FourCc::new("chdt").unwrap()).unwrap();
    let plan = plan_unit(&read(&mut m, id).unwrap());
    let named = |n: &str| plan.pieces.iter().filter(|p| p.name == n).collect::<Vec<_>>();
    let meter = named("meter");
    let [meter] = &meter[..] else { panic!("one shield meter: {meter:?}") };
    assert_eq!(meter.anchor, Anchor::TopLeft);
    assert_eq!(meter.offset.0, 272, "half the frame across");
    assert_eq!(meter.registration, [0.5, 0.0]);
    let schematics = named("schematic");
    assert_eq!(schematics.len(), 4, "frag, plasma, spike and firebomb: {schematics:?}");
    assert!(schematics.iter().all(|p| p.anchor == Anchor::TopLeft && unwielded(p.state) == h1hud::STATE));
    assert!(schematics[1].offset.0 > schematics[0].offset.0 + 20, "plasma right of frag: {schematics:?}");
    let hilights = named("hilight");
    let states: Vec<_> = h1hud::GRENADE_STATES.iter().chain(HIGH_GRENADE_STATES.iter()).copied().collect();
    assert_eq!(hilights.iter().map(|p| unwielded(p.state)).collect::<Vec<_>>(), states);
    let tracker = named("motion_tracker");
    let [tracker] = &tracker[..] else { panic!("{tracker:?}") };
    assert_eq!((tracker.anchor, tracker.registration), (Anchor::BottomLeft, [0.0, 1.0]));
    assert_eq!(named("motion_tracker_25m").len(), 1);
    assert!(named("motion_tracker_75m").is_empty() && named("voice_broadcast1").is_empty() && named("ping").is_empty());
    assert!(named("corners_480i").is_empty() && named("corners_720").is_empty(), "the helmet frame is not drawn");
    assert!(plan.losses.iter().any(|l| l.contains("corners_480i") && l.contains("helmet frame")), "and is named");
    eprintln!("{} pieces; losses:\n{}", plan.pieces.len(), plan.losses.join("\n"));
}

/// The assault rifle's HUD: its panel at the top right, its stowed icon on
/// the backpack pass only, the crosshair at the aim point.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_the_assault_rifles_hud_shows_its_stowed_icon_on_the_backpack_pass() {
    let Some(mut m) = guardian() else { return };
    let id = m.find_tag("ui\\chud\\assault_rifle", h3_map::FourCc::new("chdt").unwrap()).unwrap();
    let plan = plan_weapon(&read(&mut m, id).unwrap());
    let icons: Vec<_> = plan.pieces.iter().filter(|p| p.name == "scematic").collect();
    let [stowed, active] = &icons[..] else { panic!("{icons:?}") };
    assert!(icons.iter().all(|p| p.role == Role::WeaponPicture));
    assert!(weapon_visible(stowed, 0x40, 4) && !weapon_visible(stowed, 0x40, 1));
    assert!(weapon_visible(active, 0x40, 1) && !weapon_visible(active, 0x40, 4));
    assert!(!weapon_visible(stowed, 0x80, 4) && !weapon_visible(active, 0x80, 1));
    let cross = plan.pieces.iter().find(|p| p.name == "ar_crosshair").unwrap();
    assert_eq!((cross.anchor, cross.offset), (Anchor::Centre, (0, 0)));
    let count = plan.pieces.iter().find(|p| p.name == "ammo_count").unwrap();
    assert_eq!((count.anchor, count.role), (Anchor::TopRight, Role::Count(input::RESERVE_COUNT)));
    assert_eq!((count.offset, count.justify), ((-85, -4), 1), "reserve ink centred at (-85, 7)");
}

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_weapon_pictures_are_named_only_when_they_have_standalone_images() {
    use map::build::FixupKind;
    use h1_objects::health_hud::{BITMAP_WIDGET_SIZE, NHDT_BITMAP_WIDGETS, widget};

    let Some(mut m) = guardian() else { return };
    let path = r"ui\chud\assault_rifle";
    let id = m.find_tag(path, h3_map::FourCc::new("chdt").unwrap()).unwrap();
    let mut plan = plan_weapon(&read(&mut m, id).unwrap());
    plan.pieces.retain(|p| p.role == Role::WeaponPicture);
    assert_eq!(plan.pieces.len(), 2);
    let shaders = Shaders::default();
    for baked in [false, true] {
        let (out, skipped) = nhdt(&m, &plan, path, "halo3\\", &shaders, |p, source| {
            baked.then(|| TagKey::new(FourCC(*b"bitm"), format!("{}_test_picture_{}", source.path, p.state[4])))
        }).unwrap();
        assert!(skipped.is_empty());
        let bitmaps = out.root.fixups.iter().find_map(|f| match &f.kind {
            FixupKind::Block { child, .. } if f.offset as usize == NHDT_BITMAP_WIDGETS => Some(child),
            _ => None,
        }).unwrap();
        for (i, p) in plan.pieces.iter().enumerate() {
            let at = i * BITMAP_WIDGET_SIZE;
            let fixup = |field| bitmaps.fixups.iter().find(|f| f.offset as usize == at + field).map(|f| &f.kind);
            let reference = |field| match fixup(field) {
                Some(FixupKind::TagRef(id)) => out.refs.key(*id).unwrap(),
                _ => panic!("missing widget reference at {field:#x}"),
            };
            let name = if baked { WEAPON_PICTURE_WIDGET } else { p.name.as_str() };
            assert_eq!(fixup(0), Some(&FixupKind::StringId(name.into())));
            assert_eq!(reference(widget::SHADER), if baked { &shaders.tinted } else { &shaders.plain });
            assert_eq!(reference(widget::BITMAP).path.contains("_test_picture_"), baked);
            assert_eq!(bitmaps.bytes[at + widget::SEQUENCES], if baked { 0 } else { p.sequence });
            assert_eq!(&bitmaps.bytes[at + widget::STATE..at + widget::STATE_END], &p.state);
        }
    }
}

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardians_scope_shows_the_label_for_each_zoom_level() {
    let Some(mut m) = guardian() else { return };
    let id = m.find_tag("ui\\chud\\sniper_rifle", h3_map::FourCc::new("chdt").unwrap()).unwrap();
    let plan = plan_weapon(&read(&mut m, id).unwrap());
    let piece = |name: &str| plan.pieces.iter().find(|p| p.name == name).unwrap_or_else(|| panic!("{name}: {:?}", plan.losses));
    for (name, levels) in [("scope_mask", [false, true, true]), ("5x", [false, true, false]), ("10x", [false, false, true])] {
        let p = piece(name);
        assert_eq!([0x40, 0x80, 0x100].map(|z| weapon_visible(p, z, 1)), levels, "{name}");
    }
}

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardians_left_panel_shows_the_meter_without_its_flash_only_borders() {
    let Some(mut m) = guardian() else { return };
    let id = m.find_tag("ui\\chud\\plasma_pistol", h3_map::FourCc::new("chdt").unwrap()).unwrap();
    let plan = plan_weapon(&read(&mut m, id).unwrap());
    let meter = plan.pieces.iter().find(|p| p.name == "meter" && p.anchor == Anchor::TopLeft).expect("left meter");
    assert!(weapon_visible(meter, 0x40, 2) && !weapon_visible(meter, 0x40, 1));
    assert!(!plan.pieces.iter().any(|p| p.name == "meter_border_flash_left" || p.name == "meter_border_lowbatt_left"));
}

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardians_normal_plasma_reticle_is_written_for_both_hands() {
    use h1_objects::health_hud::{NHDT_BITMAP_WIDGETS, widget};
    let Some(mut m) = guardian() else { return };
    let path = r"ui\chud\plasma_pistol";
    let id = m.find_tag(path, h3_map::FourCc::new("chdt").unwrap()).unwrap();
    let mut plan = plan_weapon(&read(&mut m, id).unwrap());
    plan.pieces.retain(|p| p.anchor == Anchor::Centre);
    // Its halves need baked bitmaps (none here): `nhdt` leaves them out.
    let halves: Vec<_> = plan.pieces.iter().filter_map(|p| p.half).collect();
    assert_eq!(halves, [Half::Right, Half::Left]);
    plan.pieces.retain(|p| p.half.is_none());
    let [p] = &plan.pieces[..] else { panic!("{:?}", plan.losses) };
    assert_eq!(p.name, "pistol_crosshair_normal");
    assert_eq!((p.offset, p.sequence, p.scale), ((0, -2), 10, [1.18 * SCALE; 2]));
    assert!(weapon_visible(p, 0x40, 1) && weapon_visible(p, 0x40, 2));
    assert!(!weapon_visible(p, 0x40, 4) && !weapon_visible(p, 0x80, 1));
    assert!(plan.losses.iter().any(|s| s.contains("pistol_crosshair_trackable")));
    let (out, skipped) = nhdt(&m, &plan, path, "halo3\\", &Shaders::default(), |_, _| None).unwrap();
    assert!(skipped.is_empty());
    let bitmap = out.root.fixups.iter().find_map(|f| match &f.kind {
        map::build::FixupKind::Block { child, .. } if f.offset as usize == NHDT_BITMAP_WIDGETS => Some(child),
        _ => None,
    }).unwrap();
    assert_eq!(bitmap.bytes[widget::SEQUENCES], 10);
}

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_a_meter_uses_the_single_sequence_of_its_derived_ramp() {
    use h1_objects::health_hud::{NHDT_BITMAP_WIDGETS, widget};
    let Some(mut m) = guardian() else { return };
    let id = m.find_tag(r"ui\chud\assault_rifle", h3_map::FourCc::new("chdt").unwrap()).unwrap();
    let mut plan = plan_weapon(&read(&mut m, id).unwrap());
    plan.pieces.retain(|p| p.role.meter() && p.sequence == 11);
    assert!(!plan.pieces.is_empty());
    let (out, skipped) = nhdt(&m, &plan, r"ui\chud\assault_rifle", "halo3\\", &Shaders::default(), |_, k| Some(k.clone())).unwrap();
    assert!(skipped.is_empty());
    let bitmap = out.root.fixups.iter().find_map(|f| match &f.kind {
        map::build::FixupKind::Block { child, .. } if f.offset as usize == NHDT_BITMAP_WIDGETS => Some(child),
        _ => None,
    }).unwrap();
    assert_eq!(&bitmap.bytes[widget::SEQUENCES..widget::SEQUENCES + 3], &[0, 0, 0]);
}

/// The shield meter's art decodes, so its ramp takes the art's shape.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_the_shield_meters_ramp_takes_the_arts_shape() {
    let Some(path) = iso_path() else { return };
    let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "guardian").unwrap();
    let id = set.main.find_tag("ui\\chud\\bitmaps\\shield_meter", h3_map::FourCc::new("bitm").unwrap()).unwrap();
    let bm = h3_map::bitmap::Bitmap::read(&set.main.read_typed(id).unwrap()).unwrap();
    let mut pages = h3_map::bitmap::Pages::default();
    let (w, h, texels) = sprite_texels(&mut set, &mut pages, &bm, id, 0).unwrap();
    assert_eq!((w, h), (311, 28));
    assert_eq!(texels.len(), 311 * 28 * 4);
    // Every row in the middle of the shield is filled, including those
    // that would fall in Xenos row padding if its DXT blocks were tight.
    let alpha = |x: usize, y: usize| texels[(y * 311 + x) * 4 + 3];
    assert!((4..24).all(|y| alpha(155, y) > 0));
    assert_eq!((alpha(155, 0), alpha(155, 27)), (0, 0));
}

#[test]
fn the_scoreboards_rows_are_fed_as_halo_2s_and_stacked_at_the_bottom_right() {
    let row = |name: &str, anchor: &str, widget_name: &str| {
        let meter = widget(widget_name, "meter_single_color", "s_b_friendly_score", Some(place("parent", [1.0, 1.0], [0.0, 0.0], [1.0, 1.0])), &[]);
        let mut score = meter.clone();
        score.text = true;
        score.bitmap = None;
        score.string = Some("chud_out_b".into());
        score.place = Some(place("parent", [1.0, 1.0], [-140.0, 4.0], [1.0, 1.0]));
        collection(name, "undefined_use_parent", Some(place(anchor, [0.0; 2], [0.0; 2], [1.0; 2])), vec![meter, score])
    };
    let mut plan = plan_scoreboard(&Chud {
        collections: vec![row("friendly_area", "s_b_friendly", "friendly_score"), row("enemy_area", "s_b_enemy", "enemy_score")],
    });
    assert!(plan.losses.is_empty(), "{:?}", plan.losses);
    // Each row's backing draws just before its meter, at its place.
    let backings: Vec<_> = plan.pieces.iter().enumerate().filter(|(_, p)| p.role.backing()).map(|(i, p)| (i, p.role, p.offset)).collect();
    assert_eq!(
        backings,
        [(0, Role::Retail(&retail::PLAYER_SCORE_BACKING), plan.pieces[1].offset), (3, Role::Retail(&retail::OTHER_PLAYER_SCORE_BACKING), plan.pieces[4].offset)]
    );
    plan.pieces.retain(|p| !p.role.backing());
    // No matching ramp leaves the source text placement intact.
    let original = plan.clone();
    align_score_rows(&mut plan, |_| None);
    assert_eq!(plan, original);
    align_score_rows(&mut plan, |_| Some(31));
    let got: Vec<_> = plan.pieces.iter().map(|p| (p.role, p.anchor, p.offset, p.state)).collect();
    let up = -(SCOREBOARD_SPACING * SCALE).round() as i16;
    // A 31-row bar occupies 18 HUD pixels. The digits' ink is centred
    // nine pixels above each bottom edge, with the source x unchanged.
    let text = (-83, -20);
    let above = (-83, -35);
    assert_eq!(
        got,
        [
            (Role::Retail(&retail::PLAYER_SCORE), Anchor::BottomRight, (0, 0), retail::PLAYER_SCORE.state),
            (Role::Retail(&retail::PLAYER_SCORE_TEXT), Anchor::BottomRight, text, retail::PLAYER_SCORE_TEXT.state),
            (Role::Retail(&retail::OTHER_PLAYER_SCORE), Anchor::BottomRight, (0, up), retail::OTHER_PLAYER_SCORE.state),
            (Role::Retail(&retail::OTHER_PLAYER_SCORE_TEXT), Anchor::BottomRight, above, retail::OTHER_PLAYER_SCORE_TEXT.state),
        ],
        "the viewer's row at the corner, the other row {SCOREBOARD_SPACING} virtual pixels above"
    );
    assert!(plan.pieces[0].role.meter() && !plan.pieces[0].role.text());
    assert!(plan.pieces[1].role.text() && plan.pieces[1].bitmap.is_none());
    // Pair by role, independent of draw order or sharing a bitmap.
    plan.pieces[2].scale[1] = 2.0;
    plan.pieces.reverse();
    align_score_rows(&mut plan, |_| Some(31));
    assert_eq!(plan.pieces[0].offset, (-83, up - 31 - 11));
    assert_eq!(plan.pieces[2].offset, text);
    // Halo 2's retail words: the rows show in every multiplayer game (D
    // 0x30), the other only with another row to show (D 0x100, hidden on
    // D 0x200), each hidden on A 0x400.
    assert_eq!(&retail::OTHER_PLAYER_SCORE.state[6..8], &0x130u16.to_le_bytes());
    assert_eq!(&retail::OTHER_PLAYER_SCORE.state[14..16], &0x200u16.to_le_bytes());
    assert_eq!(&retail::PLAYER_SCORE.state[8..10], &0x400u16.to_le_bytes());
}

#[test]
fn scoreboard_widgets_halo_2_has_none_for_are_named_losses() {
    let at = |anchor: &str| Some(place(anchor, [1.0, 1.0], [-159.0, 0.0], [1.0, 1.0]));
    // The viewer's marker follows the drawn score's width.
    let who = widget("who_am_i", "simple", "zero", at("s_b_friendly_score_offset"), &[]);
    // A broadcast icon Halo 2's scoreboard has no widget for.
    let radio = widget("broadcast", "simple", "zero", at("bottom_right"), &[]);
    // A widget with no render data: Halo 3 draws nothing.
    let speaker = widget("speaker", "", "zero", at("parent"), &[]);
    let plan = plan_scoreboard(&Chud {
        collections: vec![
            collection("posession_markers", "undefined_use_parent", None, vec![who]),
            collection("team_broadcast_indicator", "undefined_use_parent", at("bottom_right"), vec![radio]),
            collection("speaker_name", "undefined_use_parent", at("bottom_right"), vec![speaker]),
        ],
    });
    assert!(plan.pieces.is_empty(), "{:?}", plan.pieces);
    assert_eq!(plan.losses.len(), 3, "{:?}", plan.losses);
    assert!(plan.losses[0].contains("who_am_i") && plan.losses[0].contains("+0x1400"), "{}", plan.losses[0]);
    assert!(plan.losses[1].contains("no Halo 2 scoreboard widget"), "{}", plan.losses[1]);
    assert!(plan.losses[2].contains("no render data"), "{}", plan.losses[2]);
}

/// Guardian's scoreboard: both rows' meters and scores, the variant's
/// name, the time left, the talking player's name and the first-person
/// arming meter, each fed as Halo 2's, and an `nhdt` of them.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardians_scoreboard_plans_halo_2s_rows_in_halo_3s_art() {
    let Some(mut m) = guardian() else { return };
    let id = m.find_tag("ui\\chud\\scoreboard", h3_map::FourCc::new("chdt").unwrap()).unwrap();
    let mut plan = plan_scoreboard(&read(&mut m, id).unwrap());
    let mut names: Vec<_> = plan
        .pieces
        .iter()
        .map(|p| match p.role {
            Role::Retail(r) => r.name,
            r => panic!("{}: {r:?}", p.name),
        })
        .collect();
    names.sort();
    assert_eq!(
        names,
        // Each row: its backing, its meter and its score.
        [
            "bomb_defusal",
            "other_player_score",
            "other_player_score",
            "other_player_score",
            "player_score",
            "player_score",
            "player_score",
            "talking_player",
            "time_left",
            "variant_name"
        ],
        "losses:\n{}",
        plan.losses.join("\n")
    );
    for p in plan.pieces.iter().filter(|p| p.role.text()) {
        eprintln!("{}: style {:?}, state {:02x?}", p.name, p.style, p.state);
        assert!(p.style.is_some(), "{}: Halo 3 names its font", p.name);
    }
    let meter = plan.pieces.iter().find(|p| p.name == "friendly_score" && p.role.meter()).unwrap();
    assert_eq!((meter.anchor, meter.offset, meter.registration), (Anchor::BottomRight, (0, 0), [1.0, 1.0]));
    let bitmap = h3_map::bitmap::Bitmap::read(&m.read_typed(meter.bitmap.unwrap()).unwrap()).unwrap();
    let (w, h) = sprite_size(&bitmap, meter.sequence).unwrap();
    assert_eq!((w, h), (144, 31));
    align_score_rows(&mut plan, |_| Some(h));
    // Each score's ink centred on its 31-row meter at the score's scale.
    let up = -(SCOREBOARD_SPACING * SCALE).round();
    for (role, bottom) in [(&retail::PLAYER_SCORE_TEXT, 0.0), (&retail::OTHER_PLAYER_SCORE_TEXT, up)] {
        let number = plan.pieces.iter().find(|p| p.role == Role::Retail(role)).unwrap();
        let s = number.style.map_or(1.0, |t| t.scale);
        let y = (bottom - 0.5 * h as f32 * SCALE - ink_rows(0.5, s)).round() as i16;
        assert_eq!((number.offset, number.justify), ((-83, y), 2));
    }
    assert!(plan.losses.iter().any(|l| l.contains("who_am_i")), "{:?}", plan.losses);
    let (out, skipped) = nhdt(&m, &plan, "ui\\chud\\scoreboard", "halo3\\", &Shaders::default(), |_, k| Some(k.clone())).unwrap();
    assert!(skipped.is_empty(), "{skipped:?}");
    assert_eq!(out.key.path, "halo3\\ui\\chud\\scoreboard_h3_hud");
    eprintln!("{} pieces; losses:\n{}", plan.pieces.len(), plan.losses.join("\n"));
}

fn render(colours: [&str; 4], scalar_a: &str) -> Render {
    Render {
        colours: [colours[0], colours[1], colours[2], colours[3], "custom_color_a", "custom_color_a"].map(String::from),
        custom: [[0, 0, 0], [0x10, 0x20, 0x30], [0, 0, 0], [0, 0, 0]],
        scalars: [scalar_a, "external_input_a", "external_input_a", "external_input_a", "external_input_a", "external_input_a"].map(String::from),
        custom_scalars: [0.5, 0.0, 0.0, 0.0],
        input_b: "zero".into(),
    }
}

fn halo3_palette() -> Palette {
    Palette(
        [("primary_background", [0x03, 0x1c, 0x38]), ("secondary_background", [0x24, 0x8b, 0xff]), ("highlight", [0x5d, 0xa9, 0xff])]
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect(),
    )
}

fn static_piece(shader: &str, input: &str, render: Render) -> Piece {
    let mut w = widget("w", shader, input, Some(place("top_left", [0.0; 2], [0.0; 2], [1.0; 2])), &[]);
    w.render = render;
    let c = collection("c", "shield", None, vec![]);
    piece(&c, &w, Role::Static, h1hud::STATE).unwrap()
}

/// A static widget at rest: its outputs read the palette and its custom
/// colours, `sa` its input; the bake is `chud_simple`'s
/// `(G cA + (1 - G) cB)(1 - sa) + B cC + sa cD`, the alpha the art's.
#[test]
fn a_static_sprite_is_baked_in_its_halo_3_colours() {
    let p = static_piece("simple", "zero", render(["highlight", "custom_color_a", "custom_color_b", "flash"], "external_input_a"));
    let t = tint(&p, &halo3_palette()).unwrap();
    assert!(!t.crosshair);
    assert_eq!(t.sa, 0.0);
    assert_eq!(t.colours[0], [0x5d as f32 / 255.0, 0xa9 as f32 / 255.0, 1.0]);
    assert_eq!(t.colours[2], [0x10 as f32 / 255.0, 0x20 as f32 / 255.0, 0x30 as f32 / 255.0]);
    // `flash` (output d) is not read at sa 0, so the palette need not have it.
    assert_eq!(t.colours[3], [0.0; 3]);
    // G full: highlight; G none, B full: custom b; the alpha kept.
    let out = tinted(&[0, 255, 0, 200, 0, 0, 255, 7, 0, 128, 0, 255], &t);
    assert_eq!(&out[0..4], &[0x5d, 0xa9, 0xff, 200]);
    assert_eq!(&out[4..8], &[0x10, 0x20, 0x30, 7]);
    assert_eq!(&out[8..12], &[0x2f, 0x55, 0x80, 255], "half G: half the highlight over black");
    // A custom scalar `sa` reads output d too, which must then be known.
    let half = static_piece("simple", "zero", render(["highlight", "custom_color_a", "custom_color_a", "flash"], "custom_scalar_a"));
    assert_eq!(tint(&half, &halo3_palette()).unwrap_err(), "colour flash");
}

/// The crosshair takes the colour `sa` picks: a at rest.
#[test]
fn a_crosshair_is_baked_in_the_colour_sa_picks() {
    let p = static_piece("crosshair", "zero", render(["highlight", "primary_background", "secondary_background", "custom_color_a"], "external_input_a"));
    let t = tint(&p, &halo3_palette()).unwrap();
    assert!(t.crosshair);
    assert_eq!(tinted(&[1, 2, 3, 99], &t), [0x5d, 0xa9, 0xff, 99]);
    assert_ne!(tint_name(&t), tint_name(&tint(&static_piece("simple", "zero", p.render.clone()), &halo3_palette()).unwrap()));
}

/// Colours only known while playing, inputs other than zero and one, and
/// other shaders are not baked: the sprite keeps Halo 2's colour, named.
#[test]
fn colours_known_only_in_play_are_not_baked() {
    let pal = halo3_palette();
    let animated = static_piece("simple", "zero", render(["color_animation_a", "custom_color_a", "custom_color_a", "custom_color_a"], "external_input_a"));
    assert_eq!(tint(&animated, &pal).unwrap_err(), "colour color_animation_a");
    let input = static_piece("simple", "shield_amount", render(["highlight", "custom_color_a", "custom_color_a", "custom_color_a"], "external_input_a"));
    assert_eq!(tint(&input, &pal).unwrap_err(), "input shield_amount");
    let meter = static_piece("meter", "zero", render(["highlight", "custom_color_a", "custom_color_a", "custom_color_a"], "external_input_a"));
    assert_eq!(tint(&meter, &pal).unwrap_err(), "shader meter");
}

/// The default colour set of `ui\chud\globals`, and the Spartan's helmet
/// frame and shield border in it.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardians_palette_and_the_helmet_frames_tint() {
    let Some(mut m) = guardian() else { return };
    let pal = palette(&mut m).unwrap();
    assert_eq!(pal.0["primary_background"], [0x03, 0x1c, 0x38]);
    assert_eq!(pal.0["secondary_background"], [0x24, 0x8b, 0xff]);
    assert_eq!(pal.0["highlight"], [0x5d, 0xa9, 0xff]);
    let id = m.find_tag("ui\\chud\\spartan", h3_map::FourCc::new("chdt").unwrap()).unwrap();
    let plan = plan_unit(&read(&mut m, id).unwrap());
    // The sensor frame is one tinted sprite. Including the animated
    // ping as another static layer washes out the background.
    let frames: Vec<_> = plan.pieces.iter().filter(|p| p.name == "motion_tracker").collect();
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].role, Role::Static);
    assert!(tint(frames[0], &pal).is_ok());
    assert!(!plan.pieces.iter().any(|p| p.name == "ping"));
    let mut baked = 0;
    for p in plan.pieces.iter().filter(|p| p.role == Role::Static) {
        match tint(p, &pal) {
            Ok(_) => baked += 1,
            Err(why) => eprintln!("{}: {why}", p.name),
        }
    }
    eprintln!("{baked} of the static pieces baked");
    assert!(baked > 0);
}

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_conduit_reserve_uses_centred_sprites_at_the_authored_point() {
    use h1_objects::health_hud::{BITMAP_WIDGET_SIZE, NHDT_BITMAP_WIDGETS, widget};
    let Some(mut m) = guardian() else { return };
    let path = r"ui\chud\assault_rifle";
    let id = m.find_tag(path, h3_map::FourCc::new("chdt").unwrap()).unwrap();
    let mut plan = plan_weapon(&read(&mut m, id).unwrap());
    plan.pieces.retain(|p| p.name == "ammo_count");
    assert_eq!(plan.pieces.len(), 1);
    let shaders = Shaders {
        digits: Some(DigitAtlas { key: TagKey::new(FourCC(*b"bitm"), "digits"), registration_y: 11.5 / 26.0 }),
        ..Shaders::default()
    };
    let (out, skipped) = nhdt(&m, &plan, path, "halo3\\", &shaders, |_, _| None).unwrap();
    assert!(skipped.is_empty());
    let bitmap = out.root.fixups.iter().find_map(|f| match &f.kind {
        map::build::FixupKind::Block { child, .. } if f.offset as usize == NHDT_BITMAP_WIDGETS => Some(child),
        _ => None,
    }).unwrap();
    assert_eq!(bitmap.bytes.len(), 4 * BITMAP_WIDGET_SIZE);
    for (place, w) in bitmap.bytes.chunks_exact(BITMAP_WIDGET_SIZE).enumerate() {
        let word = |i: usize| u16::from_le_bytes([w[i], w[i + 1]]);
        assert_eq!(word(widget::SPECIAL), tags::hud_digit::centred(place as u8, 4));
        assert_eq!(w[widget::INPUTS], input::RESERVE_COUNT);
        for at in widget::OFFSETS {
            assert_eq!((word(at) as i16, word(at + 2) as i16), (-85, 7));
        }
    }
}

/// Halo 3's font names give the face and its nominal size; a text of
/// Conduit 18 at widget scale 1 draws in Halo 2's Conduit 13 at
/// 18 / 13 of [`SCALE`], and the `nhdt` widget carries it.
#[test]
fn a_texts_halo_3_font_sets_its_drawn_scale() {
    assert_eq!(font_size("f_06_conduit_18"), Some(("conduit", 18.0)));
    assert_eq!(font_size("f_10_pragmata_14"), Some(("pragmata", 14.0)));
    assert_eq!(font_size("conduit"), None);
    let style = text_style("f_06_conduit_18", 1.0).unwrap();
    assert_eq!(style.font, h1hud::TEXT_FONT);
    assert!((style.scale - 18.0 * SCALE / 13.0).abs() < 1e-6, "{}", style.scale);
    // About 10.6 HUD pixels of a 13 pixel face.
    assert!((style.scale * h1hud::TEXT_FONT_SIZE - 10.64).abs() < 0.01);
    let c = collection("ammo_area", "weapon_stats", Some(place("top_right", [0.0; 2], [12.0, -8.0], [1.0; 2])), vec![]);
    let mut w = Widget { text: true, bitmap: None, ..widget("count", "text_simple", "weapon_ammo_reserve", Some(place("parent", [0.0; 2], [0.0; 2], [2.0, 2.0])), &[]) };
    w.font = Some("f_06_conduit_18".into());
    let p = piece(&c, &w, Role::Count(input::RESERVE_COUNT), h1hud::STATE).unwrap();
    let s = p.style.unwrap().scale;
    assert!((s - 2.0 * 18.0 * SCALE / 13.0).abs() < 1e-6, "the widget's scale too: {s}");
    // The ink's centre is registered at the point at that scale.
    assert_eq!(p.offset.1, (-8.0 * SCALE).round() as i16 - (11.0 * s).round() as i16);
    // A sprite has no style; the text widget writes its scale in every mode.
    assert_eq!(piece(&c, &widget("icon", "simple", "zero", None, &[]), Role::Static, h1hud::STATE).unwrap().style, None);
    let text = |scale| h1hud::TextWidget {
        name: "t".into(),
        inputs: [0; 4],
        state: [0; 20],
        anchor: Anchor::TopLeft,
        flags: 0,
        shader: map::TagId(0),
        string: "x",
        justification: 0,
        offset: (0, 0),
        font: h1hud::TEXT_FONT,
        scale,
    };
    let b = text(Some(0.5)).bytes();
    for at in h1hud::text::SCALES {
        assert_eq!(&b[at..at + 4], &0.5f32.to_le_bytes());
    }
    assert!(text(None).bytes()[0x34..0x40].iter().all(|&v| v == 0), "no scale writes 0, drawn at the font's size");
}

/// A score drawn at its font's scale has its digits' ink centred on its
/// meter: the ink rows of Halo 2's font at that scale, not unscaled.
#[test]
fn a_scaled_score_is_centred_on_its_meter_from_the_fonts_ink() {
    let meter = widget("friendly_score", "meter_single_color", "s_b_friendly_score", Some(place("parent", [1.0, 1.0], [0.0, 0.0], [1.0, 1.0])), &[]);
    let mut score = Widget { text: true, bitmap: None, string: Some("chud_out_b".into()), ..meter.clone() };
    score.place = Some(place("parent", [1.0, 1.0], [-140.0, 4.0], [1.0, 1.0]));
    score.font = Some("f_06_conduit_18".into());
    let row = collection("friendly_area", "undefined_use_parent", Some(place("s_b_friendly", [0.0; 2], [0.0; 2], [1.0; 2])), vec![meter, score]);
    let mut plan = plan_scoreboard(&Chud { collections: vec![row] });
    assert!(plan.losses.is_empty(), "{:?}", plan.losses);
    align_score_rows(&mut plan, |_| Some(31));
    let text = plan.pieces.iter().find(|p| p.role == Role::Retail(&retail::PLAYER_SCORE_TEXT)).unwrap();
    let s = text.style.unwrap().scale;
    // The 31-row bar is 18.3 HUD pixels tall, its centre 9.2 above the corner.
    let centre = -0.5 * 31.0 * SCALE;
    let ink = f32::from(text.offset.1) + ink_rows(0.5, s);
    assert!((ink - centre).abs() <= 0.5, "ink centre {ink}, meter centre {centre}");
    assert_eq!(text.offset.1, -18, "9 rows of ink centre at {s}, not Halo 2's unscaled 11");
}

/// Halo 3's own gates: the variant's name on `variant_name_available`
/// keeps Halo 2's every-game words; one on the round's start, a state
/// Halo 2's HUD has no word for, is a loss and not drawn all game; the
/// time left and the talking player take the words of their states.
#[test]
fn scoreboard_pieces_carry_halo_3s_gates() {
    let text = |name: &str, states: &[&str]| Widget {
        text: true,
        bitmap: None,
        string: Some("chud_out_a".into()),
        ..widget(name, "text_simple", "zero", Some(place("parent", [1.0, 1.0], [0.0, -50.0], [1.0, 1.0])), states)
    };
    let at = || Some(place("bottom_right", [0.0; 2], [0.0; 2], [1.0; 2]));
    let plan_of = |c: &str, w: Widget| plan_scoreboard(&Chud { collections: vec![collection(c, "undefined_use_parent", at(), vec![w])] });
    // Halo 3's own: the collection's `variant_name_available` (the disc's
    // `ui\chud\scoreboard`).
    let named = plan_of("variant_name", text("variant_name", &["game_engine_state.variant_name_available"]));
    assert!(named.losses.is_empty(), "{:?}", named.losses);
    assert_eq!(named.pieces[0].state, retail::VARIANT_NAME.state);
    let start = plan_of("variant_name", text("variant_name", &["game_engine_state.round_start_period"]));
    assert!(start.pieces.is_empty() && start.losses[0].contains("round_start_period"), "{:?}", start.losses);
    let always = plan_of("variant_name", text("variant_name", &["game_state.multi_team"]));
    assert_eq!(always.pieces[0].state, retail::VARIANT_NAME.state);
    let word = |s: &[u8; 20], at: usize| u16::from_le_bytes([s[at], s[at + 1]]);
    // Time left: Halo 2's own words already ask for a time limit.
    let time = plan_of("time_remaining", text("time", &["game_engine_state.time_left_available"]));
    assert_eq!((word(&time.pieces[0].state, 6), word(&time.pieces[0].state, 14)), (0x40, 0x80));
    // The talking player's name: Halo 2's own word D 0x800 already.
    let speaker = plan_of("speaker_name", text("name", &["game_engine_state.talking_player_available"]));
    assert_eq!(speaker.pieces[0].state, retail::TALKING_PLAYER.state);
    // A state with no complement on a piece shown in every game: its bit alone.
    let armed = plan_of("variant_name", text("variant_name", &["game_engine_state.arming_meter_available"]));
    let s = armed.pieces[0].state;
    assert_eq!([0, 2, 4, 6].map(|at| word(&s, at)), [0, 0, 0, 0x400]);
    assert_eq!(word(&s, 8), 0x400, "still hidden on A 0x400");
    // Two states Halo 2 cannot ask for together.
    let either = plan_of("speaker_name", text("name", &["game_engine_state.arming_meter_available", "game_engine_state.time_left_available"]));
    assert!(either.pieces.is_empty() && either.losses[0].contains("either"), "{:?}", either.losses);
    // The viewer's score is in every multiplayer game: its words stay.
    let friendly = scoreboard_state(
        &collection("friendly_area", "undefined_use_parent", at(), vec![]),
        &text("friendly_score", &["game_engine_state.friendly_score_available"]),
        &retail::PLAYER_SCORE_TEXT,
    );
    assert_eq!(friendly, Ok(retail::PLAYER_SCORE_TEXT.state));
}

/// A row's backing is Halo 3's unfilled meter: the frame (blue 0) keeps
/// its alpha, the inside (blue 1) fades to the row's unfilled alpha, a
/// dark texel (green under a half) dims; the colour is the widget's.
#[test]
fn a_rows_backing_keeps_the_frame_and_fades_the_inside() {
    // Texels of the disc's `scoreboard_meter` sequence 0: the top edge,
    // the inside, the shadow under it.
    let texels = [0xff, 0xde, 0x00, 0xff, 0xff, 0x99, 0xff, 0xb3, 0x9b, 0x29, 0x4c, 0xff];
    let out = backing_texels(&texels, 0.4);
    let alpha: Vec<u8> = out.chunks_exact(4).map(|t| t[3]).collect();
    assert_eq!(alpha[0], 0xff, "the frame at its own alpha");
    assert_eq!(alpha[1], (0xb3 as f32 * 0.4).round() as u8, "the inside at 0.4 of it");
    let shadow = 255.0 * (1.0 - 0x4c as f32 / 255.0 * 0.6) * (2.0 * 0x29 as f32 / 255.0);
    assert_eq!(alpha[2], shadow.round() as u8, "the shadow dimmed by its green");
    assert!(out.chunks_exact(4).all(|t| t[..3] == [255; 3]), "white: the shader's colour is the row's");
}

/// The unfilled alpha is the custom scalar `scalar_output_d` names; an
/// input or an animation there has no fixed value, and the row's backing
/// is a named loss while its meter and score draw.
#[test]
fn a_rows_unfilled_alpha_is_its_named_custom_scalar() {
    assert_eq!(unfilled_alpha(&row_render(0.5)), Ok(0.5));
    let mut animated = row_render(0.5);
    animated.scalars[3] = "flash_animation".into();
    assert!(unfilled_alpha(&animated).unwrap_err().contains("flash_animation"));
    let mut meter = widget("friendly_score", "meter_single_color", "s_b_friendly_score", Some(place("parent", [1.0, 1.0], [0.0; 2], [1.0; 2])), &[]);
    meter.render = animated;
    let row = collection("friendly_area", "undefined_use_parent", Some(place("s_b_friendly", [0.0; 2], [0.0; 2], [1.0; 2])), vec![meter]);
    let plan = plan_scoreboard(&Chud { collections: vec![row] });
    assert_eq!(plan.pieces.iter().map(|p| p.role).collect::<Vec<_>>(), [Role::Retail(&retail::PLAYER_SCORE)]);
    assert!(plan.losses[0].contains("its backing"), "{:?}", plan.losses);
}

/// The backing takes its row meter's inputs, colour and words, through
/// the shader that draws a texel's alpha in the widget's colour.
#[test]
fn a_rows_backing_is_fed_as_its_meter_in_the_rows_colour() {
    for (b, m) in [(&retail::PLAYER_SCORE_BACKING, &retail::PLAYER_SCORE), (&retail::OTHER_PLAYER_SCORE_BACKING, &retail::OTHER_PLAYER_SCORE)] {
        assert_eq!((b.inputs, b.special, b.state), (m.inputs, m.special, m.state));
        assert_eq!(b.shader, "ui\\hud\\shaders\\widget_simple_custom");
        assert!(Role::Retail(b).backing() && !Role::Retail(b).meter() && !Role::Retail(b).text());
    }
}

/// Halo 3's `flahsy` as the disc's Spartan HUD has it: `chud_meter` on the
/// shield, invisible while active, the `shields_out` flash on an empty
/// shield, mirrored across its point, custom colour a `#ff1111`.
fn flahsy() -> Widget {
    let mut states = SHIELD_STATES.to_vec();
    states.push("non_weapon_flash.shield_empty");
    let mut w = widget("flahsy", "meter", "shield_amount", Some(place("parent", [1.02, 0.0], [0.0, -15.0], [1.7, 1.0])), &states);
    w.active_animation = Some("ui\\chud\\animations\\invisible".into());
    w.flashing_animation = Some("ui\\chud\\animations\\shields_out".into());
    w.mirror = [true, false];
    w.render.colours = ["custom_color_a"; 6].map(String::from);
    w.render.custom[0] = [0xff, 0x11, 0x11];
    w
}

#[test]
fn the_empty_shields_glow_is_planned_mirrored_on_both_sides() {
    let c = collection("shield_meter", "shield", Some(place("top_center", [0.0, -1.0], [0.0, 0.0], [1.0, 1.0])), vec![flahsy()]);
    let plan = plan_unit(&Chud { collections: vec![c] });
    assert!(plan.losses.is_empty(), "{:?}", plan.losses);
    assert_eq!(plan.pieces.len(), 2);
    assert!(plan.pieces.iter().all(|p| p.role == Role::Glow && p.registration[1] == 0.5));
    // The sprite's right edge on the point, and its copy's left edge.
    assert!((plan.pieces[0].registration[0] - 1.01).abs() < 1e-6 && plan.pieces[0].flags == 0);
    assert!((plan.pieces[1].registration[0] + 0.01).abs() < 1e-6 && plan.pieces[1].flags == 1);
    assert_eq!(plan.pieces[0].scale, [1.7 * SCALE, SCALE]);
}

#[test]
fn a_glow_in_another_colour_is_drawn_in_the_spartans_and_named() {
    let mut w = flahsy();
    // The Elite's: black filled side, its unfilled side the enemy crosshair red.
    w.render.colours[2] = "crosshair_enemy".into();
    w.render.colours[3] = "crosshair_enemy".into();
    let c = collection("shield_meter", "shield", Some(place("top_center", [0.0, -1.0], [0.0, 0.0], [1.0, 1.0])), vec![w]);
    let plan = plan_unit(&Chud { collections: vec![c] });
    assert_eq!(plan.pieces.len(), 2);
    assert!(plan.losses.len() == 1 && plan.losses[0].contains("#ff1111"), "{:?}", plan.losses);
    // Without its flash it is no glow: a widget drawn only by a flash.
    let mut w = flahsy();
    w.flashing_animation = None;
    let c = collection("shield_meter", "shield", Some(place("top_center", [0.0, -1.0], [0.0, 0.0], [1.0, 1.0])), vec![w]);
    let plan = plan_unit(&Chud { collections: vec![c] });
    assert!(plan.pieces.is_empty() && plan.losses[0].contains("drawn only by a flash"), "{:?}", plan.losses);
}

/// `state` without the wield bits of its hide word A ([`wield`]).
fn unwielded(mut s: [u8; 20]) -> [u8; 20] {
    s[8] &= !((ONE_HAND | TWO_HANDS) as u8);
    s
}

// As `weapon_visible`, with `hands` the unit's word A bit for the weapons
// it holds ([`ONE_HAND`], [`TWO_HANDS`]).
fn held_visible(p: &Piece, hands: u16, zoom: u16, slot: u16) -> bool {
    let word = |i: usize| u16::from_le_bytes([p.state[i], p.state[i + 1]]);
    let a = hands | zoom;
    (word(0) & a != 0 || word(4) & slot != 0) && word(8) & a == 0 && word(12) & slot == 0
}

#[test]
fn a_single_wield_widget_hides_while_dual_wielding_and_a_dual_one_is_kept() {
    let mut single = collection("ammo_area", "weapon_stats", Some(place("top_right", [0.0; 2], [0.0; 2], [1.0; 2])), vec![
        widget("meter", "meter", "weapon_ammo_loaded", None, &[]),
    ]);
    single.states = ["unit_armed_state.unarmed", "unit_armed_state.single_wielding", "weapon_armed_state.right_hand"].map(String::from).into();
    let mut dual = collection("ammo_area_dual", "weapon_stats", Some(place("top_left", [0.0; 2], [0.0; 2], [1.0; 2])), vec![
        widget("meter", "meter", "weapon_ammo_loaded", None, &["weapon_armed_state.left_hand"]),
    ]);
    dual.states = ["unit_armed_state.dual_wielding"].map(String::from).into();
    let plan = plan_weapon(&Chud { collections: vec![single, dual] });
    assert!(plan.losses.is_empty(), "{:?}", plan.losses);
    let [one, two] = &plan.pieces[..] else { panic!("{:?}", plan.pieces) };
    assert!(held_visible(one, ONE_HAND, 0x40, 1) && !held_visible(one, TWO_HANDS, 0x40, 1));
    assert!(held_visible(two, TWO_HANDS, 0x40, 2));
    assert!(!held_visible(two, ONE_HAND, 0x40, 2) && !held_visible(two, TWO_HANDS, 0x40, 1));
}

#[test]
fn a_unit_widget_keeps_its_wield_gate_and_a_support_weapon_alone_is_a_loss() {
    let sprite = |name, states: &[&str]| widget(name, "simple", "zero", Some(place("parent", [0.0; 2], [0.0; 2], [1.0; 2])), states);
    let frag = collection("frag", "grenades", Some(place("grenade_human", [0.0; 2], [0.0; 2], [1.0; 2])), vec![
        sprite("armed", &["unit_armed_state.single_wielding", "unit_armed_state.dual_wielding"]),
        sprite("one", &["unit_armed_state.unarmed", "unit_armed_state.single_wielding"]),
        sprite("support", &["unit_armed_state.support_weapon"]),
    ]);
    let plan = plan_unit(&Chud { collections: vec![frag] });
    let state = |n: &str| plan.pieces.iter().find(|p| p.name == n).map(|p| p.state);
    assert_eq!(state("armed"), Some(h1hud::STATE));
    assert_eq!(state("one"), Some(hide_a(h1hud::STATE, TWO_HANDS)));
    assert_eq!(state("support"), None);
    assert!(plan.losses.iter().any(|l| l.contains("support_weapon") && l.contains("one hand")), "{:?}", plan.losses);
}

#[test]
fn a_single_crosshair_splits_at_the_aim_while_dual_wielding() {
    let hands = ["weapon_armed_state.right_hand", "weapon_armed_state.left_hand"];
    let cross = collection("crosshair", "crosshair", None, vec![
        widget("smg_crosshair", "crosshair", "autoaim", Some(place("crosshair", [0.0; 2], [0.0; 2], [1.0; 2])), &hands),
    ]);
    let plan = plan_weapon(&Chud { collections: vec![cross] });
    let [whole, right, left] = &plan.pieces[..] else { panic!("{:?}", plan.pieces) };
    assert_eq!((whole.half, right.half, left.half), (None, Some(Half::Right), Some(Half::Left)));
    // One weapon held: the whole sprite. Two: each walk draws its hand's half.
    assert!(held_visible(whole, ONE_HAND, 0x40, 1) && held_visible(whole, ONE_HAND, 0x40, 2));
    assert!(!held_visible(whole, TWO_HANDS, 0x40, 1) && !held_visible(whole, TWO_HANDS, 0x40, 2));
    assert!(held_visible(right, TWO_HANDS, 0x40, 1) && !held_visible(right, TWO_HANDS, 0x40, 2));
    assert!(held_visible(left, TWO_HANDS, 0x40, 2) && !held_visible(left, TWO_HANDS, 0x40, 1));
    assert!(!held_visible(right, ONE_HAND, 0x40, 1) && !held_visible(left, ONE_HAND, 0x40, 2));
    // The halves meet at the aim: a centred sprite 8 texels wide keeps 4 each.
    let texels = [255u8; 8 * 4];
    let alpha = |p: &Piece| half_texels(&texels, 8, p).chunks(4).map(|t| t[3] != 0).collect::<Vec<_>>();
    assert_eq!(alpha(right), [false, false, false, false, true, true, true, true]);
    assert_eq!(alpha(left), [true, true, true, true, false, false, false, false]);
    assert_eq!(alpha(whole), [true; 8]);
    assert_ne!(half_name(right, 8), half_name(left, 8));
    assert_eq!(half_name(whole, 8), None);
    // A bracket left of the aim and its mirrored copy right of it: each
    // hand keeps the one on its side whole and none of the other.
    let mut bracket = widget("bracket", "crosshair", "autoaim", Some(place("crosshair", [1.0, 0.0], [0.0; 2], [1.0; 2])), &hands);
    bracket.mirror = [true, false];
    let plan = plan_weapon(&Chud { collections: vec![collection("crosshair", "crosshair", None, vec![bracket])] });
    let kept = |half, flags| {
        plan.pieces.iter().find(|p| p.half == Some(half) && p.flags == flags).map(|p| alpha(p).into_iter().filter(|a| *a).count())
    };
    assert_eq!([kept(Half::Left, 0), kept(Half::Left, 1)], [Some(8), Some(0)]);
    assert_eq!([kept(Half::Right, 0), kept(Half::Right, 1)], [Some(0), Some(8)]);
}

#[test]
fn a_weapon_with_its_own_dual_crosshair_keeps_it_unsplit() {
    let point = |name, states: &[&str]| widget(name, "crosshair", "autoaim", Some(place("crosshair", [0.0; 2], [0.0; 2], [1.0; 2])), states);
    let cross = collection("crosshair", "crosshair", None, vec![
        point("single", &["unit_armed_state.single_wielding", "weapon_armed_state.right_hand"]),
        point("dual_right", &["unit_armed_state.dual_wielding", "weapon_armed_state.right_hand"]),
        point("dual_left", &["unit_armed_state.dual_wielding", "weapon_armed_state.left_hand"]),
    ]);
    let plan = plan_weapon(&Chud { collections: vec![cross] });
    assert!(plan.pieces.iter().all(|p| p.half.is_none()), "{:?}", plan.pieces);
    let [single, right, left] = &plan.pieces[..] else { panic!("{:?}", plan.pieces) };
    assert!(held_visible(single, ONE_HAND, 0x40, 1) && !held_visible(single, TWO_HANDS, 0x40, 1));
    assert!(held_visible(right, TWO_HANDS, 0x40, 1) && !held_visible(right, ONE_HAND, 0x40, 1) && !held_visible(right, TWO_HANDS, 0x40, 2));
    assert!(held_visible(left, TWO_HANDS, 0x40, 2) && !held_visible(left, TWO_HANDS, 0x40, 1));
}

/// The `halo3` HUD layout's sensor centre, which the HUD swap places
/// Halo 2's sensor at under the `halo3` HUD (`game_core::hud_swap`), is
/// the converted HUD's own.
#[test]
fn the_halo3_layouts_sensor_is_the_converted_huds() {
    let p = hud_kit_core::layout::Profile::named("halo3").expect("a halo3 HUD layout");
    assert_eq!(p.sensor, sensor_centre());
    assert_eq!(p.split_sensor, sensor_centre());
}

/// Every Guardian weapon HUD keeps its wield gates: none is a loss for its
/// `unit_armed_state` but a support weapon's, and each crosshair either
/// has its own dual sprites or splits.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardians_weapon_huds_keep_their_wield_gates_and_split_their_crosshairs() {
    let Some(mut m) = guardian() else { return };
    let (mut split, mut own) = (0, 0);
    for id in m.tags_of_group(h3_map::FourCc::new("chdt").unwrap()) {
        let name = m.tag_name(id).unwrap().to_owned();
        let chud = read(&mut m, id).unwrap_or_else(|e| panic!("{name}: {e}"));
        if !chud.is_weapon() {
            continue;
        }
        let plan = plan_weapon(&chud);
        let armed: Vec<_> = plan.losses.iter().filter(|l| l.contains("unit_armed_state") && !l.contains("support_weapon")).collect();
        assert!(armed.is_empty(), "{name}: {armed:?}");
        let centre: Vec<_> = plan.pieces.iter().filter(|p| p.anchor == Anchor::Centre && p.role == Role::Static).collect();
        if centre.iter().any(|p| p.half.is_some()) {
            split += 1;
        } else if centre.iter().any(|p| held_visible(p, TWO_HANDS, 0x40, 1) || held_visible(p, TWO_HANDS, 0x40, 2)) {
            own += 1;
        }
        eprintln!("{name}: {} halves, {} centred", centre.iter().filter(|p| p.half.is_some()).count(), centre.len());
    }
    eprintln!("{split} weapon HUDs split their crosshair, {own} draw their own dual one");
    assert!(split + own > 0);
}
