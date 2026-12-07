use crate::area::{self, Area, AreaError, Shape};
use crate::digits;
use crate::form::{self, Form, ICON_HALF, ICON_LIFT, PLATE, Part, WALL_HIGH, WALL_LOW};
use crate::icon::{self, ICON_FILL_ALPHA, Icon};
use crate::kind::{Item, Kind, Solid, SpawnUse, Volume};
use crate::mesh::{Mesh, Place, Vec3};
use crate::palette::{self, Palette};
use crate::{LIFT, LINE_ALPHA, Marker};

const EPS: f32 = 1e-4;

fn near(a: Vec3, b: Vec3) -> bool {
    (0..3).all(|i| (a[i] - b[i]).abs() <= EPS)
}

/// The edit form in white, without the plate.
fn white(kind: &Kind) -> Mesh {
    kind.mesh_in(Form::Edit, [1.0; 3])
}

#[test]
fn every_kind_has_its_lines_faces_and_bounds() {
    // The samples include a round and a four-corner zone, each with three grid lines
    // per axis in the edit form. The same footprint stays clear in play.
    // Markers stay player-sized: a spawn disc of SPAWN_RADIUS (0.25), pads of
    // PAD (0.22) and the plate's post at POST (0.85, over a 0.7 player). The
    // spawn has one inner ring, an objective pad none, and a round wall a post
    // every ROUND_POST_STEP (8th) point. Keep these full-detail edit/play counts
    // alongside the Studio rest counts so the compact view cannot change Forge.
    let hill = ([-1.0, -1.0, -0.5], [1.0, 1.0, 1.5]);
    let plate = ([-0.5, -0.5, -0.1], [0.5, 0.5, 1.0]);
    let cube = ([-1.0; 3], [1.0; 3]);
    let post = form::POST;
    let pad = |r: f32| ([-r, -r, LIFT], [r, r, post]);
    let p = crate::kind::PAD;
    #[rustfmt::skip]
    let expected: Vec<(&str, usize, usize, (Vec3, Vec3), usize, usize)> = vec![
        ("spawn", 53, 82, ([-0.25, -0.25, LIFT], [0.42, 0.25, post]), 0, 0),
        ("spawn", 125, 114, ([-0.25, -0.25, LIFT], [0.42, 0.25, post]), 0, 0),
        ("flag_stand", 38, 65, pad(p), 33, 0),
        ("flag_return", 179, 192, plate, 100, 64),
        ("bomb_spawn", 45, 72, pad(p), 32, 0),
        ("bomb_goal", 213, 192, plate, 134, 64),
        ("ball_spawn", 69, 64, pad(p), 32, 0),
        ("hill", 115, 68, hill, 68, 64),
        ("territory", 115, 68, hill, 69, 64),
        ("teleporter_sender", 100, 128, ([-0.4, -0.5, LIFT], [0.4, 0.5, 1.12]), 64, 64),
        ("teleporter_receiver", 104, 128, ([-0.4, -0.5, LIFT], [0.8, 0.5, 1.12]), 68, 64),
        // The long gun's outline reaches past the pad behind; the facing
        // chevrons reach 0.2 past it in front.
        ("weapon_spawn", 58, 72, ([-0.28, -p, LIFT], [p + 0.2, p, post]), 0, 0),
        ("vehicle_spawn", 55, 72, ([-1.0, -1.0, LIFT], [1.4, 1.0, post]), 0, 0),
        ("equipment_spawn", 57, 80, pad(p), 0, 0),
        ("trigger_volume", 18, 8, cube, 0, 0),
        ("kill_volume", 29, 8, cube, 0, 0),
        ("soft_volume", 18, 8, cube, 12, 8),
        ("bsp_switch", 21, 8, cube, 0, 0),
        ("trigger_volume", 74, 64, ([-1.0, -1.0, 0.0], [1.0, 1.0, 2.0]), 0, 0),
        ("trigger_volume", 38, 448, cube, 0, 0),
        ("ff_drop", 40, 64, ([-0.5, -0.5, LIFT], [0.9, 0.5, 1.3]), 0, 0),
        ("ff_base", 38, 3, pad(0.6), 0, 0),
        ("ff_cover", 41, 2, ([-0.25, -0.3, LIFT], [0.6, 0.3, post]), 0, 0),
        ("siege_site", 115, 68, hill, 69, 64),
        ("siege_goal", 213, 192, plate, 134, 64),
        ("siege_line", 9, 2, ([0.0, -1.0, LIFT], [0.5, 1.0, post]), 0, 0),
    ];
    let samples = Kind::samples();
    assert_eq!(samples.len(), expected.len());
    for (kind, (name, lines, tris, (min, max), play_lines, play_tris)) in
        samples.iter().zip(expected)
    {
        assert_eq!(kind.name(), name);
        let mesh = white(kind);
        assert_eq!(mesh.lines.len(), lines, "{name}: lines");
        assert_eq!(mesh.tris.len(), tris, "{name}: faces");
        assert_eq!(
            mesh.vertex_count(),
            lines * 2 + tris * 3,
            "{name}: vertices"
        );
        let (low, high) = mesh.bounds().unwrap();
        assert!(near(low, min), "{name}: least corner {low:?}, not {min:?}");
        assert!(
            near(high, max),
            "{name}: greatest corner {high:?}, not {max:?}"
        );
        assert!(
            mesh.points().all(|p| p.iter().all(|c| c.is_finite())),
            "{name}"
        );
        // A point is one opaque glyph (plus a spawn's facing tick); a pad or
        // area is one closed wire footprint, irrespective of how tall it is.
        let counts = match kind {
            Kind::Spawn(_) | Kind::Drop | Kind::Cover => (1, 1),
            Kind::FlagStand | Kind::BombSpawn | Kind::BallSpawn | Kind::Base | Kind::Line
            | Kind::TeleporterSender | Kind::TeleporterReceiver => (0, 1),
            Kind::Item(Item::Weapon | Item::Equipment) => (16, 0),
            Kind::Item(Item::Vehicle) | Kind::Volume(_, Solid::Box { .. }) => (4, 0),
            Kind::Volume(_, Solid::Sphere { .. } | Solid::Cylinder { .. }) => (32, 0),
            Kind::FlagReturn(_) | Kind::BombGoal(_) | Kind::Hill(_) | Kind::Territory(_)
            | Kind::Site(_) | Kind::Goal(_) => (32, 0),
        };
        let colour = Palette::default().teams[3];
        let rest = kind.rest_mesh(colour);
        assert_eq!((rest.lines.len(), rest.tris.len()), counts, "{name}: at rest");
        assert!(rest.tris.iter().flat_map(|t| t.colours).all(|c| {
            c == [colour[0], colour[1], colour[2], 1.0]
        }), "{name}: solid glyph in the supplied colour");
        let play = kind.mesh_in(Form::Play, [1.0; 3]);
        assert_eq!(play.lines.len(), play_lines, "{name}: play lines");
        assert_eq!(play.tris.len(), play_tris, "{name}: play faces");
    }
}

