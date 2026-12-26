//! GO1's index and packing acceptance (docs/apps/studio/view-gameplay-objects.md, "Slices").
use super::*;
use crate::geometry::{Gameplay, rotation};
use crate::layers::Preset;
use crate::marker_view::game_markers::Item;
use crate::marker_view::placed;
use crate::volumes::{Frame, TriggerVolume, Volumes};

fn marker(block: BlockKind, index: usize, at: Vec3) -> Marker {
    Marker {
        block,
        index,
        position: at,
        axes: rotation([0.0; 3]),
        scale: 1.0,
        object: None,
    }
}

fn flags(markers: &[Marker], fields: &[(i64, i64)]) -> Vec<Placed> {
    placed(
        markers,
        |m| Gameplay {
            flag_type: Some(fields[m.index].0),
            identifier: Some(fields[m.index].1),
            team: Some(1),
            ..Gameplay::default()
        },
        |_| Item::Weapon,
        |_| false,
        None,
    )
}

fn length(w: &Wire) -> f32 {
    let d = sub([w.b[0], w.b[1], w.b[2]], [w.a[0], w.a[1], w.a[2]]);
    crate::geometry::dot(d, d).sqrt()
}

/// The simple view, and the game's own look in a view with no strips.
const SIMPLE: AreaDress = AreaDress { style: Style::Simple, strips: true };
const NO_STRIPS: AreaDress = AreaDress { style: Style::InGame, strips: false };

/// Three non-collinear corners of one hill are one annotation with one
/// outline; pointing at any corner hovers the whole hill.
#[test]
fn three_corners_of_a_hill_make_one_outline() {
    let corners = [
        marker(BlockKind::NetgameFlags, 0, [0.0, 0.0, 1.0]),
        marker(BlockKind::NetgameFlags, 1, [6.0, 0.0, 1.0]),
        marker(BlockKind::NetgameFlags, 2, [2.0, 5.0, 1.0]),
    ];
    let index = index(flags(&corners, &[(11, 1); 3]), &[], &Layers::default());
    assert_eq!(index.len(), 1, "{index:?}");
    let hill = &index[0];
    assert_eq!(hill.members.len(), 3);
    assert_eq!(hill.target, Target::Placement(BlockKind::NetgameFlags, 0));
    assert_eq!(hill.family, Family::Objective);
    let rest = pack_dressed(&index, &Palette::default(), SIMPLE, None, |_| State::Rest);
    assert_eq!(rest.wires.len(), 3, "one floor edge per hull side");
    assert!(rest.wires.iter().all(|w| w.width() == REST_WIDTH && w.color[3] <= REST_LINE));
    assert!(rest.fills.is_empty() && rest.glyphs.is_empty());
    let hover = Some(Target::Placement(BlockKind::NetgameFlags, 2));
    let hovered = pack_selection_dressed(&index, &Palette::default(), SIMPLE, &[], None, hover);
    let (fringes, outline): (Vec<Wire>, Vec<Wire>) = hovered.wires.iter().partition(|w| is_fringe(w));
    assert!(outline.len() > rest.wires.len(), "hover restores the wall and marker");
    assert!(!hovered.fills.is_empty());
    assert!(outline.iter().all(|w| w.width() == HOVER_WIDTH));
    // GO2: each expanded wire has its dark fringe, drawn first.
    assert_eq!(fringes.len(), outline.len());
    assert!(fringes.iter().all(|w| w.width() == HOVER_WIDTH + 2.0 * FRINGE_WIDTH));
    assert!(hovered.wires[..fringes.len()].iter().all(is_fringe));
    assert!(!rest.wires.iter().any(is_fringe), "no fringe at rest");
}

/// A trigger volume a kill trigger names draws once, as a kill volume;
/// with the kill layer hidden, once as a trigger; with both hidden, not.
#[test]
fn a_dual_role_volume_draws_once() {
    let volumes = Volumes {
        triggers: vec![TriggerVolume {
            name_id: 0,
            name: None,
            parent: None,
            frame: Frame {
                origin: [0.0; 3],
                forward: [1.0, 0.0, 0.0],
                up: [0.0, 0.0, 1.0],
                size: [2.0, 3.0, 4.0],
            },
        }],
        kills: vec![0],
        switches: Vec::new(),
        error: None,
    };
    let all = placed(&[], |_| Gameplay::default(), |_| Item::Weapon, |_| false, Some(&volumes));
    assert_eq!(all.len(), 2, "one per role");
    // Volume layers start hidden; this test turns both roles on.
    let mut layers = Layers::default();
    layers.set(LayerId::Volume(VolumeKind::Kill), true);
    layers.set(LayerId::Volume(VolumeKind::Trigger), true);
    let one = index(all.clone(), &[], &layers);
    assert_eq!(one.len(), 1);
    assert_eq!(one[0].layer(), LayerId::Volume(VolumeKind::Kill));
    assert_eq!((one[0].target, one[0].family), (Target::Volume(0), Family::Danger));
    // At rest, a quiet zone: twelve thin edges seen through the scene,
    // faint face rims and the kill hatch; no glyph, no solid face.
    let rest = pack(&one, &Palette::default(), None, |_| State::Rest);
    assert_eq!(rest.classes(), 2, "face rims and wires");
    let edges = |b: &Batches| b.wires.iter().filter(|w| w.is_seen_through()).copied().collect::<Vec<_>>();
    let quiet = edges(&rest);
    assert_eq!(quiet.len(), 12, "the box's twelve edges");
    assert!(quiet.iter().all(|w| w.width() == REST_WIDTH && w.color[3] < REST_LINE));
    assert!(quiet.iter().any(|w| w.a[2] != w.b[2]), "uprights at rest too");
    assert!(rest.wires.len() > 12, "and the hatch");
    assert!(!rest.wires.iter().any(is_fringe));
    assert!(rest.fills.iter().all(|v| v.alpha <= look::ZONE_FACE_MAX && v.color == look::KILL));
    assert_eq!(rest.draws(false), 3, "the hidden dashes take one more draw");
    for focused in [State::Hover, State::Selected] {
        let detail = pack(&one, &Palette::default(), None, |_| focused);
        let lit = edges(&detail);
        assert_eq!(lit.len(), 12);
        assert!(lit.iter().all(|w| w.width() == HOVER_WIDTH && w.color[3] > quiet[0].color[3]));
        assert_eq!(detail.wires.iter().filter(|w| is_fringe(w)).count(), 12, "a fringe under each edge");
        assert!(detail.fills.iter().all(|v| v.alpha <= look::ZONE_FACE_MAX), "faces stay faint");
        let white = lit.iter().all(|w| w.color == [1.0, 1.0, 1.0, 1.0]);
        assert_eq!(white, focused == State::Selected, "{focused:?}");
    }
    // Filtered in: firmer edges than at rest.
    let filtered = pack(&one, &Palette::default(), None, |_| State::Filtered);
    assert!(edges(&filtered).iter().all(|w| w.width() == MARKED_WIDTH && w.color[3] > quiet[0].color[3]));
    layers.set(LayerId::Volume(VolumeKind::Kill), false);
    let one = index(all.clone(), &[], &layers);
    assert_eq!(one.len(), 1);
    assert_eq!(one[0].layer(), LayerId::Volume(VolumeKind::Trigger));
    layers.set(LayerId::Volume(VolumeKind::Trigger), false);
    assert!(index(all, &[], &layers).is_empty());
}

