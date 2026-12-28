//! What the panes of the Model and Rig screens share: words for numbers, a
//! number that is stored once it is let go of, a tag picked in its own field,
//! and a row of tools at a pane's top.

use dear_imgui_rs::Ui;
use map::FourCC;
use tags::defs::fourcc_text;

use crate::app::Action;
use crate::app::tag_doc::{TagDoc, TagEntry};
use crate::ui::kit::button::Button;
use crate::ui::kit::field::{Change, Number, TagField, TagHit};
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Pad, Stick};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::words;
use crate::ui::screens::pick::Pick;
use crate::ui::shell::Cx;
use crate::ui::tags::class;

/// The classes a step may play, one that goes on playing, what a step hurts
/// with, what a part is made of, what hits it and what a look may carry.
pub(in crate::ui::screens) const EFFECTS: [&str; 2] = ["effe", "snd!"];
pub(in crate::ui::screens) const LASTING: [&str; 1] = ["effe"];
pub(in crate::ui::screens) const HURTS: [&str; 1] = ["jpt!"];
pub(in crate::ui::screens) const SHADERS: [&str; 1] = ["shad"];
pub(in crate::ui::screens) const WEAPONS: [&str; 1] = ["weap"];
pub(in crate::ui::screens) const THINGS: [&str; 9] = ["bipd", "vehi", "weap", "eqip", "scen", "bloc", "mach", "ctrl", "crea"];

/// A share with no more places than it needs: `12.5%`.
pub(in crate::ui::screens) fn percent(share: f32) -> String {
    format!("{}%", tidy(share * 100.0))
}

/// `31.3`, `250`: one place at most.
pub(in crate::ui::screens) fn tidy(v: f32) -> String {
    // The sum makes a nought of a minus nought.
    let v = (v * 10.0).round() / 10.0 + 0.0;
    if v.fract() == 0.0 { format!("{v:.0}") } else { format!("{v:.1}") }
}

/// `2,785`.
pub(in crate::ui::screens) fn thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// The end of a tag's path: what it is called.
pub(in crate::ui::screens) fn short(tag: &str) -> &str {
    tag.rsplit(['\\', ':']).next().unwrap_or(tag)
}

/// Words over as many lines as they need, dim, in the pane's edges.
pub(in crate::ui::screens) fn words_in(ui: &Ui, words: &str) {
    let inset = Pad { top: size::form_field(), bottom: space::ICON, ..Pad::sides(space::EDGE, 0.0) };
    layout::column(ui, |column| {
        column.inset(inset, |body| {
            body.put(|width| words::paragraph(ui, words, t::DIM, width));
        });
    });
}

/// A row of a pane with a field in it.
pub(in crate::ui::screens) fn property(ui: &Ui, id: &str, tip: Tip<'_>, note: &str, off: Option<&str>, field: impl FnOnce(f32)) {
    Property { id, tip, note, off, ..Property::default() }.show(ui, |w, _| field(w));
}

/// `draw` in a row of a pane's tools, at the pane's top.
pub(in crate::ui::screens) fn tools(ui: &Ui, draw: impl FnOnce()) {
    layout::column(ui, |column| {
        column.band(size::PANE_TOOLS, |bar| {
            let tools = bar.pad(Pad::sides(space::ICON, 0.0));
            tools.stick(Stick::Left, [tools.width(), size::TOOL]).draw(ui, |_| draw());
        });
    });
}

/// Pane actions wrap within their inset.
pub(in crate::ui::screens) fn actions<const N: usize>(ui: &Ui, over: f32, buttons: [Button<'_>; N], hit: impl FnMut(usize)) {
    layout::column(ui, |column| {
        column.inset(Pad::sides(space::EDGE, over), |body| {
            body.put(|width| action_buttons(ui, width, space::word(), buttons, hit));
        });
    });
}

/// Wrap actions within the room their pane or property gives them. A hit
/// runs while its button is still the last item, so it can anchor a picker.
pub(super) fn action_buttons<const N: usize>(ui: &Ui, width: f32, gap: f32, buttons: [Button<'_>; N], mut hit: impl FnMut(usize)) {
    let sizes = buttons.map(|button| [button.natural(ui), size::button()]);
    layout::flow(ui, width, [gap; 2], &sizes, |n, area| {
        if buttons[n].width(area.width()).show(ui) {
            hit(n);
        }
    });
}

/// The number being dragged or typed: its field, its value and the frame it
/// was last drawn in. It is answered once, when it is let go of, so one drag
/// is one step of Undo.
#[derive(Debug, Default)]
pub(in crate::ui::screens) struct Draft(Option<(String, f32, usize)>);

impl Draft {
    /// Draw number `id`, which is `now`, as `look` has it. The value it was
    /// let go of at.
    pub(in crate::ui::screens) fn number<'a>(&mut self, ui: &Ui, id: &'a str, tip: Tip<'a>, now: f32, w: f32, look: impl FnOnce(Number<'a>) -> Number<'a>) -> Option<f32> {
        let frame = ui.frame_count();
        // One whose field went away while it was held is let go.
        self.0.take_if(|d| frame - d.2 > 1);
        let mine = self.0.as_ref().filter(|d| d.0 == id).map(|d| d.1);
        let mut value = mine.unwrap_or(now);
        if look(Number::new(id, tip, w)).show(ui, &mut value) || mine.is_some() {
            self.0 = Some((id.to_owned(), value, frame));
        }
        if mine.is_none() || ui.is_any_item_active() {
            return None;
        }
        self.0.take().map(|d| d.1).filter(|v| *v != now)
    }
}