#[test]
fn resting_glyphs_keep_the_facing_and_authored_footprint() {
    let c = [0.1, 0.5, 0.8];
    let spawn = Kind::Spawn(SpawnUse::Start).rest_mesh(c);
    let tick = &spawn.lines[0];
    assert!(spawn.tris[0].points.contains(&tick.a));
    assert!(near(tick.a, [0.12, 0.0, LIFT]));
    assert!(near(tick.b, [0.20, 0.0, LIFT]));
    assert!(spawn.points().all(|p| p[2] == LIFT));

    let hill = Kind::Hill(Area::path(vec![[-2.0, -0.5], [1.5, -0.5], [0.0, 3.0]]));
    let outline = hill.rest_mesh(c);
    assert_eq!((outline.lines.len(), outline.tris.len()), (3, 0));
    assert_eq!(outline.lines[0].a, [-2.0, -0.5, LIFT]);
    assert_eq!(outline.lines[2].b, outline.lines[0].a);
    assert!(outline.points().all(|p| p[2] == LIFT));
    let volume = Kind::Volume(Volume::Kill, Solid::Box { half: [2.0, 1.0, 3.0] });
    let (lo, hi) = volume.rest_mesh(c).bounds().unwrap();
    assert!(near(lo, [-2.0, -1.0, -3.0 + LIFT]));
    assert!(near(hi, [2.0, 1.0, -3.0 + LIFT]));
}

#[test]
fn every_piece_of_a_play_form_is_a_piece_of_its_edit_form() {
    for kind in Kind::samples() {
        let name = kind.name();
        let (edit, play) = (white(&kind), kind.mesh_in(Form::Play, [1.0; 3]));
        // The same lines and faces at the same places: a piece, not a
        // copy near it.
        assert!(
            play.lines.iter().all(|l| edit.lines.contains(l)),
            "{name}: lines"
        );
        assert!(
            play.tris.iter().all(|t| edit.tris.contains(t)),
            "{name}: faces"
        );
        let bits = |p: Vec3| p.map(f32::to_bits);
        let points: Vec<_> = edit.points().map(bits).collect();
        assert!(
            play.points().all(|p| points.contains(&bits(p))),
            "{name}: vertices"
        );
        assert!(
            kind.parts(Form::Play).within(kind.parts(Form::Edit)),
            "{name}: parts"
        );
        // The edit-only pieces and the play form make the edit form.
        let rest = kind.edit_only([1.0; 3]);
        assert_eq!(
            rest.lines.len() + play.lines.len(),
            edit.lines.len(),
            "{name}"
        );
        assert_eq!(rest.tris.len() + play.tris.len(), edit.tris.len(), "{name}");
    }
}

#[test]
fn a_kind_with_no_play_form_gives_an_empty_mesh() {
    let mut none = Vec::new();
    for kind in Kind::samples() {
        let parts = kind.parts(Form::Play);
        let mesh = kind.mesh_in(Form::Play, [1.0; 3]);
        assert_eq!(parts.is_empty(), mesh.is_empty(), "{}", kind.name());
        if parts.is_empty() {
            none.push(kind.name());
        }
        // Every kind has an edit form with a label; none has a label in
        // play.
        assert!(kind.parts(Form::Edit).has(Part::Label), "{}", kind.name());
        assert!(!parts.has(Part::Label), "{}", kind.name());
    }
    assert_eq!(
        none,
        [
            "spawn",
            "spawn",
            "weapon_spawn",
            "vehicle_spawn",
            "equipment_spawn",
            "trigger_volume",
            "kill_volume",
            "bsp_switch",
            "trigger_volume",
            "trigger_volume",
            "ff_drop",
            "ff_base",
            "ff_cover",
            "siege_line",
        ]
    );
    // The parts each form shows, by the forms page's table.
    let parts = |kind: Kind, form| kind.parts(form).iter().collect::<Vec<_>>();
    assert_eq!(
        parts(Kind::Spawn(SpawnUse::Respawn), Form::Edit),
        [
            Part::Pad,
            Part::Body,
            Part::Post,
            Part::Plate,
            Part::Facing,
            Part::Label
        ]
    );
    assert_eq!(parts(Kind::FlagStand, Form::Play), [Part::Pad, Part::Body]);
    assert_eq!(
        parts(Kind::FlagReturn(Area::plate()), Form::Play),
        [Part::Body]
    );
    assert_eq!(
        parts(Kind::Hill(Area::default()), Form::Play),
        [Part::Boundary]
    );
    assert_eq!(
        parts(Kind::Territory(Area::default()), Form::Play),
        [Part::Post, Part::Plate, Part::Boundary]
    );
    assert_eq!(
        parts(Kind::TeleporterReceiver, Form::Play),
        [Part::Body, Part::Facing]
    );
    let cube = Solid::Box { half: [1.0; 3] };
    assert!(!parts(Kind::Volume(Volume::Kill, cube), Form::Edit).contains(&Part::Plate));
}

#[test]
fn a_marker_is_its_teams_colour_with_solid_lines_and_a_thin_skin() {
    let palette = Palette::default();
    for (team, colour) in [
        (Some(0), palette::TEAMS[0]),
        (Some(1), palette::TEAMS[1]),
        (Some(7), palette::TEAMS[7]),
        (None, palette::NEUTRAL),
        // A team past the eighth is no team.
        (Some(8), palette::NEUTRAL),
    ] {
        let marker = Marker::new(Kind::Spawn(SpawnUse::Respawn), team);
        assert_eq!(marker.colour(&palette), colour);
        let mesh = marker.mesh_in(Form::Edit, &palette);
        let [r, g, b] = colour;
        assert!(mesh.lines.iter().all(|l| l.colour == [r, g, b, LINE_ALPHA]));
        assert!(
            mesh.tris
                .iter()
                .flat_map(|t| t.colours)
                .all(|c| c[..3] == [r, g, b]
                    && [
                        crate::look::RIM_INNER_ALPHA,
                        crate::look::RIM_EDGE_ALPHA,
                        crate::FILL_ALPHA,
                        crate::look::GLYPH_ALPHA
                    ]
                    .contains(&c[3]))
        );
        // A team's spawn has one pip a team number past zero; neutral none.
        let pips = marker.pips(colour).tris.len() / 2;
        assert_eq!(pips, team.filter(|t| *t < 8).map_or(0, |t| usize::from(t) + 1));
        // The plate is a skin at the same alpha; the icon's fills are
        // stronger, and in the same colour.
        let plate = marker.icon(&palette, None).unwrap();
        assert!(
            plate
                .lines
                .iter()
                .all(|l| l.colour == [r, g, b, LINE_ALPHA])
        );
        assert!(plate.tris.iter().all(|t| t.colours[0][..3] == [r, g, b]));
        // The whole marker is the edit form and the plate.
        let whole = marker.mesh(&palette);
        assert_eq!(whole.lines.len(), mesh.lines.len() + plate.lines.len());
        assert_eq!(whole.tris.len(), mesh.tris.len() + plate.tris.len());
    }
}