/// An unread flag stays unclassified. Studio draws it as one team pennant
/// until the pointer or selection calls for its generic flag and pips.
#[test]
fn an_unknown_flag_keeps_its_glyph() {
    let m = marker(BlockKind::NetgameFlags, 0, [1.0, 2.0, 3.0]);
    assert!(flags(&[m], &[(99, 0)]).is_empty());
    let index = [Annotation::fallback(m, Some(1))];
    let mut palette = Palette::default();
    palette.teams[1] = [0.2, 0.6, 0.4];
    let rest = pack(&index, &palette, None, |_| State::Rest);
    assert_eq!(rest.glyphs.len(), 3, "one pennant triangle");
    assert!(rest.fills.is_empty() && rest.wires.is_empty());
    assert!(rest.glyphs.iter().all(|v| v.color == palette.teams[1] && v.alpha == 1.0));
    let hover = pack(&index, &palette, None, |_| State::Hover);
    assert!(hover.glyphs.len() > rest.glyphs.len());
    let selected = pack(&index, &palette, None, |_| State::Selected);
    assert!(selected.glyphs.iter().all(|v| v.color == marker_view::SELECTED));
}

#[test]
fn an_unmodelled_object_has_one_small_wire_box_at_rest() {
    let mut m = marker(BlockKind::Machines, 0, [0.0; 3]);
    m.scale = 5.0;
    let index = [Annotation::fallback(m, None)];
    let rest = pack(&index, &Palette::default(), None, |_| State::Rest);
    assert_eq!(rest.wires.len(), 12, "one edge per side of the location marker");
    assert!(rest.wires.iter().all(|w| w.width() == REST_WIDTH && (length(w) - 0.2).abs() < 1e-5));
    assert!(rest.fills.is_empty() && rest.glyphs.is_empty());
    let hover = pack(&index, &Palette::default(), None, |_| State::Hover);
    assert_eq!(hover.glyphs.len(), 8 * 3, "the generic facing diamond");
}

/// A model's small muted box expands to its full placed extent on focus.
/// Hover uses its family colour and selection uses white.
#[test]
fn model_bounds_rest_small_and_muted_and_grow_on_hover() {
    let mut m = marker(BlockKind::Vehicles, 4, [10.0, 0.0, 0.0]);
    m.scale = 2.0;
    let local = Bounds {
        min: [-1.0, -1.0, 0.0],
        max: [1.0, 1.0, 3.0],
    };
    let index = index(Vec::new(), &[(m, local)], &Layers::default());
    assert_eq!(index.len(), 1);
    assert_eq!(index[0].family, Family::Vehicle);
    assert_eq!(index[0].target, Target::Placement(BlockKind::Vehicles, 4));

    let rest = pack(&index, &Palette::default(), None, |_| State::Rest);
    assert_eq!(rest.classes(), 1, "wires only");
    assert_eq!(rest.wires.len(), 12, "one complete thin box");
    for w in &rest.wires {
        assert_eq!(w.width(), REST_WIDTH);
        assert_eq!(&w.color[..3], &BOUNDS_REST);
        assert_eq!(w.color[3], BOUNDS_REST_ALPHA);
        // The full-size placed edges are 4 (x and y) or 6 (z).
        let l = length(w);
        assert!((l - 4.0 * BOUNDS_REST_SCALE).abs() < 1e-4 || (l - 6.0 * BOUNDS_REST_SCALE).abs() < 1e-4, "{l}");
        for p in [w.a, w.b] {
            assert!(((p[0] - 10.0).abs() - 2.0 * BOUNDS_REST_SCALE).abs() < 1e-4);
            assert!(((p[2] - 3.0).abs() - 3.0 * BOUNDS_REST_SCALE).abs() < 1e-4);
        }
    }
    // Hover: the full extent's corner brackets, lifted family colour.
    let hover = pack(&index, &Palette::default(), None, |_| State::Hover);
    assert_eq!(hover.wires.len(), 48, "24 bracket strokes and their fringes");
    let edges: Vec<&Wire> = hover.wires.iter().filter(|w| !is_fringe(w)).collect();
    assert_eq!(edges.len(), 24);
    assert!(edges.iter().all(|w| w.width() == MARKED_WIDTH));
    assert!(edges.iter().all(|w| w.color[..3] == lift(Family::Vehicle.colour(), HOVER_LIFT)));
    let longest = edges.iter().map(|w| length(w)).fold(0.0, f32::max);
    assert!((longest - 6.0 * BRACKET).abs() < 1e-4, "a share of the scaled edge: {longest}");
    // Every stroke starts on a corner of the full, scaled box.
    for w in &edges {
        let on_corner = |p: [f32; 4]| ((p[0] - 8.0).abs() < 1e-4 || (p[0] - 12.0).abs() < 1e-4)
            && (p[2].abs() < 1e-4 || (p[2] - 6.0).abs() < 1e-4);
        assert!(on_corner(w.a), "{:?}", w.a);
    }
    // Selected: white brackets, wider, over a hairline of the whole box.
    let selected = pack_selection(&index, &Palette::default(), None, &[(BlockKind::Vehicles, 4)], None, None);
    assert!(selected.wires.iter().filter(|w| !is_fringe(w)).all(|w| w.color[..3] == marker_view::SELECTED));
    assert_eq!(selected.wires.iter().filter(|w| is_fringe(w)).count(), 24);
    let hairline: Vec<&Wire> = selected.wires.iter().filter(|w| w.width() == REST_WIDTH).collect();
    assert_eq!(hairline.len(), 12, "the whole box, once");
    assert!(hairline.iter().all(|w| w.color[3] == SELECTED_OUTLINE_ALPHA));
    assert_eq!(selected.wires.iter().filter(|w| w.width() == HOVER_WIDTH).count(), 24);

    // The Art preset draws no annotations: its boxes go with the markers.
    let mut art = Layers::default();
    art.apply(Preset::Art);
    assert!(index_of_art(&[(m, local)], &art).is_empty());
    // An empty or broken box is left out.
    let broken = Bounds {
        min: [f32::NAN, 0.0, 0.0],
        max: [1.0; 3],
    };
    assert!(super::index(Vec::new(), &[(m, Bounds::EMPTY), (m, broken)], &Layers::default()).is_empty());
}