/// A field that names a tag.
#[derive(Clone, Copy)]
pub(in crate::ui::screens) struct Names<'a> {
    pub id: &'a str,
    pub tip: Tip<'a>,
    /// As `group:name`; "" for none.
    pub now: &'a str,
    pub takes: &'a [&'a str],
    pub off: Option<&'a str>,
}

/// The class `code` is.
pub(in crate::ui::screens) fn class_of(code: &str) -> FourCC {
    let mut out = [b' '; 4];
    out.iter_mut().zip(code.bytes()).for_each(|(o, b)| *o = b);
    FourCC(out)
}

/// The tag `named` as `group:name`.
pub(in crate::ui::screens) fn find<'a>(doc: &'a TagDoc, named: &str) -> Option<&'a TagEntry> {
    let (group, name) = named.split_once(':')?;
    let group = class_of(group);
    doc.tags().iter().find(|t| t.group == group && t.name == name)
}

/// The level's tags of these classes, as `group:name`, by what they are
/// called.
pub(in crate::ui::screens) fn candidates(doc: &TagDoc, takes: &[&str]) -> Vec<String> {
    let groups: Vec<FourCC> = takes.iter().map(|c| class_of(c)).collect();
    let fits = doc.tags().iter().filter(|t| groups.contains(&t.group));
    let mut out: Vec<String> = fits.map(|t| format!("{}:{}", fourcc_text(t.group), t.name)).collect();
    out.sort_unstable_by(|a, b| short(a).cmp(short(b)).then(a.cmp(b)));
    out
}

/// The fields that name a tag, with the list one of them has open.
#[derive(Default)]
pub(in crate::ui::screens) struct Picking {
    pick: Pick,
}

impl Picking {
    /// Draw the field, `width` wide. The tag to name in it, `Some(None)`
    /// for none.
    pub(in crate::ui::screens) fn field(&mut self, cx: &mut Cx<'_, '_>, f: Names<'_>, width: f32) -> Option<Option<String>> {
        let ui = cx.ui;
        let list = format!("##{}-list", f.id);
        let doc = cx.app.shown_tags();
        let (group, path) = f.now.split_once(':').unwrap_or_default();
        let id = find(doc, f.now).map(|t| t.id);
        let field = TagField {
            id: f.id,
            tip: f.tip,
            icon: if path.is_empty() { Icon::Label } else { class::icon(class_of(group)) },
            path,
            class: if group.is_empty() { f.takes[0] } else { group },
            missing: !path.is_empty() && id.is_none(),
            takes: f.takes,
            width,
            change: Change::None,
            off: f.off,
        };
        let mut hit = None;
        ui.group(|| hit = field.show(ui));
        if hit == Some(TagHit::Pick) {
            self.pick.open(ui, &list);
        }
        let groups: Vec<FourCC> = f.takes.iter().map(|c| class_of(c)).collect();
        let picked = self.pick.show(ui, doc, &list, &groups, path);
        let to = match hit {
            Some(TagHit::Open) => {
                cx.actions.extend(id.map(Action::OpenTagBeside));
                None
            }
            Some(TagHit::Clear) => return Some(None),
            Some(TagHit::Drop(path)) => Some(path),
            _ => picked,
        }?;
        let named = f.takes.iter().map(|c| format!("{c}:{to}"));
        named.into_iter().find(|t| find(doc, t).is_some()).map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_has_no_more_places_than_it_needs() {
        assert_eq!([0.125, 0.5, 0.33333].map(percent), ["12.5%", "50%", "33.3%"]);
        assert_eq!([31.25, 250.0, 0.04, -0.04].map(tidy), ["31.3", "250", "0", "0"]);
        assert_eq!([7, 2785, 1_234_567].map(thousands), ["7", "2,785", "1,234,567"]);
        assert_eq!(short(r"vehi:objects\vehicles\warthog\warthog"), "warthog");
    }

    #[test]
    fn a_class_is_four_letters_however_it_is_written() {
        assert_eq!(class_of("jpt!"), FourCC(*b"jpt!"));
        assert_eq!(class_of("sky"), FourCC(*b"sky "));
    }
}
