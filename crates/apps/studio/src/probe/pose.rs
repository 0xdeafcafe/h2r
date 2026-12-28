//! Draw-time state and named layout controls for an isolated shell capture.

use std::{cell::RefCell, ffi::CString};

use dear_imgui_rs::{Ui, sys};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::App;

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Pose {
    focus: Option<String>,
    scroll: Option<Scroll>,
    #[serde(default)]
    folds: Vec<Fold>,
    #[serde(default)]
    pub(crate) lights: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Scroll {
    target: String,
    window: Option<String>,
    #[serde(default)]
    align: Align,
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Align {
    #[default]
    Top,
    Middle,
    Bottom,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fold {
    target: String,
    window: Option<String>,
    open: bool,
}

impl Pose {
    pub(crate) fn validate(&self) -> Result<(), String> {
        let blank = |s: &str| s.trim().is_empty();
        if self.focus.as_deref().is_some_and(blank)
            || self
                .scroll
                .as_ref()
                .is_some_and(|s| blank(&s.target) || s.window.as_deref().is_some_and(blank))
            || self
                .folds
                .iter()
                .any(|f| blank(&f.target) || f.window.as_deref().is_some_and(blank))
        {
            return Err("pose pane, target and window names must have words".into());
        }
        for (i, a) in self.folds.iter().enumerate() {
            if self.folds[..i]
                .iter()
                .any(|b| a.target.eq_ignore_ascii_case(&b.target) && a.window == b.window)
            {
                return Err(format!("pose names fold {:?} twice", a.target));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
struct Anchor {
    id: String,
    words: String,
    window: String,
    y: [f32; 2],
    open: Option<bool>,
}

#[derive(Default)]
struct Frame {
    anchors: Vec<Anchor>,
    tabs: Vec<Tab>,
    menu: Option<String>,
}

#[derive(Serialize)]
struct Tab {
    id: String,
    title: String,
    front: bool,
    dirty: bool,
}

#[derive(Default)]
struct Shot {
    pose: Pose,
    now: Frame,
    before: Frame,
    scroll_problem: Option<String>,
    layout: Option<(&'static str, crate::app::panes::Layout)>,
}

thread_local! {
    static SHOT: RefCell<Option<Shot>> = const { RefCell::new(None) };
}

/// Only the capture that owns this guard can drive or record the pose.
pub(crate) struct Capture;

impl Capture {
    pub(crate) fn start(pose: Pose) -> Self {
        SHOT.set(Some(Shot {
            pose,
            ..Shot::default()
        }));
        Self
    }

    /// Restore the kept dock arrangement, preserving the frame's evidence.
    pub(crate) fn restore_layout(&self, app: &mut App) {
        SHOT.with_borrow_mut(|slot| {
            if let Some((screen, layout)) = slot.as_mut().and_then(|shot| shot.layout.take()) {
                *app.frame.panes.edit(screen) = layout;
            }
        });
    }

    pub(crate) fn state(&self, app: &App) -> Value {
        let panes = &app.frame.panes.seen;
        SHOT.with_borrow(|slot| {
            let shot = slot.as_ref().expect("active capture");
            json!({
                "tabs": shot.now.tabs,
                "panes": panes.iter().filter(|p| p.rect.is_some()).map(|p| {
                    json!({"id": p.id, "title": p.words, "place": p.place.id()})
                }).collect::<Vec<_>>(),
                "focused_pane": focused_pane(app),
                "menu": shot.now.menu,
                "popups": super::popups(),
                "level": app.loaded_map(),
                "tool": app.world_tool().id(),
                "lights": shot.pose.lights,
            })
        })
    }

    pub(crate) fn problems(&self, app: &App) -> Vec<String> {
        SHOT.with_borrow(|slot| {
            let shot = slot.as_ref().expect("active capture");
            let mut problems = Vec::new();
            if let Some(target) = shot.pose.focus.as_deref()
                && focused_pane(app) != Some(target)
            {
                problems.push(format!("pane {target:?} did not take focus"));
            }
            if let Some(problem) = &shot.scroll_problem {
                problems.push(problem.clone());
            }
            for f in &shot.pose.folds {
                match resolve(&shot.now.anchors, &f.target, f.window.as_deref()) {
                    Ok(a) if a.open == Some(f.open) => {}
                    Ok(a) if a.open.is_none() => {
                        problems.push(format!("{:?} does not fold", f.target));
                    }
                    Ok(_) => problems.push(format!(
                        "{:?} did not {}",
                        f.target,
                        if f.open { "open" } else { "fold" }
                    )),
                    Err(why) => problems.push(why),
                }
            }
            problems
        })
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        SHOT.set(None);
    }
}

pub(crate) fn begin() {
    SHOT.with_borrow_mut(|slot| {
        if let Some(shot) = slot {
            shot.before = std::mem::take(&mut shot.now);
        }
    });
}

fn named(a: &Anchor, target: &str, window: Option<&str>) -> bool {
    (a.id.eq_ignore_ascii_case(target) || a.words.eq_ignore_ascii_case(target))
        && window.is_none_or(|w| {
            a.window
                .to_ascii_lowercase()
                .contains(&w.to_ascii_lowercase())
        })
}

fn resolve<'a>(
    all: &'a [Anchor],
    target: &str,
    window: Option<&str>,
) -> Result<&'a Anchor, String> {
    let mut found = all.iter().filter(|a| named(a, target, window));
    let first = found
        .next()
        .ok_or_else(|| format!("no row or band named {target:?}"))?;
    if found.next().is_some() {
        return Err(format!(
            "row or band {target:?} is ambiguous, use its id and window"
        ));
    }
    Ok(first)
}

/// Record an anchor before clipping and return an exact fold requested for
/// this control. Wait for a complete frame before driving a named fold, so
/// duplicate captions never toggle the first merely by submission order.
pub(crate) fn anchor(id: &str, words: &str, y: [f32; 2], open: Option<bool>) -> Option<bool> {
    SHOT.with_borrow_mut(|slot| {
        let shot = slot.as_mut()?;
        if shot.pose.scroll.is_none() && shot.pose.folds.is_empty() {
            return None;
        }
        let here = Anchor {
            id: id.into(),
            words: words.into(),
            window: super::current_window(),
            y,
            open,
        };
        let fold = shot
            .pose
            .folds
            .iter()
            .find(|f| {
                open.is_some()
                    && named(&here, &f.target, f.window.as_deref())
                    && resolve(&shot.before.anchors, &f.target, f.window.as_deref())
                        .is_ok_and(|a| a.id == here.id && a.window == here.window)
            })
            .map(|f| f.open);
        if shot
            .pose
            .scroll
            .as_ref()
            .is_some_and(|s| named(&here, &s.target, s.window.as_deref()))
            || shot
                .pose
                .folds
                .iter()
                .any(|f| named(&here, &f.target, f.window.as_deref()))
        {
            shot.now.anchors.push(here);
        }
        fold
    })
}

pub(crate) fn tab(id: &str, title: &str, front: bool, dirty: bool) {
    SHOT.with_borrow_mut(|slot| {
        if let Some(shot) = slot
            && super::current_window() == "##document-tabs"
        {
            shot.now.tabs.push(Tab {
                id: id.into(),
                title: title.into(),
                front,
                dirty,
            });
        }
    });
}

pub(crate) fn menu(words: &str) {
    SHOT.with_borrow_mut(|slot| {
        if let Some(shot) = slot {
            shot.now.menu = Some(words.to_lowercase());
        }
    });
}

/// After the frame has laid out every candidate, queue its container's
/// scroll for the next frame. ImGui limits it to the real range.
pub(crate) fn scroll() {
    SHOT.with_borrow_mut(|slot| {
        let Some(shot) = slot else { return };
        let Some(scroll) = &shot.pose.scroll else {
            return;
        };
        shot.scroll_problem = scroll_to(&shot.now.anchors, scroll).err();
    });
}

fn scroll_to(anchors: &[Anchor], scroll: &Scroll) -> Result<(), String> {
    let a = resolve(anchors, &scroll.target, scroll.window.as_deref())?;
    let name = CString::new(a.window.as_str()).map_err(|_| "invalid scroll window name")?;
    // SAFETY: this is the current headless context and the named window
    // was built in this frame. We only read the window and queue its scroll.
    unsafe {
        let raw = sys::igFindWindowByName(name.as_ptr());
        let Some(w) = raw.as_ref() else {
            return Err(format!("{} is unavailable", a.window));
        };
        let delta = match scroll.align {
            Align::Top => a.y[0] - w.InnerRect.Min.y,
            Align::Middle => (a.y[0] + a.y[1] - w.InnerRect.Min.y - w.InnerRect.Max.y) * 0.5,
            Align::Bottom => a.y[1] - w.InnerRect.Max.y,
        };
        if delta.abs() <= 1.0 {
            return Ok(());
        }
        let next = w.Scroll.y + delta;
        let clamped = next.clamp(0.0, w.ScrollMax.y.max(0.0));
        if (w.Scroll.y - clamped).abs() > 0.5 {
            sys::igSetScrollY_WindowPtr(raw, clamped);
        }
        Err(format!(
            "row or band {:?} is {:.1} pt away from its requested position",
            scroll.target, delta
        ))
    }
}

/// Show the requested pane within its normal dock, in the next frame.
pub(crate) fn reveal(app: &mut App) -> Option<[f32; 4]> {
    SHOT.with_borrow_mut(|slot| {
        let shot = slot.as_mut()?;
        let id = shot.pose.focus.as_deref()?;
        let p = app.frame.panes.seen.iter().find(|p| p.id == id)?;
        if let Some(rect) = p.rect {
            return Some(rect);
        }
        let (id, place) = (p.id, p.place);
        let screen = app.frame.panes.key();
        let layout = app.frame.panes.edit(screen);
        shot.layout.get_or_insert_with(|| (screen, layout.clone()));
        layout.show(id, place);
        None
    })
}

pub(crate) fn focus(ui: &Ui, rect: [f32; 4]) {
    if ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP) {
        return;
    }
    // Same geometry as the shell's focus routing. Its pinned root is the
    // window that owns the pane, rather than a scrolling child within it.
    let chosen = super::windows()
        .into_iter()
        .filter(|w| !w.transient && inside(rect, middle(w.rect)))
        .max_by(|a, b| area(a.rect).total_cmp(&area(b.rect)));
    if let Some(window) = chosen {
        ui.set_window_focus(Some(&window.name));
    }
}

fn inside([x, y, w, h]: [f32; 4], at: [f32; 2]) -> bool {
    x <= at[0] && at[0] < x + w && y <= at[1] && at[1] < y + h
}

fn middle([l, t, r, b]: [f32; 4]) -> [f32; 2] {
    [(l + r) * 0.5, (t + b) * 0.5]
}

fn area([l, t, r, b]: [f32; 4]) -> f32 {
    (r - l) * (b - t)
}

fn focused_pane(app: &App) -> Option<&'static str> {
    // SAFETY: reads the frame's navigation root in its live ImGui context.
    let at = unsafe {
        let ctx = sys::igGetCurrentContext().as_ref()?;
        let window = ctx.NavWindow.as_ref()?.RootWindowPopupTree.as_ref()?;
        [
            window.Pos.x + window.Size.x * 0.5,
            window.Pos.y + window.Size.y * 0.5,
        ]
    };
    app.frame
        .panes
        .seen
        .iter()
        .find(|p| p.rect.is_some_and(|r| inside(r, at)))
        .map(|p| p.id)
}

/// These controls ordinarily belong to macOS, outside Studio's draw lists.
/// Reproduce their resting shape in the reserved title space for this PNG.
pub(crate) fn lights(ui: &Ui) {
    if !SHOT.with_borrow(|slot| slot.as_ref().is_some_and(|shot| shot.pose.lights)) {
        return;
    }
    let [x, y] = ui.main_viewport().work_pos();
    let dl = ui.get_foreground_draw_list();
    for (offset, ink) in [
        ([18.0, 0.0], [1.0, 0.373, 0.341, 1.0]),
        ([38.0, 0.0], [1.0, 0.741, 0.180, 1.0]),
        ([58.0, 0.0], [0.157, 0.784, 0.251, 1.0]),
    ] {
        let centre = [x + offset[0], y + crate::ui::kit::tokens::size::TITLE * 0.5];
        dl.add_circle(centre, 6.0, ink).filled(true).build();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tour_pose_rejects_an_ambiguous_caption_and_resolves_the_id() {
        let anchors = [
            ("settings-section-assistant", "sidebar"),
            ("settings-assistant", "form"),
        ]
        .map(|(id, window)| Anchor {
            id: id.into(),
            words: "Assistant".into(),
            window: window.into(),
            y: [44.0, 64.0],
            open: Some(true),
        });
        assert!(resolve(&anchors, "Assistant", None).is_err());
        assert_eq!(
            resolve(&anchors, "Assistant", Some("FORM")).unwrap().window,
            "form"
        );
        assert_eq!(
            resolve(&anchors, "settings-assistant", None)
                .unwrap()
                .window,
            "form"
        );
    }

    #[test]
    fn tour_pose_rejects_unknown_fields_and_duplicate_folds() {
        assert!(serde_json::from_value::<Pose>(json!({"focus": "level", "typo": true})).is_err());
        let pose: Pose = serde_json::from_value(json!({"folds": [
            {"target": "Properties", "open": true}, {"target": "properties", "open": false}
        ]}))
        .unwrap();
        assert!(pose.validate().is_err());
    }
}