fn index_of_art(bounds: &[(Marker, Bounds)], layers: &Layers) -> Vec<Annotation> {
    super::index(Vec::new(), bounds, layers)
}

/// The classes and the draws they take: one per nonempty class, two with
/// x-ray.
#[test]
fn batch_classes_count_the_draws() {
    let v = Vertex {
        position: [0.0; 3],
        normal: [0.0, 0.0, 1.0],
        color: [1.0; 3],
        alpha: 0.5,
        center: [0.0; 3],
    };
    let mut b = Batches::default();
    assert_eq!((b.classes(), b.draws(false), b.draws(true)), (0, 0, 0));
    b.fills = vec![v; 3];
    assert_eq!((b.classes(), b.draws(true)), (1, 2));
    b.wires.push(Wire::new([0.0; 3], [1.0; 3], [1.0; 3], 1.0, 1.0));
    assert_eq!((b.classes(), b.draws(false)), (2, 2));
    b.glyphs = vec![v; 3];
    assert_eq!((b.classes(), b.draws(false), b.draws(true)), (3, 3, 6));
}

/// The 2,000-row baseline: index and pack time for 2,000 model boxes
/// and flags. Run with `--ignored --nocapture` and record the numbers in
/// a dated Studio note (docs/apps/studio/view-gameplay-objects.md,
/// "Staying light over the render").
#[test]
#[ignore = "a measurement, not a check"]
fn two_thousand_rows_baseline() {
    let n = 2000usize;
    let local = Bounds {
        min: [-0.5; 3],
        max: [0.5; 3],
    };
    let models: Vec<(Marker, Bounds)> = (0..n / 2)
        .map(|i| (marker(BlockKind::Scenery, i, [(i % 40) as f32 * 3.0, (i / 40) as f32 * 3.0, 0.0]), local))
        .collect();
    let flag_rows: Vec<Marker> = (0..n / 2)
        .map(|i| marker(BlockKind::NetgameFlags, i, [(i % 40) as f32 * 3.0, (i / 40) as f32 * 3.0, 1.0]))
        .collect();
    let fields = vec![(4, 0); n / 2];
    let eye = Some([60.0, 40.0, 30.0]);
    let mut times = Vec::new();
    let mut batches = Batches::default();
    for _ in 0..20 {
        let t = std::time::Instant::now();
        let index = index(flags(&flag_rows, &fields), &models, &Layers::default());
        let hover = Some(Target::Placement(BlockKind::Scenery, 7));
        batches = pack_selection(&index, &Palette::default(), eye, &[], None, hover);
        times.push(t.elapsed().as_secs_f64() * 1e3);
    }
    times.sort_by(f64::total_cmp);
    let bytes = std::mem::size_of_val(batches.fills.as_slice())
        + std::mem::size_of_val(batches.wires.as_slice())
        + std::mem::size_of_val(batches.glyphs.as_slice());
    eprintln!(
        "2000 rows: index+pack p50 {:.2} ms p95 {:.2} ms; {} fill vertices, {} wires, {} glyph vertices, {bytes} bytes",
        times[times.len() / 2],
        times[times.len() * 95 / 100],
        batches.fills.len(),
        batches.wires.len(),
        batches.glyphs.len(),
    );
}

/// GO2: the hovered box's colour is the shared set's (decision 4), the
/// one Forge's markers take.
#[test]
fn family_colours_are_the_shared_sets() {
    use crate::marker_view::game_markers::look;
    assert_eq!(Family::Vehicle.colour(), look::VEHICLE);
    assert_eq!(Family::Danger.colour(), look::KILL);
    assert_eq!(family_of_layer(LayerId::Volume(VolumeKind::Kill)), Family::Danger);
    assert_eq!(family_of_block(BlockKind::Machines), Family::Device);
    for f in [Family::Item, Family::Vehicle, Family::Device, Family::Trigger, Family::Danger, Family::Sound] {
        assert!(look::set::ALL.contains(&f.colour()), "{f:?}");
    }
}

