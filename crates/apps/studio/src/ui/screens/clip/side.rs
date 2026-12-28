//! The Properties pane: what the bone picked is at the playhead, the clip
//! itself, when the game plays it, what it takes and what is wrong with it.

use std::collections::BTreeMap;

use anim_edit::ClipKind;
use dear_imgui_rs::{StyleVar, Ui};
use map::TagId;
use tags::anim_keys::Kind;

use super::super::model::parts::{Draft, property, thousands, words_in};
use super::clips::{plays, rename_clip};
use super::menus::BETWEEN;
use super::{CHECK, act, bone_name, check, doc_of, tell};
use crate::app::anim::bench::{Act, KeyAt, LONGEST, Showing};
use crate::app::anim::sheet::{kind_words, moves_words};
use crate::app::anim::{channel_value, grab};
use crate::app::{Action, App, NavAction};
use crate::ui::kit::layout::{self, Pad};
use crate::ui::kit::button::Button;
use crate::ui::kit::field::{Change, Combo, Number, Shown, TextField, Vector};
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::rename::{self, Draft as NameDraft};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{scroll};
use crate::ui::screens::tag;
use crate::ui::shell::Cx;

/// How many findings are listed beside the clip; Check has them all.
const FEW: usize = 3;

const THEIRS: &str = "A clip of the game keeps its name. Make a copy to give it another";
const GOES: &str = "The package builder cannot write changes to a clip's travel track";
const ENDS: &str = "The game picks what he does next, and a clip has no place to say it. The Graph page has the ways out of a state";
const LATER: &str = "A new clip goes round to a frame once it is saved and built into the graph";
const NO_KEY: &str = "The bone has no key at this frame";

#[derive(Default)]
pub(super) struct Side {
    /// The bands a press opened or folded.
    open: BTreeMap<&'static str, bool>,
    /// The number of the bone that is in hand, as it is typed or dragged: a
    /// turn that went through its key and back could read as another.
    hand: Option<(KeyAt, [f32; 3])>,
    draft: Draft,
    /// The name while it is typed: it is given once.
    name: Option<NameDraft<(u64, String)>>,
}

/// `4.1 KB`.
fn kilobytes(bytes: usize) -> String {
    if bytes < 1024 { format!("{bytes} bytes") } else { format!("{:.1} KB", bytes as f32 / 1024.0) }
}

/// The key the Between keys field is of: the first picked, or the bone's
/// here.
fn key_shown(app: &App, s: &Showing) -> Option<KeyAt> {
    let bench = &app.anim.bench;
    let doc = doc_of(app, s)?;
    let there = |(n, k, f): &KeyAt| doc.key(*n, *k, *f).is_some();
    let here = || Kind::ALL.into_iter().map(|k| Some((bench.lead?, k, bench.frame()))).find_map(|at| at.filter(there));
    bench.keys.iter().copied().find(there).or_else(here)
}

impl Side {
    fn band(&mut self, ui: &Ui, id: &'static str, words: &str, note: &str) -> bool {
        let open = self.open.entry(id).or_insert(true);
        form::band(ui, id, words, note, open);
        *open
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, s: &Showing) {
        let (ui, room) = (cx.ui, cx.room);
        scroll(ui, "##clip-side", room, || {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            let app = &mut *cx.app;
            self.here(ui, app, s);
            self.clip(ui, app, s);
            self.used(ui, app, s);
            self.size(ui, app, s);
            if self.check(ui, app, s) {
                cx.show_pane(CHECK);
            }
        });
    }