#[test]
fn a_kinds_own_colour_holds_or_gives_way_to_a_team() {
    let palette = Palette::default();
    let colour = |kind: Kind, team| Marker::new(kind, team).colour(&palette);
    // Fixed: a team changes nothing.
    assert_eq!(colour(Kind::TeleporterSender, Some(0)), palette::SENDER);
    assert_eq!(colour(Kind::TeleporterReceiver, None), palette::RECEIVER);
    assert_eq!(colour(Kind::Drop, Some(1)), palette::DROP);
    assert_eq!(colour(Kind::Cover, None), palette::COVER);
    assert_eq!(colour(Kind::Goal(Area::plate()), Some(1)), palette::SIEGE);
    assert_eq!(colour(Kind::Site(Area::default()), None), palette::SIEGE);
    let cube = Solid::Box { half: [1.0; 3] };
    assert_eq!(
        colour(Kind::Volume(Volume::Kill, cube), Some(0)),
        palette::KILL
    );
    assert_eq!(
        colour(Kind::Volume(Volume::Soft, cube), None),
        palette::SOFT
    );
    // Its own colour without a team, the team's with one.
    assert_eq!(colour(Kind::Item(Item::Weapon), None), palette::WEAPON);
    assert_eq!(colour(Kind::Item(Item::Weapon), Some(1)), palette::TEAMS[1]);
    assert_eq!(colour(Kind::Line, None), palette::SIEGE);
    assert_eq!(colour(Kind::Line, Some(0)), palette::TEAMS[0]);
    // A team's or neutral.
    assert_eq!(colour(Kind::Base, Some(1)), palette::TEAMS[1]);
    assert_eq!(colour(Kind::Hill(Area::default()), None), palette::NEUTRAL);
    // The game's own team colours replace the stand-ins.
    let mut map = Palette::default();
    map.teams[0] = [0.5, 0.1, 0.1];
    assert_eq!(
        Marker::new(Kind::FlagStand, Some(0)).colour(&map),
        [0.5, 0.1, 0.1]
    );
}

#[test]
fn a_placed_marker_turns_with_its_facing() {
    let mesh = white(&Kind::Spawn(SpawnUse::Respawn));
    let placed = mesh.placed(&Place::facing(
        [10.0, 20.0, 3.0],
        std::f32::consts::FRAC_PI_2,
    ));
    assert_eq!(placed.lines.len(), mesh.lines.len());
    assert_eq!(placed.tris.len(), mesh.tris.len());
    // The arrow that ran along x runs along y; the post stands POST (0.85):
    // a disc of 0.25 and a chevron tip at 0.42.
    let (low, high) = placed.bounds().unwrap();
    assert!(near(low, [9.75, 19.75, 3.0 + LIFT]), "{low:?}");
    assert!(near(high, [10.25, 20.42, 3.0 + form::POST]), "{high:?}");
    // No turn: the mesh moved.
    let moved = mesh.placed(&Place::facing([1.0, 2.0, 3.0], 0.0));
    let (low, high) = moved.bounds().unwrap();
    assert!(near(low, [0.75, 1.75, 3.0 + LIFT]) && near(high, [1.42, 2.25, 3.0 + form::POST]));
}

#[test]
fn a_faded_mesh_keeps_its_colour_and_loses_alpha() {
    let original = white(&Kind::FlagStand);
    let mesh = original.clone().faded(0.5);
    for (before, after) in original
        .tris
        .iter()
        .flat_map(|t| t.colours)
        .zip(mesh.tris.iter().flat_map(|t| t.colours))
    {
        assert_eq!(after, [before[0], before[1], before[2], before[3] * 0.5]);
    }
    assert!(
        mesh.lines
            .iter()
            .all(|l| l.colour == [1.0, 1.0, 1.0, LINE_ALPHA * 0.5])
    );
    assert!(Mesh::default().bounds().is_none());
    assert!(Mesh::default().is_empty());
}

#[test]
fn a_label_names_its_marker() {
    for text in [
        "ctf_flag_spawn",
        "ctf_flag_return",
        "assault_bomb_spawn",
        "assault_bomb_return",
        "oddball_spawn",
        "teleporter_sender",
        "teleporter_receiver",
        "territory",
    ] {
        assert!(Kind::of_label(text).is_some(), "{text}");
    }
    for text in [
        "ff_drop",
        "ff_base",
        "ff_cover",
        "siege_site",
        "siege_goal",
        "siege_line",
    ] {
        assert_eq!(Kind::of_label(text).unwrap().name(), text);
    }
    assert_eq!(
        Kind::of_label("territory").unwrap().area(),
        Some(&Area::default())
    );
    assert_eq!(Kind::of_label("hill_corner"), None);
    assert_eq!(Kind::of_label("checkpoint"), None);
    assert!(Kind::Spawn(SpawnUse::Respawn).faces() && !Kind::Goal(Area::plate()).faces());
}

fn square(half: f32) -> Vec<[f32; 2]> {
    vec![[-half, -half], [half, -half], [half, half], [-half, half]]
}

#[test]
fn a_hill_on_a_path_has_a_wall_an_edge() {
    let mut clockwise = square(2.0);
    clockwise.reverse();
    for points in [square(2.0), clockwise] {
        let area = Area::path(points);
        assert_eq!(area.validate(), Ok(()));
        let mesh = white(&Kind::Hill(area));
        // The foot, the top and a post at each corner, two faces an edge,
        // the pip's eight lines and the post to the plate, and the centre
        // stake's four faces.
        assert_eq!((mesh.lines.len(), mesh.tris.len()), (4 * 4 + 14 + 9, 4 * 2 + 4));
        let (low, high) = mesh.bounds().unwrap();
        assert!(near(low, [-2.0, -2.0, -0.5]) && near(high, [2.0, 2.0, 1.5]));
    }
    // A wider radius has more cells inside the same number of wall segments
    // (and the centre stake's four faces). The wall: foot and top rings of
    // 32, a post every eighth point (4), the stake's 8 and the plate's post.
    let mesh = white(&Kind::Hill(Area::radius(3.0)));
    assert_eq!((mesh.lines.len(), mesh.tris.len()), (77 + 32 + 22, 64 + 4));
    let (low, high) = mesh.bounds().unwrap();
    assert!(near(low, [-3.0, -3.0, -0.5]) && near(high, [3.0, 3.0, 1.5]));
}