/// The resting arrow and its facing tick carry the map's team colour.
#[test]
fn a_resting_spawn_is_one_solid_arrow_and_a_facing_tick() {
    let m = [marker(BlockKind::StartingLocations, 0, [0.0; 3])];
    let spawn = placed(
        &m,
        |_| Gameplay {
            team: Some(1),
            ..Gameplay::default()
        },
        |_| Item::Weapon,
        |_| false,
        None,
    );
    let index = index(spawn, &[], &Layers::default());
    assert_eq!(index.len(), 1);
    let mut palette = Palette::default();
    palette.teams[1] = [0.25, 0.55, 0.85];
    let rest = pack(&index, &palette, None, |_| State::Rest);
    assert_eq!(rest.classes(), 2, "only the arrow and its facing tick");
    assert!(rest.fills.is_empty());
    assert_eq!(rest.wires.len(), 1);
    assert_eq!(rest.glyphs.len(), 3, "one triangle");
    let tick = &rest.wires[0];
    assert_eq!(tick.width(), REST_WIDTH);
    assert_eq!(tick.color[..3], palette.teams[1]);
    assert!(rest.glyphs.iter().all(|v| v.color == palette.teams[1] && v.alpha == 1.0));
    assert!(rest.glyphs.iter().all(|v| v.position[2] == tick.a[2] && v.position[2] == tick.b[2]));
    for (state, alpha) in [(State::Hover, GLYPH_HOVER), (State::Selected, GLYPH_SELECTED)] {
        let detail = pack(&index, &palette, None, |_| state);
        assert_eq!(detail.classes(), 3, "the filled disc, wires and team pips return");
        assert!(detail.glyphs.len() > rest.glyphs.len());
        assert!(detail.glyphs.iter().all(|v| v.alpha == alpha));
    }
}

/// A modelled spawner uses its pad at rest. Its bounds join it only
/// when focused and the placement markers layer is visible.
#[test]
fn a_modelled_pad_and_its_box_share_one_placement() {
    let m = marker(BlockKind::NetgameEquipment, 4, [0.0; 3]);
    let pads = placed(&[m], |_| Gameplay::default(), |_| Item::Weapon, |_| true, None);
    let local = Bounds { min: [-0.5; 3], max: [0.5; 3] };
    let mut layers = Layers::default();
    let pad = index(pads.clone(), &[], &layers);
    let modelled = index(pads.clone(), &[(m, local)], &layers);
    assert_eq!(modelled.len(), 1);
    let pack_in = |annotations: &[Annotation], s| pack(annotations, &Palette::default(), None, |_| s);
    assert_eq!(pack_in(&modelled, State::Rest), pack_in(&pad, State::Rest));
    for s in [State::Hover, State::Selected] {
        // Bracket strokes and fringes; selection adds the box's hairline.
        let extra = if s == State::Selected { 60 } else { 48 };
        assert_eq!(pack_in(&modelled, s).wires.len(), pack_in(&pad, s).wires.len() + extra);
    }
    layers.set(LayerId::Markers, false);
    // Hide the placement marker and its box together. The spawner's scene
    // model remains under its placement layer in Art.
    assert!(index(pads, &[(m, local)], &layers).is_empty());
    assert!(layers.scene_placement(m.block));
}

/// Three corners of hill 1, on team 1's flags.
fn hill_index() -> Vec<Annotation> {
    let corners = [
        marker(BlockKind::NetgameFlags, 0, [0.0, 0.0, 1.0]),
        marker(BlockKind::NetgameFlags, 1, [6.0, 0.0, 1.0]),
        marker(BlockKind::NetgameFlags, 2, [2.0, 5.0, 1.0]),
    ];
    index(flags(&corners, &[(11, 1); 3]), &[], &Layers::default())
}

/// A simple hill has one look a state (docs/apps/studio/view-gameplay-objects.md,
/// "Area states") and no strip, in the neutral colour although its flags are team 1's:
/// a hill belongs to whoever holds it.
#[test]
fn a_simple_hill_has_one_look_a_state() {
    let index = hill_index();
    assert_eq!(index.len(), 1);
    let palette = Palette::default();
    let look = |s: State| {
        let out = pack_dressed(&index, &palette, SIMPLE, None, |_| s);
        assert!(out.hill.is_empty(), "{s:?}");
        out
    };
    let [r, g, b] = palette.neutral;
    // Rest: three quiet hairlines, no faces.
    let rest = look(State::Rest);
    assert_eq!(rest.wires.len(), 3);
    assert!(rest.wires.iter().all(|w| w.color == [r, g, b, look::AREA_REST_EDGE] && w.width() == REST_WIDTH));
    assert!(rest.fills.is_empty() && rest.glyphs.is_empty());
    // Filtered in: a firm outline and the narrow band, two faces an edge.
    let filtered = look(State::Filtered);
    assert_eq!(filtered.wires.len(), 3);
    assert!(filtered.wires.iter().all(|w| w.color == [r, g, b, look::AREA_FIRM_EDGE] && w.width() == MARKED_WIDTH));
    assert_eq!(filtered.fills.len(), 3 * 2 * 3);
    assert!(filtered.fills.iter().all(|v| v.color == palette.neutral && v.alpha <= look::AREA_BAND_FILTERED[1]));
    assert!(filtered.glyphs.is_empty() && !filtered.wires.iter().any(is_fringe));
    // Active: the game's live area, its wall over the active floor.
    let active = look(State::Active);
    assert!(active.wires.iter().any(|w| w.a[2] != w.b[2]), "the wall's posts");
    assert!(active.wires.len() > filtered.wires.len() && active.fills.len() > filtered.fills.len());
    assert!(active.wires.iter().all(|w| w.width() == MARKED_WIDTH && w.color[..3] == palette.neutral));
    assert!(!active.wires.iter().any(is_fringe));
    // Hover: the edit form, with its stake, plate and fringes.
    let hover = look(State::Hover);
    assert!(hover.wires.iter().any(is_fringe) && hover.wires.len() > active.wires.len());
}

