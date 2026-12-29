//! The Preview pane (docs/apps/studio/design/picture.md): the picture on
//! what wears it in the level, each stroke as it is painted. Drawn by
//! `app::bitmap_preview`, which `bitmap.preview` answers from as well.

use dear_imgui_rs::Ui;

use crate::app::App;
use crate::app::bitmap_preview::{Mode, Role, Shape, Subject, User, is_across};
use crate::ui::kit::button::Tool;
use crate::ui::kit::field::{Combo, search};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Len, Pad, Stick};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::stage::Stage;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::scroll;
use crate::ui::screens::parts::texels;
use crate::ui::shell::Cx;
use crate::ui::tags::class;

const KEY: &str = "picture-preview";
/// The list of what wears it, and the rows it shows without a scroll. One
/// with more has a search.
const LIST_W: f32 = size::DIALOG_PREVIEW;
const ROWS: usize = 12;
/// How near and how far it is looked at from.
const NEAR: [f32; 2] = [0.2, 8.0];

#[derive(serde::Deserialize, serde::Serialize)]
struct Restart {
    orbit: crate::ui::tags::restart::OrbitRecord,
    subject: Option<serde_json::Value>,
    lit: Option<bool>,
    typed: String,
}

impl Restart {
    fn subject(value: serde_json::Value) -> Option<Subject> {
        match value["kind"].as_str()? {
            "shape" => Shape::parse(value["shape"].as_str()?).map(Subject::Shape),
            "user" => Some(Subject::User(value["tag"].as_str()?.to_owned())),
            _ => None,
        }
    }
}

#[derive(Default)]
pub(super) struct Preview {
    /// The tag it was last for.
    of: Option<String>,
    /// Lit or flat, once someone said.
    lit: Option<bool>,
    typed: String,
}

fn shape_words(shape: Shape) -> &'static str {
    match shape {
        Shape::Sphere => "A ball",
        Shape::Cube => "A box",
        Shape::Plane => "A flat sheet",
    }
}

/// What it is on, after "On".
fn on_words(subject: &Subject, users: &[User]) -> String {
    match subject {
        Subject::Shape(shape) => shape_words(*shape).to_lowercase(),
        Subject::User(key) => users.iter().find(|u| u.key() == *key).map_or_else(|| "an object".to_owned(), |u| format!("the {}", u.label())),
    }
}

