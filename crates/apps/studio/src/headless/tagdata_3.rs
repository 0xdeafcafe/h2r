//! Real Tag data lists. Drive navigation and the shown element through
//! the same API as Studio, then capture before checking the frame.
use super::tagdata_1::{disc_map, find_tag};
use super::*;
use crate::app::frame::{Link, Scope};
use crate::app::{Action, Doc, tag_structure};
use crate::script::Button;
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
            let list = list_key(app, id, field)?;
            h.step(app, &Step::Hover(format!("##{list}-tool-0")))?;
        }
        Ok(())
    }

    /// The rows of the list's entries that were drawn, in order.
    fn entries(h: &Headless, list: &str) -> Vec<(u32, [f32; 4])> {
        let prefix = format!("###{list}-");
        h.scene.items.iter().filter_map(|i| {
            let (_, n) = i.label.rsplit_once(&prefix)?;
            Some((n.parse().ok()?, i.rect))
        }).collect()
    }

    fn check(self, h: &mut Headless, app: &mut App, id: TagId, picture: &Path) -> Result<()> {
        let field = self.field();
        let key = list_key(app, id, field)?;
        let (rect, _) = h.scene.find(&format!("##{key}-tool-0"))?;
        let form = app.tag_views.live.drawn.form.ok_or_else(|| anyhow!("no form"))?;
        anyhow::ensure!(rect[1] >= form[1] && rect[3] <= form[3], "Add outside the form: {rect:?} in {form:?}");
        let shown = &app.tag_fields.form;
        anyhow::ensure!(shown.is_open(id, field) == (self != Self::Empty), "wrong fold");
        let list = tag_structure::list(app.shown_tags(), id, field).map_err(anyhow::Error::msg)?;
        eprintln!("{self:?} {:?} {field} ({} elements)", app.tags.tag(id).map(|t| &t.name), list.count);
        match self {
            Self::Behavior | Self::Leaves | Self::SecondTab => {
                let pick = format!("###{key}-pick");
                h.scene.find(&pick)?;
                let rows = Self::entries(h, &key);
                if h.scene.find(&format!("##{key}-width")).is_ok() {
                    anyhow::ensure!(list.count <= 40, "a long list must use the title picker");
                    let name = format!("##{key}-rows");
                    let pane = h.scene.windows.iter().find(|w| w.name.contains(&name))
                        .ok_or_else(|| anyhow!("no side list {key}"))?;
                    let pitch = crate::ui::kit::tokens::size::row();
                    let capacity = ((pane.rect[3] - pane.rect[1]) / pitch).round() as u32;
                    let expected = list.count.min(capacity);
                    anyhow::ensure!(expected > 0 && rows.iter().map(|r| r.0).eq(0..expected),
                        "expected entries 0 through {}: {rows:?}", expected.saturating_sub(1));
                    for pair in rows.windows(2) {
                        let step = pair[1].1[1] - pair[0].1[1];
                        anyhow::ensure!((step - pitch).abs() < 0.5, "row pitch {step}: {rows:?}");
                    }
                } else {
                    anyhow::ensure!(rows.is_empty(), "closed title picker drew entries: {rows:?}");
                }
                let selected = u32::from(self == Self::SecondTab);
                anyhow::ensure!(shown.element(id, field) == selected, "wrong entry");
                let fields = format!("{field}[{selected}].");
                anyhow::ensure!(h.studio.tags.panel.drawn.iter().any(|d| d.path.starts_with(&fields)), "wrong fields");
                if rows.is_empty() {
                    h.step(app, &Step::Click(pick, Button::Left))?;
                    let search = format!("##{key}-find");
                    h.scene.find(&search)?;
                    let next = 1 - selected;
                    h.step(app, &Step::Type(next.to_string()))?;
                    let entry = format!("###{key}-{next}");
                    h.screenshot(app, 4, &picture.with_extension("picker.png"))?;
                    h.step(app, &Step::Click(entry, Button::Left))?;
                    anyhow::ensure!(app.tag_fields.form.element(id, field) == next, "picker did not select entry {next}");
                    anyhow::ensure!(h.scene.find(&search).is_err(), "picker stayed open");
                }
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

pub(super) fn list_key(app: &App, tag: TagId, field: &str) -> Result<String> {
    let list = tag_structure::list(app.shown_tags(), tag, field).map_err(anyhow::Error::msg)?;
    Ok(format!("list-{:x}-{:x}", tag.0, list.pair))
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn disc_tag_data_lists() -> Result<()> {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let iso = super::cine_shots::disc().ok_or_else(|| anyhow!("missing disc/halo2.iso or H2_DISC"))?;
    let out = std::env::var_os("RUSH_KEEP").map(std::path::PathBuf::from)
        .unwrap_or_else(super::frame_shots::out_dir).join("tagdata-3");
    std::fs::create_dir_all(&out)?;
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
                if let Err(e) = prepared.and(saved).and_then(|_| shot.check(&mut h, &mut app, id, &path)) {
                    failures.push(format!("{}: {e:#}", path.display()));
                }
            }
        }
        if pending.is_empty() {
            break;
        }
    }
    for shot in pending {
        failures.push(format!("missing retail list for {shot:?}"));
    }
    eprintln!("Tag data list shots in {}", out.display());
    anyhow::ensure!(failures.is_empty(), "{}", failures.join("\n"));
    Ok(())
}