/// As in the game a hill draws Halo 2's own strip in every state, in the
/// game's grey for a hill nobody holds, for the viewport to draw with the map's hill look;
/// at rest it stands on lit ground inside an edge.
#[test]
fn a_hill_as_in_the_game_is_its_strip_its_glow_and_its_edge() {
    let index = hill_index();
    let palette = Palette::default();
    let [r, g, b_] = look::HILL_UNHELD;
    for s in [State::Rest, State::Filtered, State::Hover, State::Selected, State::Active] {
        let b = pack(&index, &palette, None, |_| s);
        // Three corners: four columns, six faces.
        assert_eq!(b.hill.len(), 3 * 6, "{s:?}");
        assert!(b.hill.iter().all(|v| v.colour == [r, g, b_, 1.0]), "{s:?}");
    }
    let rest = pack(&index, &palette, None, |_| State::Rest);
    assert_eq!(rest.wires.len(), 3, "the edge");
    assert_eq!(rest.fills.len(), 3 * 4 * 3, "the glow inside and outside it");
    assert!(rest.wires.iter().all(|w| w.color[3] == look::BOUNDARY_EDGE[0] && w.width() == REST_WIDTH));
    assert!(rest.wires.iter().all(|w| w.color[..3] == palette.neutral));
    assert!(rest.fills.iter().all(|v| v.color == look::HILL_UNHELD && v.alpha <= look::BOUNDARY_GLOW[0][1]));
    assert!(rest.glyphs.is_empty());
}

/// Pointed at, an area keeps its material in its own colour inside a thin
/// outline, with no face over the strip and no sign; selected, the outline
/// is white and the plate, post and corners come with the heights the area
/// reaches.
#[test]
fn a_focused_area_keeps_its_material_under_a_thin_outline() {
    let index = hill_index();
    let palette = Palette::default();
    let lit = |b: &Batches| b.wires.iter().filter(|w| !is_fringe(w)).copied().collect::<Vec<_>>();
    let hover = pack(&index, &palette, None, |_| State::Hover);
    assert_eq!(hover.hill.len(), 3 * 6);
    assert_eq!(hover.fills.len(), 3 * 4 * 3, "the ground glow alone");
    assert!(hover.fills.iter().all(|v| v.color == look::HILL_UNHELD && v.position[2] < 1.0 + 0.1));
    assert!(hover.glyphs.is_empty(), "no plate or corner while only pointed at");
    let outline = lit(&hover);
    assert_eq!(outline.len(), 6, "the foot and the strip's top");
    assert!(outline.iter().all(|w| w.width() == MARKED_WIDTH && w.color[..3] == lift(palette.neutral, HOVER_LIFT)));
    assert_eq!(hover.wires.len() - outline.len(), 3, "a fringe under the foot alone");
    assert!(hover.wires[..3].iter().all(is_fringe));

    let selected = pack(&index, &palette, None, |_| State::Selected);
    assert_eq!(selected.hill, hover.hill, "the material does not turn white");
    assert!(selected.fills.len() >= hover.fills.len() && selected.fills[..hover.fills.len()] == hover.fills[..]);
    let white = lit(&selected);
    assert!(white.iter().all(|w| w.color[..3] == marker_view::SELECTED));
    assert_eq!(white.iter().filter(|w| w.width() == MARKED_WIDTH).count(), 6);
    assert_eq!(white.iter().filter(|w| w.width() == REST_WIDTH).count(), 6, "the hill's lowest and highest");
    assert!(white.iter().any(|w| w.width() == HOVER_WIDTH && w.a[2] != w.b[2]), "the plate's post");
}

/// A teleporter keeps its arrow in every state, and a simple view its old
/// edit form.
#[test]
fn a_focused_teleporter_keeps_its_arrow() {
    let m = [marker(BlockKind::NetgameFlags, 0, [0.0; 3])];
    let index = index(flags(&m, &[(7, 0)]), &[], &Layers::default());
    let palette = Palette::default();
    for s in [State::Rest, State::Hover] {
        let b = pack(&index, &palette, None, |_| s);
        assert_eq!(b.glyphs.len(), 3, "{s:?}");
        assert!(!b.hill.is_empty(), "{s:?}");
    }
    let simple = pack_dressed(&index, &palette, SIMPLE, None, |_| State::Hover);
    assert!(simple.hill.is_empty() && simple.wires.iter().any(is_fringe));
}

/// A view that cannot draw the strips (a map with no hill shader) stands an
/// upright glow in their place, never the simple outline alone.
#[test]
fn a_view_with_no_strips_stands_a_glow_in_their_place() {
    let index = hill_index();
    let palette = Palette::default();
    for s in [State::Rest, State::Filtered, State::Hover, State::Selected, State::Active] {
        let b = pack_dressed(&index, &palette, NO_STRIPS, None, |_| s);
        assert!(b.hill.is_empty(), "{s:?}");
        let top = b.fills.iter().map(|v| v.position[2]).fold(f32::NEG_INFINITY, f32::max);
        assert!(top >= 1.0 + 0.8 - 1e-4, "{s:?}: {top}");
    }
}

/// Every area kind draws a strip as in the game: in the game's colour where
/// it has one (a goal white, an unheld hill grey), else its team's where a
/// team owns it. Its edge is always its own, and a flag that only sizes a
/// goal draws none.
#[test]
fn every_area_flag_draws_a_strip_in_its_colour() {
    let at = |i: usize| marker(BlockKind::NetgameFlags, i, [20.0 * i as f32, 0.0, 0.0]);
    let types = [1, 3, 6, 7, 8, 10, 11];
    let markers: Vec<_> = (0..types.len()).map(at).collect();
    let fields: Vec<_> = types.iter().map(|&t| (t, 0)).collect();
    let index = index(flags(&markers, &fields), &[], &Layers::default());
    assert_eq!(index.len(), types.len());
    let palette = Palette::default();
    for (a, ty) in index.iter().zip(types) {
        let b = pack(std::slice::from_ref(a), &palette, None, |_| State::Rest);
        assert!(!b.hill.is_empty() && !b.fills.is_empty() && !b.wires.is_empty(), "type {ty}");
        let mark = if matches!(ty, 6 | 10 | 11) { palette.neutral } else { palette.teams[1] };
        let strip = match ty {
            3 => look::GOAL_RING,
            11 => look::HILL_UNHELD,
            _ => mark,
        };
        assert!(b.hill.iter().all(|v| v.colour[..3] == strip[..]), "type {ty}");
        assert!(b.fills.iter().all(|v| v.color == strip), "type {ty}");
        assert!(b.wires.iter().all(|w| w.color[..3] == mark[..]), "type {ty}");
    }
    let near = [marker(BlockKind::NetgameFlags, 0, [0.0; 3]), marker(BlockKind::NetgameFlags, 1, [2.0, 0.0, 0.0])];
    let goal = super::index(flags(&near, &[(3, 0), (3, 1)]), &[], &Layers::default());
    let size = pack(&goal[1..], &palette, None, |_| State::Rest);
    assert!(size.hill.is_empty() && !size.glyphs.is_empty(), "a size flag stays a pennant");
}

