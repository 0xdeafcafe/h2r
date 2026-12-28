//! What grows on the picked layer: its set of small plants, and how thick
//! (`app::plants::layer`).

use dear_imgui_rs::{Key, Ui};
use level_palettes::{Entry, Kind};

use super::super::{land, parts};
use super::Draft;
use crate::app::App;
use crate::app::plants::layer::Grown;
use crate::app::terrain::coat::material_words;
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::{self, Change, TagField, TagHit};
use crate::ui::kit::find;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::Area;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::size;
use crate::ui::shell::Cx;

/// The list's width and height.
const LIST: [f32; 2] = [14.0 * size::ROW, 12.0 * size::MENU_ROW];
/// The most sets listed until something is typed.
const FEW: usize = 40;

type Stands = (usize, (u64, u64, Vec<(usize, usize)>));

#[derive(Default)]
pub(super) struct Grass {
    /// The set picked for a layer that has no plants yet.
    want: Option<(usize, String)>,
    thick: Draft<f32>,
    find: String,
    /// What grows on the layer, until the ground or the plants change.
    read: Option<(Stands, Grown)>,
}

/// The path of the set `DECR:<path>`.
fn path(set: &str) -> &str {
    set.strip_prefix(::content::plants_doc::SET).unwrap_or(set)
}

/// The sets of small plants the disc has that fit what is typed: each its
/// set, its name and the levels it is from.
fn sets(app: &App, typed: &str) -> Vec<(String, String, String)> {
    let typed = typed.trim();
    let Some(catalogue) = app.palettes.known() else { return Vec::new() };
    let fits = |e: &&Entry| e.kind == Kind::Decorator && (typed.is_empty() || find::fits(&format!("{} {}", e.own_name(), e.id()), typed).is_some());
    let row = |e: &Entry| (e.id().trim_start_matches("tag:").to_owned(), e.own_name().to_owned(), catalogue.from(e));
    catalogue.entries.iter().filter(fits).take(FEW).map(row).collect()
}

impl Grass {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, at: usize) -> Result<(), String> {
        let ui = cx.ui;
        let want = self.want.as_ref().filter(|(layer, _)| *layer == at).map(|(_, set)| set.clone());
        let stands = (at, cx.app.layer_plants_key());
        if self.read.as_ref().is_none_or(|(was, _)| *was != stands) {
            let mut grown = cx.app.layer_plants(at, None);
            if grown.set.is_none() {
                grown.set = want;
            }
            self.read = Some((stands, grown));
        }
        let grown = self.read.as_ref().map(|(_, grown)| grown.clone()).unwrap_or_default();
        let refused = cx.app.plants_refusal();
        let off = refused.as_deref().map(|_| "This level's plants cannot be changed here");
        let set = grown.set.clone().unwrap_or_default();
        let tip = Tip::new("Grass blades", "The small plants that grow where this layer lies").note(&set);
        let (mut hit, mut to) = (None, None);
        land::property(ui, "paint-grass", tip, None, |width| {
            let field = TagField {
                id: "paint-grass", tip, icon: Icon::Scenery, path: path(&set), class: "DECR", missing: false, takes: &["DECR"],
                width, change: Change::None, off,
            };
            hit = field.list_named(ui, &material_words(path(&set)), || to = self.rows(cx, &set));
        });
        let mut asked = Ok(());
        match hit {
            Some(TagHit::Open) => parts::open_tag(cx, path(&set), Some(*b"DECR")),
            Some(TagHit::Clear) => {
                self.want = None;
                asked = self.grow(cx.app, at, &grown, None, 0.0);
            }
            Some(TagHit::Drop(path)) => to = Some(format!("DECR:{path}")),
            Some(TagHit::Pick) | None => {}
        }
        if let Some(to) = to.filter(|to| !to.eq_ignore_ascii_case(&set)) {
            // One of another level comes in with what it needs.
            asked = cx.app.bring_named(&format!("tag:{to}")).map(|_| ());
            if asked.is_ok() {
                self.want = Some((at, to.clone()));
                asked = self.grow(cx.app, at, &grown, Some(&to), grown.thick);
            }
        }
        let none = grown.set.is_none().then_some("Pick the grass blades first");
        let tip = Tip::new("How thick", "How close the plants stand. The brush's usual is 50%");
        let thick = self.thick.show(ui, &(grown.thick * 100.0).round(), |v| {
            land::number(ui, "paint-grass-thick", tip, 0.0, v, |n| n.ends([0.0, 100.0]).step(0.5, 0).unit("%").off(off.or(none)))
        });
        if let Some(thick) = thick {
            self.want = grown.set.clone().map(|set| (at, set));
            asked = asked.and(self.grow(cx.app, at, &grown, grown.set.as_deref(), thick / 100.0));
        }
        asked
    }

    /// Grows `to` in place of what grows there. What was asked for is shown
    /// until something else changes it.
    fn grow(&mut self, app: &mut App, at: usize, was: &Grown, to: Option<&str>, thick: f32) -> Result<(), String> {
        app.layer_grow(at, was.set.as_deref(), to, thick)?;
        self.read = Some(((at, app.layer_plants_key()), Grown { set: to.map(str::to_owned), thick }));
        Ok(())
    }

    /// The sets to pick from. Return picks the first.
    fn rows(&mut self, cx: &mut Cx<'_, '_>, on: &str) -> Option<String> {
        let ui: &Ui = cx.ui;
        let opening = ui.is_window_appearing();
        if opening {
            self.find.clear();
            ui.set_keyboard_focus_here();
        }
        let tip = Tip::new("Find a plant", "By its name or its tag");
        field::search(ui, "paint-grass-find", tip, "Find a plant", &mut self.find, LIST[0]);
        let stand = cx.app.palettes_stand().map(|(catalogue, _)| catalogue.is_some());
        let found = sets(cx.app, &self.find);
        let mut picked = None;
        if !opening && (ui.is_key_pressed(Key::Enter) || ui.is_key_pressed(Key::KeypadEnter)) {
            picked = found.first().map(|(set, ..)| set.clone());
        }
        Area::here(ui, LIST).scroll(ui, "##paint-grass-found", |column| {
            if found.is_empty() {
                column.put(|_| match stand {
                    Ok(true) => menu::group(ui, "No plant by that name"),
                    Ok(false) => menu::group(ui, "Reading the disc's palettes"),
                    Err(_) => land::say(ui, Level::Warning, "The disc's palettes do not read"),
                });
            }
            for (n, (set, name, from)) in found.iter().enumerate() {
                column.put(|_| {
                    if MenuRow::new(&format!("paint-grass-{n}"), name).note(from).does("Grows this on the layer").radio(set.eq_ignore_ascii_case(on)).show(ui) {
                        picked = Some(set.clone());
                    }
                });
            }
        });
        if picked.is_some() {
            ui.close_current_popup();
        }
        picked
    }
}