#[test]
fn the_default_area_is_the_cylinder_round_one_flag() {
    let area = Area::default();
    assert_eq!(area.shape, Shape::Radius(1.0));
    assert_eq!((area.below, area.above), (0.5, 1.5));
    assert_eq!(area.validate(), Ok(()));
    assert_eq!(area.outline().len(), area::SEGMENTS);
}

#[test]
fn a_radius_area_is_refused_outside_its_limits() {
    assert_eq!(Area::radius(0.1).validate(), Err(AreaError::Radius(0.1)));
    assert_eq!(
        Area::radius(100.0).validate(),
        Err(AreaError::Radius(100.0))
    );
    assert_eq!(Area::radius(area::MIN_RADIUS).validate(), Ok(()));
    assert_eq!(Area::radius(area::MAX_REACH).validate(), Ok(()));
    assert_eq!(Area::radius(f32::NAN).validate(), Err(AreaError::NotFinite));
    assert_eq!(
        Area::radius(f32::INFINITY).validate(),
        Err(AreaError::NotFinite)
    );
    let heights = |below, above| Area {
        shape: Shape::Radius(1.0),
        below,
        above,
    };
    assert_eq!(heights(0.0, 1.0).validate(), Ok(()));
    for (below, above) in [
        (-1.0, 1.0),
        (0.0, 0.1),
        (0.5, 40.0),
        (40.0, 0.5),
        (1.0, -0.5),
    ] {
        assert_eq!(
            heights(below, above).validate(),
            Err(AreaError::Height { below, above })
        );
    }
    assert_eq!(heights(f32::NAN, 1.0).validate(), Err(AreaError::NotFinite));
}

#[test]
fn a_path_is_refused_by_its_first_fault() {
    let refused = |points: Vec<[f32; 2]>| Area::path(points).validate().unwrap_err();
    assert_eq!(refused(vec![[0.0, 0.0], [1.0, 0.0]]), AreaError::Points(2));
    let many = (0..33).map(|i| [i as f32, (i * i) as f32 * 0.01]).collect();
    assert_eq!(refused(many), AreaError::Points(33));
    assert_eq!(
        refused(vec![[0.0, 0.0], [100.0, 0.0], [0.0, 5.0]]),
        AreaError::Reach(1)
    );
    assert_eq!(
        refused(vec![[0.0, 0.0], [0.05, 0.0], [1.0, 1.0]]),
        AreaError::Edge(0)
    );
    assert_eq!(
        refused(vec![[0.0, 0.0], [1.0, 0.0], [2.0, 0.0]]),
        AreaError::Flat
    );
    // A bow tie: the first edge crosses the third.
    assert_eq!(
        refused(vec![[0.0, 0.0], [4.0, 2.0], [4.0, 0.0], [0.0, 1.0]]),
        AreaError::Crosses(0, 2)
    );
    // A spike: the second edge folds back along the first.
    assert_eq!(
        refused(vec![[0.0, 0.0], [2.0, 0.0], [1.0, 0.0], [1.0, 1.0]]),
        AreaError::Crosses(0, 1)
    );
    assert_eq!(
        refused(vec![[0.0, 0.0], [f32::NAN, 0.0], [1.0, 1.0]]),
        AreaError::NotFinite
    );
    assert!(AreaError::Points(2).to_string().contains("3 to 32 points"));
    assert!(AreaError::Crosses(0, 2).to_string().contains("point 1"));
}

/// An L: a square with its far corner cut out.
fn ell() -> Area {
    Area::path(vec![
        [0.0, 0.0],
        [4.0, 0.0],
        [4.0, 2.0],
        [2.0, 2.0],
        [2.0, 4.0],
        [0.0, 4.0],
    ])
}

#[test]
fn a_concave_path_holds_what_is_in_it_and_not_its_notch() {
    let area = ell();
    assert_eq!(area.validate(), Ok(()));
    let centre = [10.0, 20.0, 5.0];
    let at = |x: f32, y: f32, z: f32| area.contains(centre, [10.0 + x, 20.0 + y, 5.0 + z]);
    assert!(at(1.0, 1.0, 0.0));
    assert!(at(3.0, 1.0, 0.0));
    assert!(at(1.0, 3.0, 0.0));
    // The notch, and outside altogether.
    assert!(!at(3.0, 3.0, 0.0));
    assert!(!at(5.0, 1.0, 0.0));
    assert!(!at(-0.5, 1.0, 0.0));
    // An edge and a corner are in.
    assert!(at(4.0, 1.0, 0.0));
    assert!(at(2.0, 2.0, 0.0));
    // The heights, edges included.
    assert!(at(1.0, 1.0, 1.5) && at(1.0, 1.0, -0.5));
    assert!(!at(1.0, 1.0, 1.75) && !at(1.0, 1.0, -0.75));
    let middle = area.middle(centre);
    assert!(near(middle, [10.0 + 2.0, 20.0 + 2.0, 5.5]), "{middle:?}");
}

#[test]
fn a_radius_area_holds_a_cylinder() {
    let area = Area::radius(2.0);
    let centre = [10.0, 10.0, 5.0];
    assert!(area.contains(centre, [11.9, 10.0, 5.0]));
    assert!(area.contains(centre, [12.0, 10.0, 5.0]));
    assert!(!area.contains(centre, [12.1, 10.0, 5.0]));
    assert!(!area.contains(centre, [11.5, 11.5, 5.0]));
    assert!(area.contains(centre, [10.0, 10.0, 6.5]));
    assert!(!area.contains(centre, [10.0, 10.0, 6.75]));
    assert!(!area.contains(centre, [10.0, 10.0, 4.25]));
    assert_eq!(area.middle(centre), [10.0, 10.0, 5.5]);
}

#[test]
fn an_outline_runs_counter_clockwise_whichever_way_it_was_dropped() {
    let floor = |points: &[[f32; 2]]| -> f32 {
        (0..points.len())
            .map(|i| {
                let (a, b) = (points[i], points[(i + 1) % points.len()]);
                a[0] * b[1] - b[0] * a[1]
            })
            .sum()
    };
    let mut clockwise = square(1.0);
    clockwise.reverse();
    assert!(floor(&clockwise) < 0.0);
    assert!(floor(&Area::path(clockwise).outline()) > 0.0);
    assert_eq!(Area::path(square(1.0)).outline(), square(1.0));
    assert!(floor(&Area::radius(1.0).outline()) > 0.0);
}