/// A spawn zone is its own target, drawn on the spawn points' layer and
/// never selected.
#[test]
fn a_spawn_zone_hovers_and_is_never_selected() {
    use crate::marker_view::placed_zones;
    let bytes = crate::fixture::fixture_with_spawn_zones();
    let mut map = map::Map::from_reader(std::io::Cursor::new(bytes)).unwrap();
    let scenario = crate::Scenario::read(&mut map).unwrap();
    let zones = placed_zones(&scenario.spawn_zones().zones);
    let index = index(zones.clone(), &[], &Layers::default());
    assert_eq!(index.len(), 3);
    assert_eq!(index[1].target, Target::SpawnZone(1));
    assert!(index[1].covers(Target::SpawnZone(1)) && !index[1].covers(Target::SpawnZone(0)));
    assert_eq!(selection_state(&index[1], &[], None, Some(Target::SpawnZone(1))), State::Hover);
    let rest = pack(&index[..1], &Palette::default(), None, |_| State::Rest);
    assert_eq!(rest.wires.len(), 64, "the outer radius and the inner one");
    let mut layers = Layers::default();
    layers.set(LayerId::SpawnPoints, false);
    assert!(super::index(zones, &[], &layers).is_empty());
}

/// A team's base keeps its team's colour in every state.
#[test]
fn a_flag_return_keeps_its_teams_colour() {
    let m = [marker(BlockKind::NetgameFlags, 0, [0.0; 3])];
    let mut returns = flags(&m, &[(1, 0)]);
    returns[0].marker.kind = returns[0].marker.kind.clone().with_area(crate::marker_view::game_markers::Area::radius(2.0));
    returns[0].area_from = Some("document");
    let index = index(returns, &[], &Layers::default());
    let palette = Palette::default();
    let team = palette.teams[1];
    for state in [State::Rest, State::Filtered, State::Active] {
        let got = pack(&index, &palette, None, |_| state);
        assert!(!got.wires.is_empty(), "{state:?}");
        assert!(got.wires.iter().all(|w| w.color[..3] == team), "{state:?}");
    }
}

/// The marks put a resting row filtered in or active; hover and
/// selection win over both, and active over filtered.
#[test]
fn marks_draw_a_row_filtered_or_active_under_hover_and_selection() {
    let index = hill_index();
    let a = &index[0];
    let mut marks = Marks::default();
    assert_eq!(marks.state(a, State::Rest), State::Rest);
    // Any corner names the hill.
    marks.filtered.insert(Target::Placement(BlockKind::NetgameFlags, 2));
    assert_eq!(marks.state(a, State::Rest), State::Filtered);
    marks.active.insert(a.target);
    assert_eq!(marks.state(a, State::Rest), State::Active);
    assert_eq!(marks.state(a, State::Hover), State::Hover);
    assert_eq!(marks.state(a, State::Selected), State::Selected);
}

/// A filtered-in point keeps its rest shape, its wires full and firmer;
/// only an area goes live.
#[test]
fn a_filtered_spawn_is_its_rest_glyph_drawn_firm() {
    let m = [marker(BlockKind::StartingLocations, 0, [0.0; 3])];
    let spawn = placed(&m, |_| Gameplay::default(), |_| Item::Weapon, |_| false, None);
    let index = index(spawn, &[], &Layers::default());
    let palette = Palette::default();
    let rest = pack(&index, &palette, None, |_| State::Rest);
    let filtered = pack(&index, &palette, None, |_| State::Filtered);
    assert_eq!(filtered.glyphs, rest.glyphs);
    assert_eq!(filtered.wires.len(), rest.wires.len());
    assert!(filtered.wires.iter().all(|w| w.color[3] == 1.0 && w.width() == MARKED_WIDTH));
    assert_eq!(pack(&index, &palette, None, |_| State::Active), rest);
}

mod density {
    use super::*;
    use crate::geometry::{Camera, Ortho};

    const SIZE: [u32; 2] = [100, 100];

    fn camera(distance: f32) -> Camera {
        Camera {
            yaw: 0.0,
            pitch: 0.0,
            distance,
            ..Camera::default()
        }
    }

    fn rest(annotations: &[Annotation], cam: &Camera) -> Projected {
        pack_projected(annotations, &Palette::default(), cam, SIZE, &[], None, None)
    }

    fn flag(index: usize, y: f32, team: u8) -> Annotation {
        Annotation::fallback(
            marker(BlockKind::NetgameFlags, index, [0.0, y, 0.0]),
            Some(team),
        )
    }