impl Preview {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Some(tag) = cx.app.pixels.tag.clone() else { return };
        if self.of.as_ref() != Some(&tag) {
            cx.app.bitmap_preview.recall(&tag);
            self.typed.clear();
            self.of = Some(tag.clone());
        }
        if let Some(record) = cx.studio.tags.open_preview::<Restart>(cx.app, KEY, &tag) {
            self.lit = record.lit;
            self.typed = record.typed;
            if let Some(subject) = record.subject.and_then(Restart::subject) {
                cx.app.bitmap_preview.pick(&tag, subject);
            }
            if let Some(orbit) = record.orbit.orbit() {
                cx.app.bitmap_preview.orbit = orbit;
            } else {
                cx.app.info(format!("Restart: {tag} dropped an invalid bitmap camera."));
            }
        }
        let both = cx.app.bitmap_preview.both && cx.app.bumps_by_number().is_some_and(|by| by.is_ok());
        let waits = cx.app.bitmap_preview_waits(&tag);
        if waits {
            crate::perf::keep_drawing(KEY);
        }
        let mut pane = Dock::new(ui, Area::here(ui, cx.room));
        let known = !waits || cx.app.bitmap_preview_users_known(&tag);
        let users = if known { cx.app.bitmap_users(&tag).unwrap_or_default() } else { Vec::new() };
        // A picture that is not of colour has nothing to show in the light.
        let shows = !known || !matches!(cx.app.bitmap_role(&tag).0, Role::Other(_));
        let lit = self.lit.unwrap_or(shows);
        cx.app.bitmap_preview.mode = if lit { Mode::Shaded } else { Mode::Mapping };
        pane.top(size::PANE_TOOLS, |head| self.head(cx, head, &tag, &users, known, lit, both));
        let area = pane.rest();
        let room = area.size();
        if area.is_empty() {
            return;
        }
        let (mut picture, mut words) = (None, "Finding what wears it\u{2026}".to_owned());
        if both {
            let texels = texels(ui, room);
            match cx.app.bitmap_both_ways(texels) {
                Ok(shown) => {
                    picture = cx.studio.map_list.picture(cx.gpu, KEY, &shown);
                    let which = if is_across(texels) { "Left in 256 ways, right whole" } else { "In 256 ways, and whole under it" };
                    words = which.to_owned();
                }
                Err(why) => words = why,
            }
        } else if !waits {
            match cx.app.bitmap_preview(texels(ui, room)) {
                Ok(shown) => {
                    picture = cx.studio.map_list.picture(cx.gpu, KEY, &shown.picture);
                    let what = match &shown.subject {
                        Subject::Shape(shape) => shape_words(*shape).to_owned(),
                        Subject::User(_) => on_words(&shown.subject, &users).trim_start_matches("the ").to_owned(),
                    };
                    let how = match shown.notes.first() {
                        Some(why) => why.as_str(),
                        None if lit && !shows => "This kind of picture shows only with the light off",
                        None => "As you paint",
                    };
                    words = format!("{what}   {how}");
                }
                Err(why) => words = why,
            }
        }
        let tip = Tip::new("Preview", "Drag to turn it, wheel to go nearer. The light is a lamp of the preview's own, not the level's");
        let stage = Stage { id: KEY, tip, picture, icon: Icon::Picture, words: &words, busy: waits && !both };
        let Some(hit) = area.draw(ui, |area| stage.show(ui, area.size())) else { return };
        if hit.moved() {
            // Only the picture itself shows it.
            crate::ui::kit::touch::acted("turn");
            let orbit = &mut cx.app.bitmap_preview.orbit;
            orbit.yaw -= hit.turn[0];
            orbit.pitch = (orbit.pitch + hit.turn[1]).clamp(-1.5, 1.5);
            orbit.zoom = (orbit.zoom / hit.nearer.max(0.01)).clamp(1.0 / NEAR[1], 1.0 / NEAR[0]);
        }
        if hit.picked {
            cx.app.bitmap_preview.orbit = Default::default();
        }
        let preview = &cx.app.bitmap_preview;
        cx.studio.tags.keep_preview(KEY, &Restart {
            orbit: preview.orbit.into(),
            subject: preview.chosen.as_ref().map(Subject::json),
            lit: self.lit,
            typed: self.typed.clone(),
        });
    }

    /// What it is on, and its light.
    #[allow(clippy::too_many_arguments)]
    fn head(&mut self, cx: &mut Cx<'_, '_>, area: Area, tag: &str, users: &[User], known: bool, lit: bool, both: bool) {
        let ui = cx.ui;
        let mut head = Dock::new(ui, area.pad(Pad::sides(space::ICON, 0.0)));
        head.gap(space::ICON);
        head.right(Len::Is(size::TOOL), |cell| {
            cell.stick(Stick::Centre, [size::TOOL; 2]).draw(ui, |_| {
                if Tool::new("picture-light", Icon::Light, "Light", "Lights it from above, so it is seen round. Off shows the plain colours").key(Bound::None).switch(lit).show(ui) {
                    self.lit = Some(!lit);
                }
            });
        });
        let now = cx.app.bitmap_preview_subject(users);
        let shown = match known {
            _ if both => "On two balls".to_owned(),
            true => format!("On {}", on_words(&now, users)),
            false => "Finding what wears it\u{2026}".to_owned(),
        };
        let tip = Tip::new("Shown on", "What in the level wears the picture, or a plain shape");
        let mut to = None;
        head.fill(|cell| {
            cell.stick(Stick::Left, [cell.width(), size::FIELD]).draw(ui, |field| {
                Combo::new("picture-on", tip, &shown, field.width()).list(ui, || to = self.places(ui, cx.app, users, &now));
            });
        });
        if let Some(to) = to {
            cx.app.bitmap_preview.pick(tag, to);
        }
    }

    /// The list of what there is to show it on. The one picked.
    fn places(&mut self, ui: &Ui, app: &App, users: &[User], now: &Subject) -> Option<Subject> {
        let mut to = None;
        if !users.is_empty() {
            menu::group(ui, &format!("Wears it in {}", app.shown_map_name().unwrap_or("this level")));
            if users.len() > ROWS {
                search(ui, "picture-on-find", Tip::new("Find", "Shows only what has these words"), "Find what wears it", &mut self.typed, LIST_W);
            } else {
                self.typed.clear();
            }
            let typed = self.typed.to_lowercase();
            let found: Vec<&User> = users.iter().filter(|u| typed.split_whitespace().all(|w| u.name.to_lowercase().contains(w))).collect();
            scroll(ui, "##picture-on-list", [LIST_W, found.len().clamp(1, ROWS) as f32 * size::dialog_row()], || {
                if found.is_empty() {
                    menu::group(ui, "Nothing by that name");
                }
                for user in found {
                    let subject = Subject::User(user.key());
                    if MenuRow::new(&format!("picture-on-{}", user.key()), user.label()).does(&user.name).icon(class::icon(user.group)).check(subject == *now).show(ui) {
                        to = Some(subject);
                    }
                }
            });
        }
        menu::group(ui, "A plain shape");
        for shape in [Shape::Plane, Shape::Sphere, Shape::Cube] {
            let subject = Subject::Shape(shape);
            if MenuRow::new(&format!("picture-on-{}", shape.id()), shape_words(shape)).check(subject == *now).show(ui) {
                to = Some(subject);
            }
        }
        if to.is_some() {
            ui.close_current_popup();
        }
        to
    }
}
