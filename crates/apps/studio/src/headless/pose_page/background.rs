//! The stage's background behind lockout's Master Chief (docs/apps/studio/
//! pose-studio.md, "Background"): `pose.render` over each kind by the
//! game's renderer (`chief-bg-studio.png`, `chief-bg-studio-no-shadow.png`,
//! `chief-bg-colour.png`, `chief-bg-transparent.png`, `chief-bg-sky-lockout.png`,
//! `chief-bg-sky-coagulation.png`, lockout's sky from the front, side and
//! back `chief-bg-sky-lockout-<view>.png`), `pose.background` and `pose.skies`
//! setting and answering, and the Light and background pane's Background card on the page
//! at 1440 and 1100 wide for Studio, Colour and Sky, and at 1440 for
//! Transparent (and the Studio with its floor off, `-no-floor`):
//! `pose-look-background-<kind>-<width>.png`, with the map
//! picker `pose-look-background-skies-1440.png`. Every picture is written
//! before any check, so a failing run still leaves them all.
use super::*;
use crate::app::pose_background::{CHIPS, Kind};

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn disc_pose_backgrounds_behind_master_chief() {
    let turn_lock = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = crate::app::shell_tests::Temp::new("pose-background");
    let Some(mut h) = super::super::gate::renderer([1440.0, 900.0], 1.0) else {
        return;
    };
    let mut app = on_lockout(&t, &mut h, true);
    let app = &mut app;
    until(&mut h, app, "the first open's pick", |a| a.pose.character.is_some());
    assert!(app.pose.character.as_ref().unwrap().name.contains("masterchief"));
    app.pose_reset(None).unwrap();
    until_game(&mut h, app, "Master Chief");

    // pose.render over each kind; the Colour the green chip, set through
    // pose.background, as is the shadow-less sweep.
    let mut api = crate::api::Api::new();
    let first = api.call(app, studio_proto::method::POSE_BACKGROUND, serde_json::json!({}));
    let studio = render_over(app, &mut api, "chief-bg-studio", "game", "studio");
    let unshadowed = api.call(app, studio_proto::method::POSE_BACKGROUND, serde_json::json!({"kind": "studio", "shadow": 0.0}));
    let no_shadow = render_over(app, &mut api, "chief-bg-studio-no-shadow", "game", "studio");
    let green = api.call(app, studio_proto::method::POSE_BACKGROUND, serde_json::json!({"shadow": 0.6, "colour": "green"}));
    let colour = render_over(app, &mut api, "chief-bg-colour", "game", "colour");
    let transparent = render_over(app, &mut api, "chief-bg-transparent", "game", "transparent");
    // The Sky: the character's own map's (lockout), then Coagulation's.
    let own_sky = api.call(app, studio_proto::method::POSE_BACKGROUND, serde_json::json!({"sky": null}));
    let sky_lockout = render_over(app, &mut api, "chief-bg-sky-lockout", "game", "sky");
    // Lockout's sky from the front, the side and the back too: whether
    // what it leaves undrawn stands in the world or follows the view.
    let lockout_views: Vec<(&str, serde_json::Value)> = ["front", "side", "back"]
        .into_iter()
        .map(|v| {
            let path = super::super::frame_shots::out_dir().join("pose").join(format!("chief-bg-sky-lockout-{v}.png"));
            let params = serde_json::json!({"path": path.display().to_string(), "size": [640, 640], "view": v, "background": "sky"});
            let got = api.call(app, studio_proto::method::POSE_RENDER, params).expect("pose.render");
            (v, got)
        })
        .collect();
    let picked = api.call(app, studio_proto::method::POSE_BACKGROUND, serde_json::json!({"sky": "coagulation"}));
    let sky_coagulation = render_over(app, &mut api, "chief-bg-sky-coagulation", "game", "sky");
    let skies = api.call(app, studio_proto::method::POSE_SKIES, serde_json::json!({}));
    let bad_sky = api.call(app, studio_proto::method::POSE_BACKGROUND, serde_json::json!({"sky": "nowhere"}));
    let refused = api.call(app, studio_proto::method::POSE_BACKGROUND, serde_json::json!({"kind": "space"}));
    let read = |v: &serde_json::Value| crate::play::vr::read_png(v["png"].as_str().unwrap_or_default()).ok();

    // The card on the page, each kind at its widths.
    drop(h);
    let mut cards = Vec::new();
    // The floor-off Studio (its swatch and Shadow dimmed in place) too.
    for (kind, size, floor) in [
        (Kind::Grid, [1100.0, 760.0], true),
        (Kind::Studio, [1440.0, 900.0], true),
        (Kind::Studio, [1100.0, 760.0], true),
        (Kind::Studio, [1440.0, 900.0], false),
        (Kind::Studio, [1100.0, 760.0], false),
        (Kind::Colour, [1440.0, 900.0], true),
        (Kind::Colour, [1100.0, 760.0], true),
        (Kind::Transparent, [1440.0, 900.0], true),
        (Kind::Sky, [1440.0, 900.0], true),
        (Kind::Sky, [1100.0, 760.0], true),
    ] {
        let Some(mut h) = super::super::gate::renderer(size, 1.0) else {
            return;
        };
        app.pose.asked = Some(RigPane::Setting);
        app.pose.background.kind = kind;
        app.pose.background.sweep.floor_shown = floor;
        // The new window's stage loads Chief again.
        app.pose.shown = Default::default();
        until_game(&mut h, app, "the card's shot");
        // The sky loads off the UI thread: the card's line says so until it is in.
        for _ in 0..3000 {
            if h.studio.pose_sky_line().is_none() {
                break;
            }
            h.frames(app, 1).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        h.frames(app, 4).unwrap();
        let name = format!("pose-look-background-{}{}-{}", kind.name(), if floor { "" } else { "-no-floor" }, size[0] as u32);
        shot(&mut h, app, &name);
        if kind == Kind::Sky && size[0] > 1400.0 {
            // The map picker over the page.
            app.pose.skies.open = true;
            h.frames(app, 3).unwrap();
            shot(&mut h, app, "pose-look-background-skies-1440");
            app.pose.skies.open = false;
        }
        let sky_line = h.studio.pose_sky_line().map(str::to_owned);
        let tabs = h.scene.items.iter().any(|i| i.label.contains("pose-background-kind"));
        let chips = h.scene.items.iter().filter(|i| i.label.contains("pose-background-chip-")).count();
        eprintln!("{name}: kind switch {tabs}, {chips} chips");
        cards.push((name, kind, tabs, chips, sky_line));
    }

    // The checks, every picture written.
    for (name, got) in [("studio", &studio), ("no shadow", &no_shadow), ("colour", &colour), ("transparent", &transparent)] {
        assert_eq!(got["quality"], "game", "{name}: {got}");
    }
    let first = first.expect("pose.background");
    assert_eq!(first["kind"], "grid", "the stage starts on the shared preview grid: {first}");
    assert_eq!(unshadowed.expect("shadow 0")["shadow"], 0.0);
    let green = green.expect("green");
    assert_eq!((green["chip"].as_str(), green["kind"].as_str()), (Some("green"), Some("studio")), "the colour is kept for the Colour kind: {green}");
    assert!(refused.is_err(), "an unknown kind is refused: {refused:?}");

    let at = |rgba: &[u8], w: u32, x: u32, y: u32| {
        let k = ((y * w + x) * 4) as usize;
        [rgba[k], rgba[k + 1], rgba[k + 2], rgba[k + 3]]
    };
    let luma = |p: [u8; 4]| 0.299 * f32::from(p[0]) + 0.587 * f32::from(p[1]) + 0.114 * f32::from(p[2]);
    // The sweep: the backdrop's colour at the top, the lighter floor at the
    // bottom corners, every pixel opaque.
    let ([w, hh], sweep) = read(&studio).expect("the studio picture");
    let (top, corner) = (at(&sweep, w, 0, 0), at(&sweep, w, 0, hh - 1));
    eprintln!("sweep: top {top:?}, bottom corner {corner:?}");
    assert!(luma(corner) > luma(top) + 20.0, "the floor is lighter than the backdrop: top {top:?}, bottom {corner:?}");
    assert!(sweep.chunks_exact(4).all(|p| p[3] == 255), "the studio picture is opaque");
    // The contact shadow darkens the floor under the feet, nowhere lighter.
    let (_, bare) = read(&no_shadow).expect("the shadow-less picture");
    let (mut darker, mut lighter) = (0usize, 0usize);
    for (a, b) in sweep.chunks_exact(4).zip(bare.chunks_exact(4)) {
        let (la, lb) = (luma([a[0], a[1], a[2], 255]), luma([b[0], b[1], b[2], 255]));
        darker += usize::from(la + 3.0 < lb);
        lighter += usize::from(la > lb + 3.0);
    }
    eprintln!("contact shadow: {darker} pixels darker, {lighter} lighter");
    assert!(darker > 400, "the contact shadow darkens the floor: {darker} pixels");
    assert!(lighter * 20 < darker, "the shadow only darkens: {lighter} lighter, {darker} darker");
    // The Colour: the green chip where Chief is not.
    let ([w, _], flat) = read(&colour).expect("the colour picture");
    let g = CHIPS.iter().find(|c| c.0 == "green").unwrap().2.map(|v| (v * 255.0).round() as u8);
    let corner = at(&flat, w, 0, 0);
    assert!(corner[..3].iter().zip(&g).all(|(a, b)| a.abs_diff(*b) <= 2), "the background is the green chip: {corner:?}, {g:?}");
    // Transparent: alpha 0 around Chief, Chief opaque.
    let ([w, _], clear) = read(&transparent).expect("the transparent picture");
    let none = clear.chunks_exact(4).filter(|p| p[3] == 0).count();
    let solid = clear.chunks_exact(4).filter(|p| p[3] == 255).count();
    let total = clear.len() / 4;
    let covered = transparent["covered"].as_u64().unwrap_or(0) as usize;
    eprintln!("transparent: {none} clear, {solid} opaque of {total}; covered {covered}");
    assert_eq!(at(&clear, w, 0, 0)[3], 0, "the corner is clear");
    assert!(none * 10 > total * 3, "most of the frame is clear: {none} of {total}");
    assert!(solid * 2 > covered, "Chief is opaque: {solid} opaque pixels, {covered} covered");
    // The skies: by the game's renderer with nothing of the sky left out,
    // around Chief (as much of him as over the colour), unlike the flat
    // colour and unlike each other.
    let (own_sky, picked, skies) = (own_sky.expect("own sky"), picked.expect("coagulation"), skies.expect("pose.skies"));
    assert_eq!((own_sky["sky"].as_str(), own_sky["sky_picked"].as_bool()), (Some("lockout"), Some(false)), "the character's own map's sky: {own_sky}");
    assert_eq!((picked["sky"].as_str(), picked["sky_picked"].as_bool()), (Some("coagulation"), Some(true)), "{picked}");
    assert!(bad_sky.is_err(), "a map the source has not is refused: {bad_sky:?}");
    // Each map by its file name and its title (the level lists' name).
    let rows: Vec<(&str, &str)> = skies["groups"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|g| g["maps"].as_array().into_iter().flatten().filter_map(|m| Some((m["map"].as_str()?, m["title"].as_str()?))))
        .collect();
    let listed: Vec<&str> = rows.iter().map(|(map, _)| *map).collect();
    assert!(rows.iter().all(|(_, title)| !title.is_empty() && !title.contains("own sky")), "{skies}");
    assert!(rows.iter().any(|(map, title)| *map == "coagulation" && title.eq_ignore_ascii_case("coagulation")), "{skies}");
    if !app.halo2_cards_loading() {
        assert!(rows.iter().any(|(map, title)| map.starts_with(|c: char| c.is_ascii_digit()) && !title.eq_ignore_ascii_case(map)), "a campaign map goes by its level's name: {skies}");
    }
    assert!(listed.contains(&"lockout") && listed.contains(&"coagulation") && !listed.iter().any(|m| m.contains("shared")), "{skies}");
    for got in [&sky_lockout, &sky_coagulation] {
        assert_eq!(got["quality"], "game", "{got}");
        assert!(!got["gaps"].to_string().contains("sky:") && !got["notes"].to_string().contains("sky"), "the sky draws whole: {got}");
    }
    let (_, sky_a) = read(&sky_lockout).expect("the lockout sky picture");
    let (_, sky_b) = read(&sky_coagulation).expect("the coagulation sky picture");
    let (over_colour, skies_apart) = (differing(&sky_a, &flat), differing(&sky_a, &sky_b));
    eprintln!("skies: {over_colour} pixels differ from the colour, {skies_apart} between the two skies");
    assert!(over_colour > 640 * 640 / 5, "a sky stands behind Chief: {over_colour} pixels differ from the flat colour");
    assert!(skies_apart > 640 * 640 / 10, "lockout's sky and Coagulation's differ: {skies_apart} pixels");
    // The sky stands around Chief in every direction and from every view:
    // no cell of the frame is black (where the sky's model has no surface
    // the backdrop fills from its edge and its horizon colour, never the
    // stage's dark clear), and nearly every cell is the sky's colour or
    // Chief. Both skies are daylight ones. Left to the sky, its turn is
    // the way that sees most of it.
    for (name, got) in [("lockout", &sky_lockout), ("coagulation", &sky_coagulation)] {
        eprintln!("{name}'s sky drawn from: {}", got["sky"]);
    }
    for (view, got) in &lockout_views {
        if let Some(([w, hh], rgba)) = read(got) {
            let (black, spread) = sky_cells(&rgba, w, hh);
            eprintln!("lockout's sky from the {view}: {black} black cells, {spread:.2} of the cells off the clear; sky {}", got["sky"]);
        }
    }
    for (name, got) in [("lockout", &sky_lockout), ("coagulation", &sky_coagulation)] {
        assert!(got["sky"]["turn_auto"].is_number(), "{name}'s sky has a way it sees most of: {}", got["sky"]);
    }
    for (view, got) in &lockout_views {
        let ([w, hh], rgba) = read(got).expect("the sky picture");
        let (black, spread) = sky_cells(&rgba, w, hh);
        assert!(black == 0 && spread > 0.95, "lockout's sky from the {view}: {black} black cells, {spread:.2} off the clear");
    }
    for (name, got) in [("lockout", &sky_lockout), ("coagulation", &sky_coagulation)] {
        let ([w, hh], rgba) = read(got).expect("the sky picture");
        let (black, spread) = sky_cells(&rgba, w, hh);
        eprintln!("{name}'s sky: {black} black cells, {spread:.2} of the cells off the clear");
        assert!(black == 0, "{name}'s sky leaves no black region: {black} of 256 cells black");
        assert!(spread > 0.95, "{name}'s sky spreads over the frame: {spread:.2} of the cells off the clear");
    }
    // Each kind's picture holds as much of Chief (counted on the frame as
    // drawn, the background left out).
    let counts: Vec<u64> = [&studio, &colour, &transparent, &sky_lockout, &sky_coagulation].iter().map(|g| g["covered"].as_u64().unwrap_or(0)).collect();
    let (lo, hi) = (counts.iter().min().copied().unwrap_or(0), counts.iter().max().copied().unwrap_or(0));
    assert!(lo > 0 && hi - lo <= hi / 10, "Chief covers as much over each background: {counts:?}");
    for (name, kind, tabs, chips, sky_line) in &cards {
        assert!(*tabs, "{name}: the Background card draws its kind switch");
        assert_eq!(*sky_line, None, "{name}: the sky loaded");
        if *kind == Kind::Colour {
            eprintln!("{name}: {chips} chip items seen");
        }
    }
    drop(turn_lock);
}

/// The frame (`w` by `h` RGBA) in 16 by 16 cells: how many are black (nine
/// in ten of their pixels no channel over 24), and what share have a mean
/// colour off the stage's clear (`pose_background::STAGE`) by more than 20
/// in a channel.
pub(super) fn sky_cells(rgba: &[u8], w: u32, h: u32) -> (usize, f32) {
    let clear = crate::app::pose_background::STAGE.map(|c| c * 255.0);
    let (mut black, mut off) = (0usize, 0usize);
    for cy in 0..16 {
        for cx in 0..16 {
            let (mut dark, mut n, mut sum) = (0usize, 0usize, [0.0f32; 3]);
            for y in (cy * h / 16)..((cy + 1) * h / 16) {
                for x in (cx * w / 16)..((cx + 1) * w / 16) {
                    let k = ((y * w + x) * 4) as usize;
                    let p = &rgba[k..k + 3];
                    dark += usize::from(p.iter().all(|&c| c <= 24));
                    n += 1;
                    for i in 0..3 {
                        sum[i] += f32::from(p[i]);
                    }
                }
            }
            let n = n.max(1);
            black += usize::from(dark * 10 >= n * 9);
            off += usize::from((0..3).any(|i| (sum[i] / n as f32 - clear[i]).abs() > 20.0));
        }
    }
    (black, off as f32 / 256.0)
}