    #[test]
    fn boundaries_crossfade_and_keep_a_three_pixel_dot() {
        let a = [flag(0, 0.0, 1)];
        for (d, tier, near, glyph, dot) in [
            (18.0, 0, 1.0, 1.0, 0.0),
            (21.0, 0, 0.5, 1.0, 0.0),
            (24.0, 1, 0.0, 1.0, 0.0),
            (42.0, 1, 0.0, 1.0, 0.0),
            (45.0, 1, 0.0, 0.5, 0.5),
            (48.0, 2, 0.0, 0.0, 1.0),
            (120.0, 2, 0.0, 0.0, 1.0),
        ] {
            let cam = camera(d);
            let f = rest(&a, &cam);
            assert_eq!(f.counts, std::array::from_fn(|i| usize::from(i == tier)));
            assert_eq!(f.near_alpha(a[0].target), near);
            assert_eq!(f.glyph_visible(a[0].target), tier != 2);
            // The compact flag is one triangle, the dot two.
            let glyphs = &f.batches.glyphs;
            let n = if glyph > 0.0 { 3 } else { 0 };
            assert!(glyphs[..n].iter().all(|v| v.alpha == glyph));
            assert_eq!(glyphs.len() - n, if dot > 0.0 { 6 } else { 0 });
            if dot > 0.0 {
                let mut min = f32::INFINITY;
                let mut max = f32::NEG_INFINITY;
                for v in &glyphs[n..] {
                    assert_eq!(v.alpha, dot);
                    let x = cam.project(v.position, 1.0).unwrap()[0] * SIZE[0] as f32;
                    min = min.min(x);
                    max = max.max(x);
                }
                assert!((max - min - 3.0).abs() < 0.001);
                assert_eq!(f.dot_at([50.0; 2]), Some(a[0].target));
            }
        }
    }

    /// An area as in the game keeps its whole look past the dot tier while
    /// it is wide enough on screen, firmer the farther it is, and turns into
    /// a dot under a few pixels; a simple one is a dot at the tier's edge.
    #[test]
    fn a_wide_area_reads_from_far_away() {
        let hill = hill_index();
        let palette = Palette::default();
        let at = |distance: f32, dress: AreaDress| {
            let cam = Camera { target: [2.0, 1.0, 1.0], pitch: 0.6, ..camera(distance) };
            let mut f = rest(&[], &cam);
            f.dress = dress;
            f.repack(&hill, &palette, &cam, [1000, 1000], &[], None, None);
            let place = cam.project(hill[0].anchor(), 1.0).unwrap().map(|c| c * 1000.0);
            (f, place)
        };
        let (near, _) = at(20.0, AreaDress::default());
        assert_eq!((near.batches.wires.len(), near.batches.hill.len()), (3, 18));
        assert!(near.batches.wires.iter().all(|w| w.width() == REST_WIDTH));
        let (far, place) = at(90.0, AreaDress::default());
        assert_eq!(far.counts, [0, 0, 1]);
        assert_eq!((far.batches.wires.len(), far.batches.hill.len()), (3, 18));
        assert!(far.batches.glyphs.is_empty(), "no dot over it");
        assert!(far.batches.wires.iter().all(|w| {
            w.width() == FAR_EDGE_WIDTH && w.color[3] > near.batches.wires[0].color[3]
        }));
        assert_eq!(far.clusters.len(), 0);
        assert_eq!(far.dot_at(place), Some(hill[0].target), "its place still takes a click");
        let (speck, _) = at(900.0, AreaDress::default());
        assert!(speck.batches.wires.is_empty() && !speck.batches.glyphs.is_empty());
        let (simple, _) = at(90.0, SIMPLE);
        assert!(simple.batches.wires.is_empty() && !simple.batches.glyphs.is_empty());
    }

    /// What is kept under the pointer without being drawn has its glyph for
    /// picking where a drawn one would, and no dot, count or shape.
    #[test]
    fn kept_targets_are_picked_and_never_drawn() {
        let a = [flag(0, 0.0, 1), flag(1, 0.5, 1)];
        for (distance, near) in [(18.0, true), (42.0, true), (48.0, false)] {
            let cam = camera(distance);
            let mut f = rest(&a[..1], &cam);
            let drawn = f.clone();
            f.keep_targets(&a, &cam, SIZE);
            assert_eq!(f.glyph_visible(a[1].target), near, "{distance}");
            assert_eq!(f.near_alpha(a[0].target), drawn.near_alpha(a[0].target));
            assert_eq!(f.near_alpha(a[1].target), 0.0);
            assert_eq!((f.counts, f.clusters.len()), (drawn.counts, 0));
            assert_eq!(f.batches.glyphs.len(), drawn.batches.glyphs.len());
        }
    }

    #[test]
    fn clusters_split_at_forty_pixels_by_kind_and_team() {
        let mut cam = camera(100.0);
        cam.ortho = Some(Ortho {
            span: 100.0,
            near: 0.01,
            far: 200.0,
        });
        // Pixels 39 and 40 straddle a cell edge. The team-0 flag and
        // the machine at pixel 39 must stay separate from the team-1 pair.
        let mut a = [
            flag(4, -11.0, 1),
            flag(1, -12.0, 1),
            flag(2, -10.0, 1),
            flag(3, -11.0, 0),
            Annotation::fallback(marker(BlockKind::Machines, 1, [0.0, -11.0, 0.0]), Some(1)),
            flag(6, 40.0, 0),
            flag(0, 41.0, 0),
        ];
        let f = rest(&a, &cam);
        assert_eq!(f.counts, [0, 0, 7]);
        assert_eq!(f.clusters.len(), 2);
        // Row 0 sorts its cluster first even though its representative
        // (row 6 at pixel 90) comes later in both row and screen order.
        assert_eq!(f.clusters[0].count, 2);
        assert!(
            (f.clusters[0].center[0] - 90.0).abs() < 0.01,
            "row 0's bin first"
        );
        let c = &f.clusters[1];
        assert_eq!(c.count, 2);
        assert!((c.center[0] - 39.0).abs() < 0.01, "nearest representative");
        assert!(c.bounds.min[1] <= -12.0 && c.bounds.max[1] >= -11.0);
        assert!(c.hit(c.center));
        assert!(
            c.hit([c.center[0] + 7.0, c.center[1]]),
            "count also frames members"
        );
        assert!(!c.hit([c.center[0] + 20.0, c.center[1]]));
        assert!(f.contains_cluster_member(a[0].target) && f.contains_cluster_member(a[1].target));
        assert!(!f.contains_cluster_member(a[2].target));
        assert_eq!(
            f.batches.glyphs.len(),
            5 * 6,
            "two counted dots and three singletons"
        );
        assert!(
            !f.batches.wires.is_empty(),
            "the count is in the snapshot geometry"
        );
        a.reverse();
        let reversed = rest(&a, &cam);
        assert!(reversed.clusters.iter().map(|c| c.center)
            .eq(f.clusters.iter().map(|c| c.center)));

        cam.pitch = 1.57;
        cam.ortho.as_mut().unwrap().span = 59.9;
        let coincident = [flag(0, 0.0, 1), flag(1, 0.0, 1)];
        let top = rest(&coincident, &cam);
        assert!(top.clusters.is_empty());
        assert_eq!(top.batches.glyphs.len(), 12);
        assert_eq!(top.dot_at([50.0; 2]), Some(coincident[0].target));
        cam.ortho.as_mut().unwrap().span = 60.0;
        assert_eq!(rest(&coincident, &cam).clusters.len(), 1);
    }