#[test]
fn a_hills_corners_make_the_area_the_host_makes_of_them() {
    // Four corners and a flag inside them, the far corner a step up.
    let corners = [
        [0.0, 0.0, 1.0],
        [4.0, 0.0, 1.0],
        [4.0, 4.0, 2.0],
        [0.0, 4.0, 1.0],
        [2.0, 2.0, 1.5],
    ];
    let (centre, area) = Area::of_corners(&corners).unwrap();
    assert_eq!(centre, [2.0, 2.0, 1.0]);
    assert_eq!(area.shape, Shape::Path(square(2.0)));
    // Half a unit under the lowest corner, one and a half over the highest.
    assert_eq!((area.below, area.above), (0.5, 2.5));
    assert_eq!(area.validate(), Ok(()));
    assert!(area.contains(centre, [3.9, 3.9, 3.5]));
    assert!(area.contains(centre, [0.1, 0.1, 0.5]));
    assert!(!area.contains(centre, [4.1, 2.0, 1.0]));
    assert!(!area.contains(centre, [2.0, 2.0, 3.6]));
    // Two corners, or corners in a line, make no area.
    assert!(Area::of_corners(&corners[..2]).is_none());
    assert!(Area::of_corners(&[[0.0; 3], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]]).is_none());
    assert_eq!(area::hull(&[[0.0, 0.0], [1.0, 0.0], [2.0, 0.0]]).len(), 2);
}

#[test]
fn a_wall_is_the_boundary_alone() {
    // For the default hill, k the outline's points: the foot and the top,
    // k lines each, and a post every ROUND_POST_STEP-th point; two faces an
    // edge. No pip, no post and no plate.
    let area = Area::default();
    let k = area.outline().len();
    let wall = Kind::wall(&area, [1.0; 3]);
    assert_eq!(wall.lines.len(), 2 * k + k / crate::look::ROUND_POST_STEP);
    assert_eq!(wall.tris.len(), 2 * k);
    // The same box as the hill's edit form: the pip and the post stay
    // inside the wall.
    assert_eq!(wall.bounds(), white(&Kind::Hill(area.clone())).bounds());
    // It is the hill's play form.
    assert_eq!(wall, Kind::Hill(area).mesh_in(Form::Play, [1.0; 3]));
}

#[test]
fn the_walls_alpha_falls_from_its_foot_to_its_top() {
    assert!(WALL_LOW > WALL_HIGH && WALL_HIGH > 0.0);
    let area = Area::default();
    let (low, high) = (-area.below, area.above);
    let wall = Kind::wall(&area, [0.2, 0.4, 0.6]);
    for t in &wall.tris {
        for (p, c) in t.points.iter().zip(t.colours) {
            assert_eq!(c[..3], [0.2, 0.4, 0.6]);
            let want = if (p[2] - low).abs() < EPS {
                WALL_LOW
            } else {
                assert!(
                    (p[2] - high).abs() < EPS,
                    "{p:?}: a corner off the foot and the top"
                );
                WALL_HIGH
            };
            assert_eq!(c[3], want, "{p:?}");
        }
    }
    let k = area.outline().len();
    // The foot stays brightest; the top and vertical seams are quieter.
    let foot = &wall.lines[..k];
    assert!(
        foot.iter()
            .all(|l| l.colour[3] == LINE_ALPHA && l.a[2] == low && l.b[2] == low)
    );
    let top = &wall.lines[k..2 * k];
    assert!(
        top.iter()
            .all(|l| l.colour[3] == LINE_ALPHA / 3.0 && l.a[2] == high)
    );
    // A round wall stands four posts, not eight: a shell, not a cage.
    let posts = &wall.lines[2 * k..];
    assert_eq!(posts.len(), k / crate::look::ROUND_POST_STEP);
    assert!(
        posts.iter().all(|l| l.a[2] == low
            && l.b[2] == high
            && l.colour[3] == crate::look::WALL_POST_ALPHA)
    );
    // A path has a post at every corner.
    let path = Kind::wall(&Area::path(square(1.0)), [1.0; 3]);
    assert_eq!((path.lines.len(), path.tris.len()), (12, 8));
}

#[test]
fn three_kinds_gain_an_area_with_the_plate_for_a_default() {
    let plate = Area::plate();
    assert_eq!(plate.shape, Shape::Radius(form::PLATE_RADIUS));
    assert_eq!((plate.below, plate.above), (0.1, 1.0));
    assert_eq!(plate.validate(), Ok(()));
    for label in ["ctf_flag_return", "assault_bomb_return", "siege_goal"] {
        let kind = Kind::of_label(label).unwrap();
        assert_eq!(kind.area(), Some(&plate), "{label}");
        // An area set on the flag is the one it draws.
        let wide = kind.clone().with_area(Area::radius(2.0));
        assert_eq!(wide.area(), Some(&Area::radius(2.0)), "{label}");
        assert_eq!(wide.name(), kind.name());
        let (low, high) = white(&wide).bounds().unwrap();
        assert!(
            near(low, [-2.0, -2.0, -0.5]) && near(high, [2.0, 2.0, 1.5]),
            "{label}"
        );
    }
    // A kind with no area is itself.
    assert_eq!(
        Kind::FlagStand.with_area(Area::radius(2.0)),
        Kind::FlagStand
    );
    let mut hill = Kind::Hill(Area::default());
    *hill.area_mut().unwrap() = Area::radius(3.0);
    assert_eq!(hill, Kind::Hill(Area::radius(3.0)));
    let mut spawn = Kind::BombSpawn;
    assert!(spawn.area_mut().is_none());
}

#[test]
fn a_capture_plate_is_its_areas_ring_an_inner_ring_and_a_low_rim() {
    let area = Area::radius(2.0);
    let play = Kind::FlagReturn(area.clone()).mesh_in(Form::Play, [1.0; 3]);
    let k = area.outline().len();
    let radius = |l: &crate::mesh::Line| l.a[0].hypot(l.a[1]);
    // A ring's lines on the floor, not a cross's through the middle.
    let on_floor = |l: &&crate::mesh::Line| {
        let through = (l.a[0] + l.b[0]).abs() < EPS && (l.a[1] + l.b[1]).abs() < EPS;
        l.a[2] == LIFT && l.b[2] == LIFT && !through
    };
    let rings: Vec<f32> = play.lines.iter().filter(on_floor).map(radius).collect();
    assert_eq!(rings.len(), 2 * k);
    assert_eq!(rings.iter().filter(|r| (**r - 2.0).abs() < EPS).count(), k);
    assert_eq!(rings.iter().filter(|r| (**r - 1.0).abs() < EPS).count(), k);
    let (_, high) = play.bounds().unwrap();
    assert!((high[2] - (LIFT + form::RIM)).abs() < EPS);
    // A plant zone: its ring, the target rings at 0.6 and 0.3 of it and a
    // cross out to the outer target ring.
    let play = Kind::BombGoal(area).mesh_in(Form::Play, [1.0; 3]);
    let rings: Vec<f32> = play.lines.iter().filter(on_floor).map(radius).collect();
    for r in [2.0, 1.2, 0.6] {
        assert_eq!(
            rings.iter().filter(|q| (**q - r).abs() < EPS).count(),
            k,
            "{r}"
        );
    }
    assert_eq!(rings.len(), 3 * k);
    let cross: Vec<_> = play
        .lines
        .iter()
        .filter(|l| near(l.a, [-l.b[0], -l.b[1], LIFT]))
        .collect();
    assert_eq!(cross.len(), 2);
    assert!(cross.iter().all(|l| (radius(l) - 1.2).abs() < EPS));
}

