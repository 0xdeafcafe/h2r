//! What a try of the picked thing opens, what is done there and what it
//! needs, with the package Practice under it.

use super::{Guide, attempt, tries};
use crate::ui::guide::{icon, show};
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::form::band;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::prose;
use crate::ui::kit::start::INSET;
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::{self as t, space};
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::screens::home::Pen;
use crate::ui::shell::Cx;
#[cfg(feature = "native")]
use crate::{app::Action, app::practice::PracticeAct};

impl Guide {
    pub(super) fn opens(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let topic = self.topic();
        let off = cx.app.try_off(topic);
        let mut hit = None;
        scroll(ui, "##guide-opens", cx.room, || {
            let mut pen = Pen::here(ui);
            let left = pen.x;
            let mut head = pen.inside(space::EDGE);
            head.gap(space::EDGE);
            super::illustration::topic(cx, &mut head, topic);
            pen.y = head.y;
            let mut lead = pen.inside(INSET);
            lead.put(ui, |w| prose::say(ui, t::LABEL, topic.lead, w));
            pen.y = lead.y;

            let [done, opens, needs, practice] = &mut self.open;
            pen.put(ui, |_| band(ui, "guide-does", "What you will do", "", done));
            if *done {
                let mut list = pen.inside(INSET);
                for (n, said) in topic.steps.iter().enumerate() {
                    if n > 0 { list.gap(space::WORD); }
                    list.put(ui, |w| prose::step(ui, n, "", said, w));
                }
                pen.y = list.y;
            }
            pen.put(ui, |_| band(ui, "guide-opens", "It opens", "", opens));
            if *opens {
                let mut list = pen.inside(INSET);
                for o in topic.opens {
                    list.put(ui, |w| prose::thing(ui, icon(o.like), o.name, o.note, w));
                }
                if cfg!(feature = "native") {
                    list.put(ui, |w| prose::thing(ui, Icon::Package, "Practice", "made for you", w));
                }
                pen.y = list.y;
            }
            pen.put(ui, |_| band(ui, "guide-needs", "Needs", "", needs));
            if *needs {
                let mut list = pen.inside(INSET);
                if let Some(why) = &off {
                    list.put(ui, |w| prose::thing(ui, Icon::Warning, why, "", w));
                } else if !topic.level.is_empty() {
                    list.put(ui, |w| prose::thing(ui, Icon::Done, "Your Halo 2 disc", "", w));
                }
                if !topic.needs.is_empty() {
                    list.put(ui, |w| prose::thing(ui, Icon::Info, topic.needs, "", w));
                }
                pen.y = list.y;
            }
            let mut foot = pen.inside(INSET);
            foot.gap(space::WORD);
            let does = tries(topic);
            let buttons = [
                Button::new("guide-read", "Read the page", "Opens its page of the guide").key(Bound::Own("Space")),
                Button::new("guide-try", "Try it", &does).key(Bound::Own("Enter")).tone(Tone::Primary).off(off.as_deref()),
            ];
            let buttons_w = buttons.iter().map(|b| b.natural(ui)).sum::<f32>() + space::WORD;
            foot.x += (foot.w - buttons_w).max(0.0);
            hit = foot.put(ui, |_| bar::action_group_spaced(ui, space::WORD, |group| {
                buttons.into_iter().enumerate().fold(None, |hit, (n, button)| if group.show(button) { Some(n) } else { hit })
            }));
            pen.y = foot.y;
            practised(cx, &mut pen, practice);
            end_at(ui, [left, pen.y]);
        });
        match hit {
            Some(0) => show(cx.app, topic.page),
            Some(_) => attempt(cx, topic),
            None => {}
        }
    }
}