    #[test]
    fn focused_rows_keep_near_detail_and_selection_draws_last() {
        let cam = camera(80.0);
        let a = [flag(2, 0.0, 1), flag(1, 0.5, 1), flag(0, 0.0, 1)];
        let f = pack_projected(
            &a,
            &Palette::default(),
            &cam,
            SIZE,
            &a[0].members,
            None,
            Some(a[1].target),
        );
        assert_eq!(f.counts, [2, 0, 1]);
        assert!(f.clusters.is_empty());
        assert_eq!(f.near_alpha(a[0].target), 1.0);
        assert_eq!(f.near_alpha(a[1].target), 1.0);
        assert!(f.hovered(a[1].target) && f.glyph_visible(a[1].target));
        assert_eq!(f.near_alpha(a[2].target), 0.0);
        assert!(f.batches.glyphs.len() > 18, "two expanded flags and a dot");
        assert_eq!(
            f.batches.glyphs.last().unwrap().color,
            marker_view::SELECTED
        );
        assert_eq!(
            f.dot_at([50.0; 2]),
            Some(a[2].target),
            "equal hits resolve by row"
        );
        let hovered = pack_projected(
            &a[..1],
            &Palette::default(),
            &cam,
            SIZE,
            &[],
            None,
            Some(a[0].target),
        );
        assert_eq!(
            hovered.dot_at([50.0; 2]),
            Some(a[0].target),
            "stable hit after expanding"
        );
    }

    #[test]
    fn repacking_reuses_storage_and_drops_stale_hits() {
        let a = [flag(0, 0.0, 1), flag(1, 0.0, 1)];
        let cam = camera(50.0);
        let mut f = rest(&a, &cam);
        let capacity = f.batches.glyphs.capacity();
        assert!(capacity > 0 && f.contains_cluster_member(a[0].target));
        f.repack(&a[..1], &Palette::default(), &cam, SIZE, &[], None, None);
        assert!(f.clusters.is_empty());
        assert!(!f.contains_cluster_member(a[0].target));
        assert_eq!(f.dot_at([50.0; 2]), Some(a[0].target));
        f.repack(&[], &Palette::default(), &cam, SIZE, &[], None, None);
        assert_eq!(f.batches.classes(), 0);
        assert_eq!(f.batches.glyphs.capacity(), capacity);
        assert!(f.dot_at([50.0; 2]).is_none());
        assert_eq!(f.counts, [0; 3]);
    }

    #[test]
    fn culling_preserves_the_floor_of_an_enclosing_volume() {
        let volumes = Volumes {
            triggers: vec![TriggerVolume {
                parent: None,
                name: None,
                name_id: 0,
                frame: Frame {
                    origin: [-2.0, -100.0, -1.0],
                    forward: [1.0, 0.0, 0.0],
                    up: [0.0, 0.0, 1.0],
                    size: [10.0, 400.0, 4.0],
                },
            }],
            kills: Vec::new(),
            switches: Vec::new(),
            error: None,
        };
        let mut layers = Layers::default();
        layers.set(LayerId::Volume(VolumeKind::Trigger), true);
        let mut a = index(
            placed(
                &[],
                |_| Gameplay::default(),
                |_| Item::Weapon,
                |_| false,
                Some(&volumes),
            ),
            &[],
            &layers,
        );
        // Eye at x=5 inside the trigger, looking along -x. Its centre sits
        // outside the picture. Two glyphs, one behind and one offscreen.
        a.push(Annotation::fallback(
            marker(BlockKind::Machines, 0, [10.0, 0.0, 0.0]),
            None,
        ));
        a.push(flag(0, -300.0, 1));
        let f = rest(&a, &camera(5.0));
        assert_eq!(f.counts, [1, 0, 0]);
        assert_eq!(f.batches.wires.len(), 12, "the zone's edges; a trigger has no hatch");
        assert_eq!(f.near_alpha(Target::Volume(0)), 1.0);
    }
}

/// Each corner of a box gets three strokes along its edges, each the
/// bracket share of its edge, and the share never passes half an edge.
#[test]
fn brackets_mark_each_corner_along_its_three_edges() {
    let m = marker(BlockKind::Scenery, 0, [0.0; 3]);
    let local = Bounds { min: [0.0; 3], max: [2.0, 4.0, 8.0] };
    let c = box_corners(&m, &local);
    let strokes = bracket_edges(&c, 0.25);
    assert_eq!(strokes.len(), 24);
    for corner in c {
        let from: Vec<_> = strokes.iter().filter(|(a, _)| *a == corner).collect();
        assert_eq!(from.len(), 3, "three strokes leave {corner:?}");
        let mut lengths: Vec<f32> = from.iter().map(|(a, b)| { let d = sub(*b, *a); crate::geometry::dot(d, d).sqrt() }).collect();
        lengths.sort_by(f32::total_cmp);
        assert!(lengths.iter().zip([0.5, 1.0, 2.0]).all(|(l, want)| (l - want).abs() < 1e-5), "{lengths:?}");
    }
    let capped = bracket_edges(&c, 0.9);
    assert!(capped.iter().all(|(a, b)| {
        let l = { let d = sub(*b, *a); crate::geometry::dot(d, d).sqrt() };
        [1.0, 2.0, 4.0].iter().any(|h| (l - h).abs() < 1e-5)
    }), "at most half an edge");
}