#[test]
fn a_plate_stands_on_its_post_over_the_body() {
    for kind in Kind::samples() {
        let Some(at) = kind.plate_at() else {
            assert!(matches!(kind, Kind::Volume(..)), "{}", kind.name());
            assert!(kind.icon().is_none() && kind.plate(None, [1.0; 3]).is_none());
            continue;
        };
        assert_eq!((at[0], at[1]), (0.0, 0.0), "{}", kind.name());
        assert!(at[2] >= form::POST + PLATE - EPS, "{}", kind.name());
        // A spawn's leader clears the biped; other posts start at the pad.
        let stem = if matches!(kind, Kind::Spawn(_)) {
            crate::look::SPAWN_STEM_Z
        } else {
            LIFT
        };
        let foot = [0.0, 0.0, at[2] - PLATE];
        assert!(
            white(&kind)
                .lines
                .iter()
                .any(|l| l.a == [0.0, 0.0, stem] && near(l.b, foot)),
            "{}: no post",
            kind.name()
        );
    }
    // The plate clears a body taller than the post.
    assert!(near(
        Kind::Drop.plate_at().unwrap(),
        [0.0, 0.0, 1.2 + form::PLATE_GAP + PLATE]
    ));
    assert!(near(
        Kind::FlagStand.plate_at().unwrap(),
        [0.0, 0.0, form::POST + PLATE]
    ));
    // `Kind::mesh` is the edit form with the plate over it.
    let kind = Kind::BombSpawn;
    let plate = kind.plate(None, [1.0; 3]).unwrap();
    let whole = kind.mesh([1.0; 3]);
    assert_eq!(
        whole.lines.len(),
        white(&kind).lines.len() + plate.lines.len()
    );
    let (_, high) = whole.bounds().unwrap();
    assert!(
        (high[2] - (form::POST + 2.0 * PLATE)).abs() < EPS,
        "{high:?}"
    );
}

#[test]
fn each_icon_lies_in_its_unit_square_and_no_two_are_alike() {
    let mut names: Vec<&str> = Icon::ALL.iter().map(|i| i.name()).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), Icon::ALL.len());
    let meshes: Vec<Mesh> = Icon::ALL.iter().map(|i| i.mesh([1.0; 3])).collect();
    for (icon, mesh) in Icon::ALL.iter().zip(&meshes) {
        let strokes = icon.strokes();
        assert!(!strokes.lines.is_empty(), "{icon:?}");
        for [u, v] in strokes.points() {
            assert!(
                (0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v),
                "{icon:?}: {u}, {v}"
            );
        }
        // In the plate's space: in front of the plate, inside its rim.
        for p in mesh.points() {
            assert_eq!(p[0], ICON_LIFT, "{icon:?}");
            assert!(
                p[1].abs() <= ICON_HALF + EPS && p[2].abs() <= ICON_HALF + EPS,
                "{icon:?}"
            );
            assert!(p[1].hypot(p[2]) < PLATE, "{icon:?}");
        }
        assert!(mesh.lines.iter().all(|l| l.colour[3] == LINE_ALPHA));
        assert!(mesh.tris.iter().all(|t| t.colours[0][3] == ICON_FILL_ALPHA));
    }
    for i in 0..meshes.len() {
        for j in i + 1..meshes.len() {
            assert_ne!(
                meshes[i],
                meshes[j],
                "{:?} and {:?}",
                Icon::ALL[i],
                Icon::ALL[j]
            );
        }
    }
    // Every kind but a volume has one of them.
    for kind in Kind::samples() {
        assert_eq!(
            kind.icon().is_some_and(|i| Icon::ALL.contains(&i)),
            !matches!(kind, Kind::Volume(..)),
            "{}",
            kind.name()
        );
    }
    assert_eq!(Kind::Spawn(SpawnUse::Start).icon(), Some(Icon::Start));
    assert_eq!(Kind::Spawn(SpawnUse::Respawn).icon(), Some(Icon::Respawn));
}

#[test]
fn a_plate_holds_its_icon_and_a_hills_number_inside_its_rim() {
    let plate = icon::plate(Icon::Crown, None, [1.0; 3]);
    let crown = Icon::Crown.mesh([1.0; 3]);
    assert_eq!(plate.lines.len(), icon::PLATE_SEGMENTS + crown.lines.len());
    assert_eq!(plate.tris.len(), icon::PLATE_SEGMENTS + crown.tris.len());
    // Hill 12: a one of two segments and a two of five.
    let hill = Kind::Hill(Area::default());
    let numbered = hill.plate(Some(12), [1.0; 3]).unwrap();
    assert_eq!(numbered.lines.len(), plate.lines.len() + 7);
    assert_eq!(numbered.tris.len(), plate.tris.len());
    for p in numbered.points() {
        assert!(
            p[0] >= 0.0 && p[0] <= ICON_LIFT && p[1].hypot(p[2]) <= PLATE + EPS,
            "{p:?}"
        );
    }
    assert_ne!(numbered, hill.plate(Some(13), [1.0; 3]).unwrap());
    // A kind with no number ignores one.
    assert_eq!(
        Kind::FlagStand.plate(Some(3), [1.0; 3]),
        Kind::FlagStand.plate(None, [1.0; 3])
    );
    // A plate scaled for distance keeps its lines and grows round its
    // centre.
    let far = plate.scaled(form::icon_scale(16.0));
    assert_eq!(far.lines.len(), plate.lines.len());
    let (_, high) = far.bounds().unwrap();
    assert!((high[2] - 2.0 * PLATE).abs() < EPS);
}

#[test]
fn a_plate_keeps_its_size_near_and_grows_with_distance_past_it() {
    assert_eq!(form::icon_scale(0.0), 1.0);
    assert_eq!(form::icon_scale(form::ICON_NEAR), 1.0);
    assert_eq!(form::icon_scale(2.0 * form::ICON_NEAR), 2.0);
    assert_eq!(form::icon_scale(60.0), 7.5);
    assert_eq!(form::icon_scale(f32::NAN), 1.0);
    assert_eq!(form::icon_scale(f32::INFINITY), 1.0);
    for f in Form::ALL {
        assert_eq!(Form::of_name(f.name()), Some(f));
    }
    assert_eq!(Form::of_name("both"), None);
    assert_eq!(Form::default(), Form::Edit);
    assert_eq!(SpawnUse::default(), SpawnUse::Respawn);
    assert_eq!(SpawnUse::Start.name(), "start");
}

