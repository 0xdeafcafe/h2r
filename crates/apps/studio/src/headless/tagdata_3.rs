//! Real Tag data lists. Drive navigation and the shown element through
//! the same API as Studio, then capture before checking the frame.
use super::tagdata_1::{disc_map, find_tag};
use super::*;
use crate::app::frame::{Link, Scope};
use crate::app::{Action, Doc, tag_structure};
use map::{FourCC, TagId};
use serde_json::json;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Shot {
    Behavior,
    SecondTab,
    Empty,
    Full,
    Leaves,
}

impl Shot {
    fn field(self) -> &'static str {
        match self {
            Self::Behavior => "behavior_list",
            Self::SecondTab => "first_person",
            Self::Empty => "special_movement",
            Self::Full | Self::Leaves => "structure_leaves",
        }
    }

    fn find(self, app: &App) -> Option<TagId> {
        let id = match self {
            Self::Behavior | Self::Empty => find_tag(app, *b"styl", r"ai\all")?,
            Self::SecondTab => find_tag(app, *b"weap", "sniper_rifle")?,
            Self::Full | Self::Leaves => app.tags.tags().iter().find(|t| {
                t.group == FourCC(*b"sbsp")
                    && tag_structure::list(&app.tags, t.id, self.field()).is_ok_and(|l| l.count >= 9)
            })?.id,
        };
        let list = tag_structure::list(&app.tags, id, self.field()).ok()?;
        let fits = match self {
            Self::Behavior | Self::Leaves => list.count >= 9,
            Self::SecondTab => list.count == 2,
            Self::Empty => list.count == 0,
            Self::Full => tag_structure::is_full(&app.tags, id, &list),
        };
        fits.then_some(id)
    }

    fn prepare(self, h: &mut Headless, app: &mut App, id: TagId) -> Result<()> {
        let address = app.tag_address(id).ok_or_else(|| anyhow!("no address for {id:?}"))?;
        app.frame.world_beside = Some(false);
        app.frame.chain.restore(None);
        app.frame.chain.hop(Link { address, lens: "data".into(), selection: None, scope: Scope::Everywhere });
        h.frames(app, 3)?;
        if app.front_doc() != Some(Doc::Tag(id)) {
            app.dispatch(Action::OpenDoc(Doc::Tag(id)));
            h.frames(app, 3)?;
        }
        let field = self.field();
        let mut api = crate::api::Api::new();
        api.call(app, "tag.view", json!({"tag": id.0, "tab": "data", "field": field}))
            .map_err(|e| anyhow!("tag.view: {e:?}"))?;
        let mut params = json!({"tag": id.0, "all": "closed", "close": [field]});
        if self != Self::Empty {
            params["element"] = json!({"path": field, "index": u32::from(self == Self::SecondTab)});
        }
        api.call(app, "tag.form", params).map_err(|e| anyhow!("tag.form: {e:?}"))?;
        h.frames(app, 8)?;
        if self == Self::Full {
            let rect = self.add_rect(h)?;
            let (x, y) = ((rect[0] + rect[2]) * 0.5, (rect[1] + rect[3]) * 0.5);
            h.step(app, &Step::Hover(format!("{x},{y}")))?;
        }
        Ok(())
    }

    fn add_rect(self, h: &Headless) -> Result<[f32; 4]> {
        let panel = &h.studio.tags.panel;
        let row = panel.drawn.iter().position(|d| d.path == self.field()).ok_or_else(|| anyhow!("no list head"))?;
        let top = panel.drawn_y[row];
        h.scene.items.iter().find(|i| {
            i.label.ends_with("###block-add") && (i.rect[1] - top).abs() < 5.0
        }).map(|i| i.rect).ok_or_else(|| anyhow!("missing Add at {top}"))
    }

    fn check(self, h: &Headless, app: &App, id: TagId) -> Result<()> {
        let field = self.field();
        let rect = self.add_rect(h)?;
        let form = app.tag_views.live.drawn.form.ok_or_else(|| anyhow!("no form"))?;
        anyhow::ensure!(rect[1] >= form[1] && rect[3] <= form[3], "Add outside the form: {rect:?} in {form:?}");
        let shown = &app.tag_fields.form;
        anyhow::ensure!(shown.is_open(id, field) == (self != Self::Empty), "wrong fold");
        let list = tag_structure::list(&app.tags, id, field).map_err(anyhow::Error::msg)?;
        eprintln!("{self:?} {:?} {field} ({} elements)", app.tags.tag(id).map(|t| &t.name), list.count);
        match self {
            Self::Behavior | Self::Leaves => {
                for label in ["##table-filter", "##grip0", "##element-more-0", "##cell0-0"] {
                    h.scene.find(label)?;
                }
                let dots = |i| h.scene.find(&format!("##element-more-{i}")).map(|(r, _)| r);
                // The form's pitch: a row's hit boxes sit level with its wells.
                let pitch = dots(1)?[1] - dots(0)?[1];
                if (pitch - 26.0).abs() >= 0.5 {
                    let (top, bottom) = (dots(0)?[1] - 20.0, dots(1)?[1]);
                    let in_row: Vec<String> = h
                        .scene
                        .items
                        .iter()
                        .filter(|i| i.rect[1] >= top && i.rect[1] < bottom && i.window.contains("##element-table"))
                        .map(|i| format!("{:?} at {:?}", i.label, i.rect))
                        .collect();
                    anyhow::bail!("table pitch {pitch}: the first row drew {}", in_row.join(" | "));
                }
            }
            Self::SecondTab => {
                anyhow::ensure!(shown.element(id, field) == 1, "wrong tab");
                for label in ["###strip1", "Duplicate###block-duplicate", "Delete###block-delete"] {
                    h.scene.find(label)?;
                }
                anyhow::ensure!(h.studio.tags.panel.drawn.iter().any(|d| d.path.starts_with("first_person[1].")), "wrong fields");
            }
            Self::Full => {
                anyhow::ensure!(tag_structure::is_full(&app.tags, id, &list), "can still grow");
                anyhow::ensure!(h.scene.windows.iter().any(|w| w.name.starts_with("##Tooltip")), "missing full-list tooltip");
            }
            Self::Empty => anyhow::ensure!(list.count == 0, "expected an empty list"),
        }
        Ok(())
    }
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn disc_tag_data_lists() -> Result<()> {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let iso = super::cine_shots::disc().ok_or_else(|| anyhow!("missing disc/halo2.iso or H2_DISC"))?;
    let out = std::env::var_os("RUSH_KEEP").map(std::path::PathBuf::from)
        .unwrap_or_else(super::frame_shots::out_dir).join("tagdata-3");
    std::fs::create_dir_all(&out)?;
    crate::probe::want(vec!["##table-filter".into(), "##cell0-0".into()]);
    let mut pending = vec![Shot::Behavior, Shot::SecondTab, Shot::Empty, Shot::Leaves, Shot::Full];
    let mut failures = Vec::new();
    for map in ["burial_mounds", "03a_oldmombasa", "01b_spacestation", "lockout", "05a_deltaapproach"] {
        let (_temp, mut app) = disc_map(&iso, map);
        let mut found = Vec::new();
        pending.retain(|&shot| {
            if let Some(id) = shot.find(&app) {
                found.push((shot, id));
                false
            } else {
                true
            }
        });
        if found.is_empty() {
            continue;
        }
        for [w, height] in [[1440, 900], [1100, 800]] {
            let mut h = match Headless::new([w as f32, height as f32], 1.0) {
                Ok(h) => h,
                Err(e) => {
                    failures.push(format!("{map} {w}: {e:#}"));
                    continue;
                }
            };
            if let Err(e) = h.frames(&mut app, 4) {
                failures.push(format!("{map} {w}: {e:#}"));
            }
            for &(shot, id) in &found {
                let path = out.join(format!("{map}-{shot:?}-{w}x{height}.png"));
                let prepared = shot.prepare(&mut h, &mut app, id);
                let saved = h.screenshot(&mut app, 4, &path);
                if let Err(e) = prepared.and(saved).and_then(|_| shot.check(&h, &app, id)) {
                    failures.push(format!("{}: {e:#}", path.display()));
                }
            }
        }
        if pending.is_empty() {
            break;
        }
    }
    crate::probe::want(Vec::new());
    for shot in pending {
        failures.push(format!("missing retail list for {shot:?}"));
    }
    eprintln!("Tag data list shots in {}", out.display());
    anyhow::ensure!(failures.is_empty(), "{}", failures.join("\n"));
    Ok(())
}