    /// The bone picked, at the playhead.
    fn here(&mut self, ui: &Ui, app: &mut App, s: &Showing) {
        let frame = app.anim.bench.frame().min(s.frames.saturating_sub(1));
        let lead = app.anim.bench.lead;
        let note = lead.map(|n| bone_name(app, s, n)).unwrap_or_default();
        if !self.band(ui, "clip-here", &format!("At frame {frame}"), &note) {
            return;
        }
        let (Some(node), Some(id)) = (lead, s.doc) else {
            words_in(ui, s.why.as_deref().unwrap_or("Pick a bone for its numbers here."));
            return;
        };
        let rest = app.anim_rest(id, s.model.as_deref()).ok().flatten().map(|r| r.1);
        for kind in Kind::ALL {
            let Some(doc) = doc_of(app, s) else { return };
            let value = channel_value(doc, node, kind, frame as f32, s.overlay(), rest.as_deref()).0;
            let keyed = doc.key(node, kind, frame).is_some();
            self.number(ui, app, s, (node, kind, frame), value, keyed);
        }
        let at = key_shown(app, s);
        let now = at.and_then(|(n, k, f)| doc_of(app, s)?.key(n, k, f)).map(|k| k.interp);
        let on = BETWEEN.iter().position(|b| Some(b.0) == now);
        let tip = Tip::new("Between keys", "How it goes from this key to the next");
        let off = at.is_none().then_some(NO_KEY);
        property(ui, "clip-between", tip, "", off, |w| {
            let words = BETWEEN.map(|b| b.1);
            let shown = on.map_or("", |n| words[n]);
            if let Some(n) = Combo::new("clip-between-field", tip, shown, w).off(off).choose(ui, &words, on.unwrap_or(BETWEEN.len())) {
                act(app, &Act::Between { shape: BETWEEN[n].0 });
            }
        });
    }

    /// A bone's turn, place or size here. Changing it is what a drag of its
    /// ring is: with Key as I go it keys.
    fn number(&mut self, ui: &Ui, app: &mut App, s: &Showing, at: KeyAt, value: [f32; 4], keyed: bool) {
        let (node, kind, _) = at;
        let (id, field, does, speed, decimals) = match kind {
            Kind::Rotation => ("clip-turn-row", "clip-turn-field", "Its turn about X, Y and Z, in degrees, from the bone it hangs from", 0.5, 1),
            Kind::Translation => ("clip-move-row", "clip-move-field", "Where it is from the bone it hangs from, in model units", 0.002, 3),
            Kind::Scale => ("clip-size-row", "clip-size-field", "How big it is: 1 is its own size", 0.005, 2),
        };
        let mut shown = match self.hand.filter(|h| h.0 == at && app.clip_goes_on(field)) {
            Some((_, typed)) => typed,
            None => grab::shown(kind, value, None),
        };
        let tip = Tip::new(kind_words(kind), does).note(if keyed { "keyed here" } else { "" });
        let change = if keyed { Change::Everywhere } else { Change::None };
        let mut changed = false;
        property(ui, id, tip, "", None, |w| {
            changed = if kind == Kind::Scale {
                Number::new(field, tip, w).step(speed, decimals).ends([0.01, 100.0]).change(change).show(ui, &mut shown[0])
            } else {
                Vector { id: field, tip, width: w, speed, decimals, unit: "", steers: false, change, off: None }.show(ui, &mut shown).changed
            };
        });
        if changed {
            self.hand = Some((at, shown));
            let both = app.anim.bench.hands.mirror != ui.io().key_alt();
            let done = app.clip_put(s, field, &[(node, kind, grab::stored(kind, shown))], both);
            tell(app, done);
        }
    }

