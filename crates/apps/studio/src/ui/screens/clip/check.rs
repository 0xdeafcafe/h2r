//! What is wrong with the clip, in the Check pane
//! (`app::anim::find`). A press goes to the frame and the bone.

use dear_imgui_rs::StyleVar;

use super::act;
use crate::app::App;
use crate::app::anim::bench::{Act, Showing};
use crate::app::anim::find::{Found, Level as Bad};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::findings::{self, Finding, FindingHit};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::tokens::size;
use crate::ui::shell::Cx;

pub(super) fn level(of: Bad) -> Level {
    match of {
        Bad::Problem => Level::Error,
        Bad::Warning => Level::Warning,
        Bad::Note => Level::Info,
    }
}

/// What the link that puts it right says.
fn fix_words(fix: Option<&Act>) -> &'static str {
    use anim_edit::ClipEdit;
    match fix {
        None => "",
        Some(Act::Fewer {}) => "Keep fewer keys",
        Some(Act::MoveMoment { .. }) => "Bring it inside",
        Some(Act::Edit { edit: ClipEdit::FootLock { .. } }) => "Hold the foot",
        Some(Act::Edit { edit: ClipEdit::KeepLimits { .. } }) => "Keep it inside",
        Some(Act::Edit { edit: ClipEdit::Loop { .. } }) => "Bring it round",
        Some(_) => "Put it right",
    }
}

/// Go to where `found` is.
pub(super) fn go(app: &mut App, s: &Showing, found: &Found) {
    if let Some(frame) = found.frame {
        super::go(app, s, frame);
    }
    if found.node.is_some() {
        app.anim.bench.pick_bone(found.node);
    }
}

pub(super) fn draw(cx: &mut Cx<'_, '_>, s: &Showing) {
    let (ui, room) = (cx.ui, cx.room);
    let found = match cx.app.clip_found(s) {
        Ok(found) => found,
        Err(why) => {
            feedback::empty(ui, "clip-unchecked", Icon::Warning, "It could not be checked", &why, None, room);
            return;
        }
    };
    if found.list.is_empty() {
        let (words, hint) = match &s.why {
            Some(why) => ("There is nothing to check", why.as_str()),
            None => ("Nothing is wrong with it", "Sliding feet, joints past their limits, jumps where it goes round and moments outside it are listed here"),
        };
        feedback::empty(ui, "clip-clean", Icon::Done, words, hint, None, room);
        return;
    }
    let mut dock = Dock::new(ui, Area::here(ui, room));
    dock.top(size::BAND, |_| findings::head(ui, "clip-check", None));
    let (lead, frame) = (cx.app.anim.bench.lead, cx.app.anim.bench.frame());
    let mut asked = None;
    dock.rest().scroll(ui, "##clip-check", |column| column.put(|_| {
        let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
        for (n, f) in found.list.iter().enumerate() {
            let id = format!("clip-check-{n}");
            let place = f.frame.map_or_else(|| "The whole clip".to_owned(), |frame| format!("frame {frame}"));
            let on = f.frame == Some(frame) && f.node == lead;
            let row = Finding::new(&id, level(f.level), &f.words, &place).does(&f.more).fix(fix_words(f.fix.as_ref()), "Puts it right, as one step to undo").selected(on, cx.focused);
            if let Some(hit) = row.show(ui).0 {
                asked = Some((n, hit == FindingHit::Fix));
            }
        }
    }));
    let Some((f, fixes)) = asked.and_then(|(n, fixes)| Some((found.list.get(n)?, fixes))) else { return };
    go(cx.app, s, f);
    if let Some(fix) = f.fix.as_ref().filter(|_| fixes) {
        act(cx.app, fix);
    }
}