#[test]
fn stroke_digits_light_their_segments_and_no_two_numbers_match() {
    let counts: Vec<usize> = (0..10).map(|d| digits::digit(d).len()).collect();
    assert_eq!(counts, [6, 2, 5, 5, 4, 5, 6, 3, 7, 6]);
    assert_eq!(digits::digits_of(0), [0]);
    assert_eq!(digits::digits_of(207), [2, 0, 7]);
    // Ten: a one and a nought, 0.2 apart, inside the width.
    let ten = digits::number(10, [1.0, 2.0], 0.5);
    assert_eq!(ten.len(), 8);
    let width = digits::width(10) * 0.5;
    assert!((width - (2.0 * digits::WIDTH + digits::GAP) * 0.5).abs() < EPS);
    for [u, v] in ten.iter().flatten() {
        assert!(*u >= 1.0 - EPS && *u <= 1.0 + width + EPS, "{u}");
        assert!(*v >= 2.0 - EPS && *v <= 2.5 + EPS, "{v}");
    }
    let drawn: Vec<_> = (0..100)
        .map(|n| {
            let mut lines: Vec<[u32; 4]> = digits::number(n, [0.0; 2], 1.0)
                .iter()
                .map(|[a, b]| [a[0], a[1], b[0], b[1]].map(f32::to_bits))
                .collect();
            lines.sort();
            lines
        })
        .collect();
    for i in 0..drawn.len() {
        for j in i + 1..drawn.len() {
            assert_ne!(drawn[i], drawn[j], "{i} and {j}");
        }
    }
}

#[test]
fn the_ground_grid_splits_a_scanline_across_a_concave_hill() {
    // A U whose centre lies in its notch. At y=1.5 both arms intersect the grid.
    let area = Area::path(vec![
        [-2.0, -2.0],
        [2.0, -2.0],
        [2.0, 2.0],
        [1.0, 2.0],
        [1.0, -1.0],
        [-1.0, -1.0],
        [-1.0, 2.0],
        [-2.0, 2.0],
    ]);
    let kind = Kind::Hill(area);
    let mesh = white(&kind);
    let spans: Vec<_> = mesh
        .lines
        .iter()
        .filter(|l| l.colour[3] == crate::look::GRID_ALPHA && l.a[1] == 1.5 && l.b[1] == 1.5)
        .map(|l| {
            assert_eq!((l.a[2], l.b[2]), (LIFT, LIFT));
            [l.a[0], l.b[0]]
        })
        .collect();
    assert_eq!(spans, [[-2.0, -1.0], [1.0, 2.0]]);
    assert!(
        kind.mesh_in(Form::Play, [1.0; 3])
            .lines
            .iter()
            .all(|l| l.colour[3] != crate::look::GRID_ALPHA)
    );
}

#[test]
fn the_modelled_weapon_retains_its_team_rim_and_facing_reticle() {
    let weapon = Kind::Item(Item::Weapon);
    let tint = palette::TEAMS[1];
    let pad = weapon.item_pad(tint);
    let full = weapon.mesh_in(Form::Edit, tint);
    assert!(pad.lines.iter().all(|l| full.lines.contains(l)));
    assert!(pad.tris.iter().all(|t| full.tris.contains(t)));
    // On the floor, but for the apex of Halo 3 Forge's start-location
    // cone, solid at the item's home.
    let apex = [0.0, 0.0, LIFT + crate::look::START_CONE[1]];
    assert!(pad.points().all(|p| p[2] == LIFT || p == apex));
    assert_eq!(
        pad.tris.iter().filter(|t| t.points.contains(&apex) && t.colours[0][3] == crate::look::GLYPH_ALPHA).count(),
        8
    );
    let colours = pad.tris.iter().flat_map(|tri| tri.colours);
    assert!(colours.clone().all(|c| c[..3] == tint));
    assert!(colours.clone().any(|c| c[3] == crate::look::RIM_EDGE_ALPHA));
    assert!(
        colours
            .clone()
            .any(|c| c[3] == crate::look::RIM_INNER_ALPHA)
    );
    let facing = pad
        .lines
        .iter()
        .filter(|l| l.a[0] > crate::kind::PAD || l.b[0] > crate::kind::PAD);
    assert_eq!(facing.count(), 4);
    assert!(Kind::FlagStand.item_pad(tint).is_empty());
}

#[test]
fn scoring_zones_show_their_authored_extent_around_the_play_rim() {
    let mut box_area = Area::boxed([2.0, 1.5]);
    box_area.below = 0.7;
    box_area.above = 3.0;
    for label in ["ctf_flag_return", "assault_bomb_return", "siege_goal"] {
        for area in [box_area.clone(), Area::sphere(2.0)] {
            let kind = Kind::of_label(label).unwrap().with_area(area.clone());
            let play = kind.mesh_in(Form::Play, [1.0; 3]);
            let extra = kind.edit_only([1.0; 3]);
            assert!(kind.parts(Form::Edit).has(Part::Boundary));
            assert!(!kind.parts(Form::Play).has(Part::Boundary));
            let (min, max) = play.bounds().unwrap();
            assert_eq!([min[2], max[2]], [LIFT, LIFT + form::RIM]);
            let (min, max) = extra.bounds().unwrap();
            match area.shape {
                Shape::Sphere(r) => {
                    assert!(near(min, [-r; 3]) && near(max, [r; 3]));
                    // A spherical wall tapers inward above the scoring ring.
                    assert!(extra.tris.iter().flat_map(|t| t.points).any(|p| {
                        p[2] > r * 0.6 && p[2] < r * 0.8 && p[0].hypot(p[1]) < r * 0.8
                    }));
                }
                Shape::Box { .. } => {
                    assert_eq!([min[2], max[2]], [-area.below, area.above]);
                    // Additional faces meet the rim at its edges; none crosses its skin.
                    assert!(!extra.tris.is_empty());
                    assert!(
                        extra
                            .tris
                            .iter()
                            .all(|t| t.points.iter().all(|p| p[2] <= LIFT)
                                || t.points.iter().all(|p| p[2] >= LIFT + form::RIM))
                    );
                }
                _ => unreachable!(),
            }
        }
    }

    // If the zone finishes flush with the plate, the play rim owns that top edge.
    box_area.above = LIFT + form::RIM;
    let extra = Kind::FlagReturn(box_area).edit_only([1.0; 3]);
    assert!(
        extra
            .lines
            .iter()
            .all(|l| l.a[2] != LIFT + form::RIM || l.b[2] != LIFT + form::RIM)
    );
}

// GO2 (docs/apps/studio/view-gameplay-objects.md, "Slices"): one
// colour-blind-safe set, and the meanings that must read in greyscale.