    fn clip(&mut self, ui: &Ui, app: &mut App, s: &Showing) {
        if !self.band(ui, "clip-itself", "The clip", "") {
            return;
        }
        self.named(ui, app, s);
        let off = s.why.as_deref();
        let tip = Tip::new("Length", "How long it is: 30 frames are a second. Longer holds its last pose, shorter cuts its end");
        property(ui, "clip-length", tip, "", off, |w| {
            let to = self.draft.number(ui, "clip-length-field", tip, s.frames as f32, w, |n| n.step(1.0, 0).unit(" frames").ends([1.0, LONGEST as f32]).off(off));
            if let Some(to) = to {
                act(app, &Act::Length { frames: to.round().max(1.0) as usize });
            }
        });
        let tip = Tip::new("Plays", "By itself, added to what plays under it, or instead of a part of it");
        let off = s.why.as_deref().or_else(|| s.doc.and_then(|doc| app.clip_kind_off(doc)));
        let kinds = [ClipKind::Base, ClipKind::Overlay, ClipKind::Replacement];
        let options = [plays("base"), plays("overlay"), plays("replacement")];
        let shown = plays(s.summary.kind);
        let on = options.iter().position(|&word| word == shown).unwrap_or(options.len());
        property(ui, "clip-plays", tip, "", off, |w| {
            if let Some(n) = Combo::new("clip-plays-field", tip, shown, w).off(off).choose(ui, &options, on) {
                act(app, &Act::Playback { kind: kinds[n] });
            }
        });
        self.round(ui, app, s);
        let moves = match app.clip_steps(s) {
            Ok(steps) if steps.is_empty() => "No".to_owned(),
            Ok(steps) => moves_words(&steps),
            Err(_) => "It does not read".to_owned(),
        };
        let does = format!("How far the clip takes him from where it starts: {moves}");
        let kind = s.retail().and_then(|i| Some(app.clip_graph_read()?.clips.get(i)?.movement));
        let shown = match kind {
            Some(0) => "No",
            Some(1) => "Forward",
            Some(2) => "Forward and turning",
            Some(3) => "Up as well",
            None if s.retail().is_none() => "No",
            _ => "Unknown",
        };
        let tip = Tip::new("Moves him", &does);
        property(ui, "clip-moves", tip, "", Some(GOES), |w| {
            Combo::new("clip-moves-field", tip, shown, w).off(Some(GOES)).list(ui, || {});
        });
        let tip = Tip::new("Ends in", ENDS);
        property(ui, "clip-ends", tip, "", Some(ENDS), |w| {
            let mut field = Shown::new("clip-ends-field", tip, "The game picks", w);
            field.off = Some(ENDS);
            field.show(ui);
        });
    }

    fn named(&mut self, ui: &Ui, app: &mut App, s: &Showing) {
        let tip = Tip::new("Name", "What the clip is called");
        let Some(doc) = s.doc.filter(|_| s.retail().is_none()) else {
            property(ui, "clip-name", tip, "", None, |w| {
                Shown::new("clip-name-field", tip.note(THEIRS), &s.summary.name, w).show(ui);
            });
            return;
        };
        let target = (doc, s.summary.name.clone());
        if self.name.as_ref().is_none_or(|draft| draft.of != target) {
            self.name = Some(NameDraft::new(target, &s.summary.name).unfocused());
        }
        let draft = self.name.as_mut().expect("clip name draft");
        let mut finished = false;
        property(ui, "clip-name", tip, "", None, |w| {
            let field = TextField::new("clip-name-field", tip, "Name the clip", w);
            finished = draft.show_checked(ui, field, |name| rename_clip(app, doc, name)).is_some();
            if !finished && rename::focused(ui) {
                draft.focus();
            }
        });
        if finished {
            self.name = None;
        }
    }

    /// Where it goes on from when it repeats.
    fn round(&mut self, ui: &Ui, app: &mut App, s: &Showing) {
        let from = app.clip_graph_read().and_then(|g| Some(g.clips.get(s.retail()?)?.loop_from)).unwrap_or(0);
        let tip = Tip::new("Goes round to", "The frame it goes on from when it repeats");
        let off = s.why.as_deref().or(s.retail().is_none().then_some(LATER));
        property(ui, "clip-round", tip, "", off, |w| {
            let last = s.frames.saturating_sub(1) as f32;
            let to = self.draft.number(ui, "clip-round-field", tip, f32::from(from), w, |n| n.step(1.0, 0).unit("").ends([0.0, last]).off(off));
            if let Some(to) = to {
                act(app, &Act::Repeats { from: to.round().max(0.0) as usize });
            }
        });
    }

    /// When the game plays it.
    fn used(&mut self, ui: &Ui, app: &mut App, s: &Showing) {
        let uses = s.retail().and_then(|i| Some(app.clip_graph_read()?.uses(i))).unwrap_or_default();
        let count = if uses.is_empty() { String::new() } else { thousands(uses.len()) };
        if !self.band(ui, "clip-used", "Used for", &count) {
            return;
        }
        if s.retail().is_none() {
            placement(ui, app, s);
            return;
        }
        if uses.is_empty() {
            words_in(ui, "Nothing in this graph plays it.");
        }
        for (n, u) in uses.iter().enumerate() {
            let id = format!("clip-use-{n}");
            if Row::new(&id, &u.words).icon(Icon::Link).list().does("Goes to where the graph names it, in its fields").show(ui).clicked {
                show_use(app, s.tag, &u.path);
            }
        }
    }

