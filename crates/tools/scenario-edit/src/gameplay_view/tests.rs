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
    let rest = pack(&index, &Palette::default(), None, |_| State::Rest);
    assert!(!rest.wires.is_empty());
    assert!(rest.wires.iter().all(|w| w.width() == REST_WIDTH && w.color[3] <= REST_LINE));
    assert!(rest.fills.iter().all(|v| v.alpha <= REST_FILL));
    let hover = Some(Target::Placement(BlockKind::NetgameFlags, 2));
    let hovered = pack_selection(&index, &Palette::default(), None, &[], None, hover);
    let (fringes, outline): (Vec<Wire>, Vec<Wire>) = hovered.wires.iter().partition(|w| is_fringe(w));
    assert_eq!(outline.len(), rest.wires.len(), "the same outline, once");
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
    layers.set(LayerId::Volume(VolumeKind::Kill), false);
    let one = index(all.clone(), &[], &layers);
    assert_eq!(one.len(), 1);
    assert_eq!(one[0].layer(), LayerId::Volume(VolumeKind::Trigger));
    layers.set(LayerId::Volume(VolumeKind::Trigger), false);
    assert!(index(all, &[], &layers).is_empty());
}

/// A flag of a type no marker reads is not in the index: it keeps the
/// generic placement glyph.
#[test]
fn an_unknown_flag_keeps_its_glyph() {
    let m = [marker(BlockKind::NetgameFlags, 0, [1.0, 2.0, 3.0])];
    let placed = flags(&m, &[(99, 0)]);
    assert!(placed.is_empty());
    assert!(index(placed, &[], &Layers::default()).is_empty());
    #[cfg(feature = "native-preview")]
    assert!(!crate::render::glyph_vertices(&m, &[], |_| false).is_empty());
}

/// Decision 1: a model's box is always drawn, as short muted corner
/// ticks; hovered it grows to the whole box in its family colour, and
/// selected the whole box in white. It follows the placement's transform.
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
    assert_eq!(rest.wires.len(), 24, "three ticks at each of eight corners");
    for w in &rest.wires {
        assert_eq!(w.width(), REST_WIDTH);
        assert_eq!(&w.color[..3], &BOUNDS_REST);
        assert_eq!(w.color[3], BOUNDS_REST_ALPHA);
        // A fifth of an edge: 4 (x and y) or 6 (z) units long placed.
        let l = length(w);
        assert!((l - 0.8).abs() < 1e-4 || (l - 1.2).abs() < 1e-4, "{l}");
    }
    let hover = pack(&index, &Palette::default(), None, |_| State::Hover);
    assert_eq!(hover.wires.len(), 24, "twelve edges and their fringes");
    let edges: Vec<&Wire> = hover.wires.iter().filter(|w| !is_fringe(w)).collect();
    assert_eq!(edges.len(), 12);
    assert!(edges.iter().all(|w| w.width() == HOVER_WIDTH));
    assert!(edges.iter().all(|w| w.color[..3] == Family::Vehicle.colour()));
    let longest = edges.iter().map(|w| length(w)).fold(0.0, f32::max);
    assert!((longest - 6.0).abs() < 1e-4, "scaled by the placement: {longest}");
    let xs: Vec<f32> = edges.iter().flat_map(|w| [w.a[0], w.b[0]]).collect();
    assert!(xs.iter().all(|x| (x - 8.0).abs() < 1e-4 || (x - 12.0).abs() < 1e-4), "{xs:?}");
    let selected = pack_selection(&index, &Palette::default(), None, &[(BlockKind::Vehicles, 4)], None, None);
    assert!(selected.wires.iter().filter(|w| !is_fringe(w)).all(|w| w.color[..3] == marker_view::SELECTED));
    assert_eq!(selected.wires.iter().filter(|w| is_fringe(w)).count(), 12);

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

/// The owner's "too big, harsh lines and blocks" (2026-12-07): a resting
/// spawn's glyphs (its chevron and team pips) are soft, not opaque slabs,
/// its fills faint, and it brightens on hover and selection.
#[test]
fn a_resting_spawn_has_soft_glyphs_and_faint_fills() {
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
    let rest = pack(&index, &Palette::default(), None, |_| State::Rest);
    assert!(!rest.glyphs.is_empty(), "the chevron and the pips");
    assert!(rest.glyphs.iter().all(|v| v.alpha == GLYPH_REST));
    assert!(rest.fills.iter().all(|v| v.alpha <= REST_FILL));
    assert!(rest.wires.iter().all(|w| w.width() == REST_WIDTH));
    // A floor glyph faces up and keeps its colour; nothing is brighter.
    let colour = Palette::default().teams[1];
    assert!(rest.glyphs.iter().all(|v| v.color.iter().zip(colour).all(|(c, k)| *c <= k + 1e-6)));
    let hover = pack(&index, &Palette::default(), None, |_| State::Hover);
    assert!(hover.glyphs.iter().all(|v| v.alpha == GLYPH_HOVER));
    let selected = pack(&index, &Palette::default(), None, |_| State::Selected);
    assert!(selected.glyphs.iter().all(|v| v.alpha == GLYPH_SELECTED));
    // Player-sized: the disc and chevron inside a unit square round the spawn.
    let reach = rest
        .wires
        .iter()
        .flat_map(|w| [w.a[0].hypot(w.a[1]), w.b[0].hypot(w.b[1])])
        .fold(0.0_f32, f32::max);
    assert!(reach < 0.5, "{reach}");
}
