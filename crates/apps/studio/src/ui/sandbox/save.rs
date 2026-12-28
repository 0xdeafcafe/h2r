//! Personal designs stay with this installation. The package mixer stores
//! source IDs separately and cannot include a weapon's bitmap.
use super::GAMES;
use crate::App;
use hud_edit::{HudSession, WidgetKind};
use workspace::hud_design::{Design, Designs, Fit, Mask, Picture, Piece};

pub(super) fn restore(app: &mut App) -> Result<(), String> {
    let saved = Designs::read(&app.tags_root())?;
    let d = &mut app.sandbox_design;
    for (i, id) in GAMES.into_iter().enumerate() {
        let Some(design) = saved.0.get(id) else {
            continue;
        };
        for (path, picture) in &design.pictures {
            let Some(row) = d.weapons.rows.iter().find(|row| &row.path == path) else {
                continue;
            };
            d.weapons.fits.entry((row.game, path.clone())).or_default()[i] = picture.fit.clone();
            if let Some(mask) = &picture.own {
                if mask.width.checked_mul(mask.height) != Some(mask.alpha.len())
                    || mask.alpha.is_empty()
                    || mask.width > 4096
                    || mask.height > 4096
                {
                    return Err("The saved picture dimensions are invalid".into());
                }
                let img =
                    image::RgbaImage::from_fn(mask.width as u32, mask.height as u32, |x, y| {
                        image::Rgba([
                            255,
                            255,
                            255,
                            mask.alpha[y as usize * mask.width + x as usize],
                        ])
                    });
                d.art.own.insert(path.clone(), img);
            }
        }
    }
    Ok(())
}

fn capture(design: &mut Design, session: &HudSession) -> Result<(), String> {
    for id in session.edited() {
        let hud = session.hud_by(id).ok_or("Open the edited HUD first")?;
        let pieces = design.panels.entry(hud.name.clone()).or_default();
        for w in hud.widgets.iter().filter(|w| w.is_dirty()) {
            let text = w.key.kind == WidgetKind::Text;
            let index = w.key.index;
            if !pieces.iter().any(|p| p.text == text && p.index == index) {
                pieces.push(Piece {
                    text,
                    index,
                    name: w.name.clone(),
                    ..Piece::default()
                });
            }
            let p = pieces
                .iter_mut()
                .find(|p| p.text == text && p.index == index)
                .unwrap();
            if p.name != w.name {
                return Err("The source HUD has changed. Open the updated panel.".into());
            }
            for (at, (&before, &after)) in w.original.iter().zip(&w.bytes).enumerate() {
                if before == after {
                    continue;
                }
                if (4..0x20).contains(&at)
                    || (if text { 0x2c..0x4c } else { 0x30..0x58 }).contains(&at)
                    || (!text && (0x60..0x64).contains(&at))
                {
                    p.changes.insert(at, after);
                } else if text && (0x28..0x2c).contains(&at) {
                    p.string = Some(session.string(w.string()).ok_or("The copied text has no key")?);
                } else if (0x20..if text { 0x28 } else { 0x30 }).contains(&at) {
                    let offset = at & !7;
                    p.references
                        .insert(offset, w.reference(offset).map(|id| session.tag_name(id)));
                } else {
                    return Err("An animation or string change needs its source tag".into());
                }
            }
        }
    }
    Ok(())
}

pub(crate) fn save(app: &mut App) -> Result<(), String> {
    super::mixer::save(app)?;
    let root = app.tags_root();
    let mut saved = Designs::read(&root)?;
    let d = &mut app.sandbox_design;
    // Rebuild deltas against the original snapshot, including when undo
    // returns a widget to its unedited value after an earlier Save.
    let base = d.saved_base.get_or_insert_with(|| {
        let mut initial = saved.clone();
        for design in initial.0.values_mut() {
            design.pictures.clear();
        }
        initial
    });
    for (game, id) in GAMES.into_iter().enumerate() {
        let design = saved.0.entry(id.into()).or_default();
        design.panels = base.0.get(id).map(|d| d.panels.clone()).unwrap_or_default();
        for row in &d.weapons.rows {
            let fit = d
                .weapons
                .fits
                .get(&(row.game, row.path.clone()))
                .map(|f| f[game].clone())
                .unwrap_or_default();
            if fit == Fit::default() {
                design.pictures.remove(&row.path);
                continue;
            }
            let own = match fit.source.as_str() {
                "own" => {
                    let img = d
                        .art
                        .own
                        .get(&row.path)
                        .ok_or("Choose a local PNG before saving")?;
                    Some(Mask {
                        width: img.width() as usize,
                        height: img.height() as usize,
                        alpha: img.pixels().map(|p| p[3]).collect(),
                    })
                }
                "game" => {
                    workspace::hud_arsenal::authored(&root, &row.path)?;
                    None
                }
                "model" => None,
                _ => return Err("Choose a picture source".into()),
            };
            design
                .pictures
                .insert(row.path.clone(), Picture { fit, own });
        }
        for (request, old) in &d.retained {
            if request.hud().as_deref() == Some(id) {
                capture(design, &old.session)?;
            }
        }
        if let Some(current) = &d.sessions[game] {
            capture(design, current)?;
        }
    }
    saved.save(&root)?;
    d.live = Default::default();
    d.mark_saved();
    Ok(())
}

#[test]
fn an_edited_hud_is_unsaved_work_until_it_is_saved() {
    let (bytes, unit, _, _) = hud_edit::fixture::build();
    let src = scenario_edit::MapSource {
        bytes: Some(bytes.into()),
        ..scenario_edit::MapSource::file("hudtest.map")
    };
    let mut s = HudSession::open_with(src, "Fixture", None).unwrap();
    s.select(unit).unwrap();
    let key = s.hud().unwrap().widgets[0].key;
    let mut app = App::new();
    app.sandbox_design.sessions[1] = Some(s);
    assert!(app.sandbox_design.unsaved().is_empty());
    let session = app.sandbox_design.sessions[1].as_mut().unwrap();
    session.move_to(key, hud_edit::Mode::Full, (13, -42), false).unwrap();
    assert_eq!(app.sandbox_design.unsaved(), ["Halo 2"]);
    assert!(app.dirty_names().contains(&"HUD · Halo 2".to_owned()));
    app.sandbox_design.mark_saved();
    assert!(app.sandbox_design.unsaved().is_empty());
    // Undo still works, and what it leaves is not what was saved.
    let session = app.sandbox_design.sessions[1].as_mut().unwrap();
    let starred = |session: &HudSession| {
        let hud = session.hud().unwrap();
        hud.widgets.iter().any(|widget| session.is_unsaved(hud.id, widget))
    };
    assert!(!starred(session), "a saved piece has no star");
    assert!(session.can_undo());
    session.undo();
    assert!(starred(session));
    assert_eq!(app.sandbox_design.unsaved(), ["Halo 2"]);
}

#[test]
fn changed_widget_saves_values_without_map_addresses() {
    let (bytes, unit, _, _) = hud_edit::fixture::build();
    let src = scenario_edit::MapSource {
        bytes: Some(bytes.into()),
        ..scenario_edit::MapSource::file("hudtest.map")
    };
    let mut s = HudSession::open_with(src, "Fixture", None).unwrap();
    s.select(unit).unwrap();
    let key = s.hud().unwrap().widgets[0].key;
    s.move_to(key, hud_edit::Mode::Full, (13, -42), false)
        .unwrap();
    let mut design = Design::default();
    capture(&mut design, &s).unwrap();
    let p = &design.panels.values().next().unwrap()[0];
    assert!(p.references.is_empty());
    assert!(!p.changes.is_empty());
}
