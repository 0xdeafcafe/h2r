//! The stage's background behind lockout's Master Chief (docs/apps/studio/
//! pose-studio.md, "Background"): `pose.render` over each kind by the
//! game's renderer (`chief-bg-studio.png`, `chief-bg-studio-no-shadow.png`,
//! `chief-bg-colour.png`, `chief-bg-transparent.png`), `pose.background`
//! setting and answering, and the Look tab's Background card on the page
//! at 1440 and 1100 wide for Studio and Colour, and at 1440 for Transparent:
//! `pose-look-background-<kind>-<width>.png`. Every picture is written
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
    let unshadowed = api.call(app, studio_proto::method::POSE_BACKGROUND, serde_json::json!({"shadow": 0.0}));
    let no_shadow = render_over(app, &mut api, "chief-bg-studio-no-shadow", "game", "studio");
    let green = api.call(app, studio_proto::method::POSE_BACKGROUND, serde_json::json!({"shadow": 0.6, "colour": "green"}));
    let colour = render_over(app, &mut api, "chief-bg-colour", "game", "colour");
    let transparent = render_over(app, &mut api, "chief-bg-transparent", "game", "transparent");
    let refused = api.call(app, studio_proto::method::POSE_BACKGROUND, serde_json::json!({"kind": "sky"}));
    let read = |v: &serde_json::Value| crate::play::vr::read_png(v["png"].as_str().unwrap_or_default()).ok();

    // The card on the page, each kind at its widths.
    drop(h);
    let mut cards = Vec::new();
    for (kind, size) in [
        (Kind::Studio, [1440.0, 900.0]),
        (Kind::Studio, [1100.0, 760.0]),
        (Kind::Colour, [1440.0, 900.0]),
        (Kind::Colour, [1100.0, 760.0]),
        (Kind::Transparent, [1440.0, 900.0]),
    ] {
        let Some(mut h) = super::super::gate::renderer(size, 1.0) else {
            return;
        };
        app.pose.panels.right = RightTab::Look;
        app.pose.background.kind = kind;
        // The new window's stage loads Chief again.
        app.pose.shown = Default::default();
        until_game(&mut h, app, "the card's shot");
        let name = format!("pose-look-background-{}-{}", kind.name(), size[0] as u32);
        shot(&mut h, app, &name);
        let tabs = h.scene.items.iter().any(|i| i.label.contains("pose-background-kind"));
        let chips = h.scene.items.iter().filter(|i| i.label.contains("pose-background-chip-")).count();
        eprintln!("{name}: kind switch {tabs}, {chips} chips");
        cards.push((name, kind, tabs, chips));
    }

    // The checks, every picture written.
    for (name, got) in [("studio", &studio), ("no shadow", &no_shadow), ("colour", &colour), ("transparent", &transparent)] {
        assert_eq!(got["quality"], "game", "{name}: {got}");
    }
    let first = first.expect("pose.background");
    assert_eq!(first["kind"], "studio", "the stage starts on the studio sweep: {first}");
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
    // Each kind's picture holds as much of Chief (counted on the frame as
    // drawn, the background left out).
    let counts: Vec<u64> = [&studio, &colour, &transparent].iter().map(|g| g["covered"].as_u64().unwrap_or(0)).collect();
    let (lo, hi) = (counts.iter().min().copied().unwrap_or(0), counts.iter().max().copied().unwrap_or(0));
    assert!(lo > 0 && hi - lo <= hi / 10, "Chief covers as much over each background: {counts:?}");
    for (name, kind, tabs, chips) in &cards {
        assert!(*tabs, "{name}: the Background card draws its kind switch");
        if *kind == Kind::Colour {
            eprintln!("{name}: {chips} chip items seen");
        }
    }
    drop(turn_lock);
}