    fn size(&mut self, ui: &Ui, app: &mut App, s: &Showing) {
        let Ok(found) = app.clip_found(s) else { return };
        let note = match (s.doc, found.size) {
            (None, _) => return,
            (_, Some(bytes)) => kilobytes(bytes),
            (_, None) => "too big".to_owned(),
        };
        if !self.band(ui, "clip-disc", "Size on the disc", &note) {
            return;
        }
        layout::column(ui, |column| {
            column.inset(Pad::sides(space::EDGE, space::ICON), |inner| {
                inner.put(|wide| {
                    if Button::new("clip-fewer", "Keep fewer keys", "Takes away the keys the clip looks the same without").icon(Icon::Filter).width(wide).beside_field().show(ui) {
                        act(app, &Act::Fewer {});
                    }
                })
            })
        });
        if found.size.is_none() {
            words_in(ui, "It is too big to save. With fewer keys, or shorter, it fits.");
        }
    }

    /// What is wrong, the worst first. Whether all of it is asked for.
    fn check(&mut self, ui: &Ui, app: &mut App, s: &Showing) -> bool {
        let Ok(found) = app.clip_found(s) else { return false };
        let count = if found.list.is_empty() { String::new() } else { found.list.len().to_string() };
        if !self.band(ui, "clip-wrong", "Check", &count) {
            return false;
        }
        if found.list.is_empty() {
            words_in(ui, "Nothing is wrong with it.");
        }
        for (n, f) in found.list.iter().take(FEW).enumerate() {
            let id = format!("clip-wrong-{n}");
            if Row::new(&id, &f.words).icon(check::level(f.level).icon()).list().does(&f.more).show(ui).clicked {
                check::go(app, s, f);
            }
        }
        let more = found.list.len() > FEW;
        more && Row::new("clip-wrong-more", "All of them").icon(Icon::List).list().does("Shows the Check pane").show(ui).clicked
    }
}

/// Go to the field of the graph at `path`.
fn show_use(app: &mut App, tag: TagId, path: &str) {
    app.dispatch(Action::Navigate(NavAction::Go { tag, path: Some(path.to_owned()), element: None }));
    tag::show(app, "data");
}

/// When a new clip plays: it is saved with it.
fn placement(ui: &Ui, app: &mut App, s: &Showing) {
    let Some(doc) = s.doc else { return };
    let place = app.clip_placement(doc);
    let names = app.clip_graph_read().map(|graph| graph.names(s.overlay())).unwrap_or_default();
    let rows = [
        ("clip-doing", "Doing", "How he moves when it plays: combat, crouch, or any", "any", place.mode, &names.modes),
        ("clip-with", "Holding", "The kind of weapon he holds: rifle, pistol, or any", "any", place.class, &names.classes),
        ("clip-type", "Of the type", "The weapon itself, by the name its clips have, or any", "any", place.weapon_type, &names.types),
        ("clip-when", "When", "What the game or a script plays it by: idle, melee, wave", "Set an action", place.action, &names.plays),
    ];
    for (n, (id, name, does, hint, mut value, used)) in rows.into_iter().enumerate() {
        let tip = Tip::new(name, does);
        let mut changed = false;
        property(ui, id, tip, "", None, |w| {
            changed = TextField::new(&format!("{id}-field"), tip, hint, w).show_with_names(ui, &mut value, used);
        });
        if changed {
            let mut said = [None, None, None, None];
            said[n] = Some(value);
            let [doing, holding, weapon, when] = said;
            act(app, &Act::Plays { doing, holding, weapon, when });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_is_said_the_way_a_disc_has_it() {
        assert_eq!([0, 1023, 1024, 4198].map(kilobytes), ["0 bytes", "1023 bytes", "1.0 KB", "4.1 KB"]);
    }
}