/// Decision 4: every kind's own colour, the neutral and the families'
/// colours are swatches of the one shared set.
#[test]
fn every_marker_colour_is_a_swatch_of_the_shared_set() {
    use crate::look::{self, Family, set};
    let palette = Palette::default();
    for kind in Kind::samples() {
        let own = match kind.tint() {
            palette::Tint::Team => palette.neutral,
            palette::Tint::TeamOr(c) | palette::Tint::Fixed(c) => c,
        };
        assert!(set::ALL.contains(&own), "{}: {own:?}", kind.name());
    }
    assert!(set::ALL.contains(&look::NEUTRAL));
    for family in [
        Family::Start,
        Family::Objective,
        Family::Item,
        Family::Vehicle,
        Family::Device,
        Family::Travel,
        Family::Trigger,
        Family::Danger,
        Family::Sound,
    ] {
        assert!(set::ALL.contains(&family.colour()), "{family:?}");
    }
    // The first six teams' stand-ins are swatches too.
    assert!(palette::TEAMS[..6].iter().all(|c| set::ALL.contains(c)));
}

/// The opaque glyph faces of a mesh: what reads without hue.
fn glyph_points(mesh: &Mesh) -> Vec<Vec3> {
    mesh.tris
        .iter()
        .filter(|t| t.colours[0][3] == crate::look::GLYPH_ALPHA)
        .flat_map(|t| t.points)
        .collect()
}

/// In greyscale a spawn still has a front: its only opaque glyph is the
/// chevron ahead of the disc, its tip on the axis; the pips of every team
/// lie behind the disc, so they never read as a second front.
#[test]
fn in_greyscale_a_spawn_has_a_facing() {
    let [back, _, tip] = crate::look::SPAWN_CHEVRON;
    for using in [SpawnUse::Respawn, SpawnUse::Start] {
        let glyphs = glyph_points(&white(&Kind::Spawn(using)));
        assert!(!glyphs.is_empty());
        assert!(glyphs.iter().all(|p| p[0] >= back - EPS), "{glyphs:?}");
        let front = glyphs.iter().fold([f32::MIN; 3], |m, p| if p[0] > m[0] { *p } else { m });
        assert!(near(front, [tip, 0.0, LIFT]), "{front:?}");
        // Mirrored front to back, the glyphs are another shape.
        assert!(glyphs.iter().all(|p| p[0] > crate::look::SPAWN_RADIUS));
        for team in 0..8u8 {
            let marker = Marker::new(Kind::Spawn(using), Some(team));
            let pips = glyph_points(&marker.pips([1.0; 3]));
            assert_eq!(pips.len(), 6 * (usize::from(team) + 1));
            assert!(pips.iter().all(|p| p[0] < -crate::look::SPAWN_RADIUS && p[2] == LIFT));
        }
    }
}

/// The tip of the vertical arrow inside a teleporter: the point on the
/// upright axis, between the portal's floor and its top, three lines meet.
fn arrow_tip(mesh: &Mesh) -> Vec3 {
    let on_axis = |p: Vec3| p[0].abs() < EPS && p[1].abs() < EPS && p[2] > 0.2 && p[2] < 0.8;
    let ends: Vec<Vec3> = mesh.lines.iter().flat_map(|l| [l.a, l.b]).filter(|p| on_axis(*p)).collect();
    *ends
        .iter()
        .find(|p| ends.iter().filter(|q| near(**q, **p)).count() >= 3)
        .expect("an arrow tip")
}

/// In greyscale a sender and a receiver point opposite ways: the
/// sender's arrow up, the receiver's down.
#[test]
fn in_greyscale_sender_and_receiver_point_opposite_ways() {
    let up = arrow_tip(&white(&Kind::TeleporterSender));
    let down = arrow_tip(&white(&Kind::TeleporterReceiver));
    assert!(up[2] > 0.5 && down[2] < 0.5, "{up:?} {down:?}");
}

/// The lines of a mesh with their colour stripped: the shape alone.
fn shape(mesh: &Mesh) -> Vec<[Vec3; 2]> {
    mesh.lines.iter().map(|l| [l.a, l.b]).collect()
}

/// In greyscale a kill volume and a trigger differ: the kill's top is
/// hatched with diagonals inside it, a BSP switch's top has an arrow.
#[test]
fn in_greyscale_kill_and_trigger_differ() {
    let cube = Solid::Box { half: [1.0; 3] };
    let trigger = white(&Kind::Volume(Volume::Trigger, cube));
    let kill = white(&Kind::Volume(Volume::Kill, cube));
    let switch = white(&Kind::Volume(Volume::BspSwitch, cube));
    assert_ne!(shape(&kill), shape(&trigger));
    assert_ne!(shape(&switch), shape(&trigger));
    assert_ne!(shape(&switch), shape(&kill));
    let top = |m: &Mesh| m.lines.iter().filter(|l| l.a[2] == 1.0 && l.b[2] == 1.0).count();
    assert_eq!(top(&trigger), 4, "the top outline");
    assert_eq!(top(&kill), 4 + 11, "and the hatching");
    let hatch: Vec<_> = kill
        .lines
        .iter()
        .filter(|l| l.colour[3] == crate::look::HATCH_ALPHA)
        .collect();
    assert_eq!(hatch.len(), 11);
    for l in hatch {
        // Along (1, 1), inside the top.
        assert!(((l.b[0] - l.a[0]) - (l.b[1] - l.a[1])).abs() < EPS);
        assert!([l.a, l.b].iter().all(|p| p[0].abs() <= 1.0 + EPS && p[1].abs() <= 1.0 + EPS));
    }
    // Edit only: the kill volume still has no play form.
    assert!(Kind::Volume(Volume::Kill, cube).mesh_in(Form::Play, [1.0; 3]).is_empty());
}

/// Pips go with a team, in the edit form only, and never on a kind of one
/// fixed colour.
#[test]
fn team_pips_count_the_team_in_the_edit_form() {
    let palette = Palette::default();
    let hill = Marker::new(Kind::Hill(Area::default()), Some(2));
    let edit = hill.mesh_in(Form::Edit, &palette);
    let bare = hill.kind.mesh_in(Form::Edit, hill.colour(&palette));
    assert_eq!(edit.tris.len(), bare.tris.len() + 2 * 3);
    assert_eq!(
        hill.mesh_in(Form::Play, &palette),
        hill.kind.mesh_in(Form::Play, hill.colour(&palette))
    );
    assert!(Marker::new(Kind::Hill(Area::default()), None).pips([1.0; 3]).is_empty());
    assert!(Marker::new(Kind::TeleporterSender, Some(2)).pips([1.0; 3]).is_empty());
    assert!(Marker::new(Kind::Spawn(SpawnUse::Respawn), Some(9)).pips([1.0; 3]).is_empty());
}