/// The package a try is kept in, and what can be done with it.
#[cfg(feature = "native")]
fn practised(cx: &mut Cx<'_, '_>, pen: &mut Pen, open: &mut bool) {
    use crate::app::frame::plural;
    use crate::app::patch_store::package_label;

    let ui = cx.ui;
    let now = cx.app.practice();
    let things = now.things.map_or_else(String::new, |n| plural(n, "thing", "things"));
    pen.put(ui, |_| band(ui, "guide-practice", "Practice", &things, open));
    if !*open {
        return;
    }
    let mut inner = pen.inside(INSET);
    inner.gap(space::WORD);
    let said = match (now.things, now.saves) {
        (None, _) => "Everything you try is kept in one package, *Practice*, which is made at your first try. Your own packages are not touched.",
        (Some(_), true) => "What you save goes to *Practice* now. Your own packages are not touched.",
        (Some(_), false) => "Everything you try goes in this one package.",
    };
    inner.put(ui, |w| prose::say(ui, t::LABEL, said, w));
    let Some(_) = now.things else {
        pen.y = inner.y + INSET;
        return;
    };
    inner.gap(space::WORD);
    let before = cx.app.practice_before();
    let back = before.as_deref().map_or_else(|| "Stop saving to it".to_owned(), |id| format!("Save to {} again", package_label(id)));
    let unsaved = (cx.app.unsaved_count() > 0).then_some("Save what you changed first, or let it go");
    let mut all = vec![
        (PracticeAct::Again, Button::new("guide-practice-again", "Start it again", "An empty Practice in its place. The status bar puts this one back").tone(Tone::Link).off(unsaved)),
        (PracticeAct::Throw, Button::new("guide-practice-throw", "Throw it away", "Takes the package away. The status bar puts it back").tone(Tone::Link).off(unsaved)),
    ];
    if now.saves {
        all.insert(0, (PracticeAct::Leave, Button::new("guide-practice-leave", &back, "What you save goes where it went before. Practice stays").tone(Tone::Link).off(unsaved)));
    }
    let act = inner.put(ui, |_| bar::action_group_spaced(ui, space::WORD, |group| {
        all.into_iter().fold(None, |hit, (action, button)| if group.show(button) { Some(action) } else { hit })
    }));
    if let Some(action) = act {
        cx.actions.push(Action::Practice(action));
    }
    pen.y = inner.y + INSET;
}

/// The page has no Practice: what is saved goes in the package of the level.
#[cfg(not(feature = "native"))]
fn practised(cx: &mut Cx<'_, '_>, pen: &mut Pen, open: &mut bool) {
    let ui = cx.ui;
    pen.put(ui, |_| band(ui, "guide-practice", "Keeping it", "", open));
    if !*open {
        return;
    }
    let mut inner = pen.inside(INSET);
    inner.gap(space::WORD);
    let said = "Your disc is not changed. `Ctrl+S` or `Cmd+S` keeps what you did in a package in this browser, and it is there again when the level opens. *File > Save patched copy* downloads the level with it in.";
    inner.put(ui, |w| prose::say(ui, t::LABEL, said, w));
    pen.y = inner.y + INSET;
}

impl Guide {
    /// The two bands of Getting started, then the cards to read or try.
    pub(super) fn outline(&mut self, cx: &mut Cx<'_, '_>) {
        use crate::app::guide::TOPICS;
        use crate::ui::kit::row::Row;

        let ui = cx.ui;
        scroll(ui, "##guide-outline", cx.room, || {
            for (n, section) in ["First steps", "What do you want to make?"].iter().enumerate() {
                let key = format!("guide-section-{n}");
                if Row::new(&key, section).icon(Icon::List).does("Scroll to this section").show(ui).clicked {
                    self.jump = Some(n);
                }
            }
            for (n, topic) in TOPICS.iter().enumerate() {
                let key = format!("guide-outline-{}", topic.id);
                if Row::new(&key, topic.name).tree(1, None).icon(icon(topic.page)).selected(n == self.picked, cx.focused).does(topic.lead).show(ui).clicked {
                    self.picked = n;
                    self.jump = Some(2 + n);
                    cx.show_pane(super::OPENS);
                }
            }
        });
    }
}
