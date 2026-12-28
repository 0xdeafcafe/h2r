//! Draw-time state and named layout controls for an isolated shell capture.

use std::{cell::RefCell, collections::BTreeMap, ffi::CString};

use dear_imgui_rs::{Ui, sys};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::App;
use crate::app::shortcuts::{self, Chord, bindings};

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Pose {
    front_page: Option<String>,
    focus: Option<String>,
    #[serde(default)]
    closed: Vec<String>,
    scroll: Option<Scroll>,
    home_tab: Option<bool>,
    #[serde(default)]
    folds: Vec<Fold>,
    #[serde(default)]
    pub(crate) lights: bool,
    #[serde(default)]
    options: bool,
    pick: Option<Pick>,
    weapon: Option<Weapon>,
    colour: Option<Colour>,
    shortcut: Option<Shortcut>,
    pub(crate) package_move: Option<PackageMove>,
    #[serde(default)]
    pub(crate) close_level: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PackageMove {
    pub(crate) from: String,
    pub(crate) to: Option<String>,
    pub(crate) new_name: Option<String>,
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pick {
    #[serde(default)]
    picker: Picker,
    target: String,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Picker {
    #[default]
    Open,
    Weapon,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Weapon {
    field: WeaponField,
    #[serde(default)]
    query: String,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum WeaponField {
    Primary,
    Secondary,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Colour {
    target: String,
    window: Option<String>,
    #[serde(default)]
    mode: ColourMode,
    stop: Option<usize>,
    at: Option<[f32; 2]>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum ColourMode {
    #[default]
    Popup,
    Pinned,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Shortcut {
    context: String,
    key: String,
    conflict: String,
}

impl Pose {
    pub(crate) fn wants_colour(&self) -> bool {
        self.colour.is_some()
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        let blank = |s: &str| s.trim().is_empty();
        if let Some(request) = &self.package_move
            && (self.close_level
                || blank(&request.from)
                || request.to.is_some() == request.new_name.is_some()
                || request.to.as_deref().is_some_and(blank)
                || request.new_name.as_deref().is_some_and(blank))
        {
            return Err("pose package_move needs a source and either to or new_name, without close_level".into());
        }
        if self.closed.iter().any(|id| self.focus.as_ref() == Some(id)) {
            return Err("A pane cannot be focused and closed in the same capture".into());
        }
        if self.focus.as_deref().is_some_and(blank)
            || self.closed.iter().any(|id| blank(id))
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
        if self.pick.as_ref().is_some_and(|p| blank(&p.target)) {
            return Err("pose pick.target must name a choice".into());
        }
        if self.weapon.as_ref().is_some_and(|w| w.query.contains('\0')) {
            return Err("pose weapon.query contains a NUL".into());
        }
        if self.colour.as_ref().is_some_and(|c| {
            blank(&c.target)
                || c.window.as_deref().is_some_and(blank)
                || c.at
                    .is_some_and(|at| at.into_iter().any(|v| !v.is_finite()))
        }) {
            return Err("pose colour needs a named field and a finite position".into());
        }
        if let Some(shortcut) = &self.shortcut
            && (blank(&shortcut.context)
                || blank(&shortcut.key)
                || bindings::parse(&shortcut.conflict).is_none())
        {
            return Err(
                "pose shortcut needs a context, standard key and valid conflicting chord".into(),
            );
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
    options: bool,
    picker: Option<String>,
    pick_problem: Option<String>,
    weapon: bool,
    colour_fields: Vec<Anchor>,
    colour: Option<OpenColour>,
}

#[derive(Serialize)]
struct OpenColour {
    name: String,
    pinned: bool,
    stop: Option<usize>,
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
    scroll_reading: Option<ScrollReading>,
    layouts: BTreeMap<&'static str, crate::app::panes::Layout>,
    shortcut_before: Option<Option<(usize, Option<Chord>)>>,
    shortcut_problem: Option<String>,
    shortcut_seen: bool,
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

    /// Ask the Shortcuts page to show a conflicting binding using its
    /// normal non-saving request. The page consumes this on drawing.
    pub(crate) fn prepare(&self, app: &mut App) {
        SHOT.with_borrow_mut(|slot| {
            let Some(shot) = slot else { return };
            let Some(shortcut) = &shot.pose.shortcut else {
                return;
            };
            let target = shortcut_index(shortcut, &shortcuts::defaults());
            let candidate = bindings::parse(&shortcut.conflict);
            let result = target.and_then(|index| {
                let chord = candidate.ok_or_else(|| "invalid conflicting chord".to_owned())?;
                if bindings::conflicts(&bindings::current(), index, chord).is_empty() {
                    return Err(format!(
                        "{} does not conflict with {:?}",
                        chord.label(),
                        shortcut.key
                    ));
                }
                Ok((index, Some(chord)))
            });
            match result {
                Ok(request) => {
                    shot.shortcut_before = Some(app.interact.show_shortcut.replace(request))
                }
                Err(problem) => shot.shortcut_problem = Some(problem),
            }
        });
    }

    /// Restore the kept dock arrangement, preserving the frame's evidence.
    pub(crate) fn restore_layout(&self, app: &mut App) {
        SHOT.with_borrow_mut(|slot| {
            let Some(shot) = slot else { return };
            for (screen, layout) in std::mem::take(&mut shot.layouts) {
                *app.frame.panes.edit(screen) = layout;
            }
            if let Some(previous) = shot.shortcut_before.take() {
                shot.shortcut_seen = app.interact.show_shortcut.is_none();
                app.interact.show_shortcut = previous;
            }
        });
    }

    pub(crate) fn state(&self, app: &App) -> Value {
        let panes = &app.frame.panes.seen;
        SHOT.with_borrow(|slot| {
            let shot = slot.as_ref().expect("active capture");
            json!({
                "tabs": shot.now.tabs,
                "scroll": shot.scroll_reading,
                "panes": panes.iter().filter_map(|p| {
                    let [x, y, w, h] = p.rect?;
                    Some(json!({"id": p.id, "title": p.words, "place": p.place.id(), "rect": [x, y, x + w, y + h]}))
                }).collect::<Vec<_>>(),
                "focused_pane": focused_pane(app),
                "menu": shot.now.menu,
                "popups": super::popups(),
                "level": app.loaded_map(),
                "tool": app.world_tool().id(),
                "lights": shot.pose.lights,
                "options": shot.now.options,
                "picker": shot.now.picker,
                "weapon_picker": shot.now.weapon,
                "colour": shot.now.colour,
                "shortcut_capture": shot.shortcut_seen,
            })
        })
    }

    pub(crate) fn problems(&self, app: &App) -> Vec<String> {
        SHOT.with_borrow(|slot| {
            let shot = slot.as_ref().expect("active capture");
            let mut problems = Vec::new();
            if let Some(expected) = &shot.pose.front_page {
                let actual = app.page_key(app.front_page());
                if &actual != expected {
                    problems.push(format!("expected {expected:?} in front, drew {actual:?}"));
                }
            }
            for id in &shot.pose.closed {
                if !app.frame.panes.seen.iter().any(|p| p.id == id && !p.open) {
                    problems.push(format!("pane {id:?} was missing or did not close"));
                }
            }
            if let Some(target) = shot.pose.focus.as_deref()
                && focused_pane(app) != Some(target)
            {
                problems.push(format!("pane {target:?} did not take focus"));
            }
            if let Some(problem) = &shot.scroll_problem {
                problems.push(problem.clone());
            }
            if shot.pose.options && !shot.now.options {
                problems.push("shortcut labels did not draw".into());
            }
            if let Some(p) = &shot.pose.pick
                && shot.now.picker.is_none()
            {
                problems.push(
                    shot.now.pick_problem.clone().unwrap_or_else(|| {
                        format!("picker for choice {:?} did not draw", p.target)
                    }),
                );
            }
            if shot.pose.weapon.is_some() && !shot.now.weapon {
                problems.push("weapon picker did not draw for the requested loadout field".into());
            }
            if let Some(c) = &shot.pose.colour {
                match (
                    &shot.now.colour,
                    resolve(&shot.now.colour_fields, &c.target, c.window.as_deref()),
                ) {
                    (Some(open), Ok(field))
                        if open.name == field.words
                            && open.pinned == (c.mode == ColourMode::Pinned)
                            && c.stop.is_none_or(|stop| open.stop == Some(stop)) => {}
                    (_, Err(why)) => problems.push(why),
                    _ => problems.push(format!(
                        "colour editor {:?} did not draw with the requested mode and stop",
                        c.target
                    )),
                }
            }
            if shot.pose.shortcut.is_some() && !shot.shortcut_seen {
                problems.push(
                    shot.shortcut_problem
                        .clone()
                        .unwrap_or_else(|| "Shortcuts did not take the key capture request".into()),
                );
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

fn shortcut_index(wanted: &Shortcut, rows: &[shortcuts::Row]) -> Result<usize, String> {
    let matches = |row: &shortcuts::Row| {
        row.context.id().eq_ignore_ascii_case(&wanted.context)
            && row.chord.label().eq_ignore_ascii_case(&wanted.key)
    };
    let mut found = rows.iter().enumerate().filter(|(_, row)| matches(row));
    let first = found.next().map(|(index, _)| index);
    if found.next().is_some() {
        return Err(format!(
            "shortcut {}/{} is ambiguous",
            wanted.context, wanted.key
        ));
    }
    first
        .filter(|&index| bindings::editable(index))
        .ok_or_else(|| format!("no editable shortcut {}/{}", wanted.context, wanted.key))
}

/// The pinned Home tab is visible unless an isolated capture hides it.
pub(crate) fn home_tab() -> bool {
    SHOT.with_borrow(|slot| slot.as_ref().is_none_or(|shot| shot.pose.home_tab != Some(false)))
}

pub(crate) fn scrolling_to(prefix: &str, target: &str) -> bool {
    SHOT.with_borrow(|slot| {
        slot.as_ref()
            .and_then(|shot| shot.pose.scroll.as_ref())
            .is_some_and(|scroll| scroll.target.strip_prefix(prefix) == Some(target))
    })
}

pub(crate) fn options() -> bool {
    SHOT.with_borrow(|slot| slot.as_ref().is_some_and(|shot| shot.pose.options))
}

pub(crate) fn options_drawn() {
    SHOT.with_borrow_mut(|slot| {
        if let Some(shot) = slot {
            shot.now.options = true;
        }
    });
}

fn pick_index<'a>(
    target: &str,
    choices: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Result<(usize, String), String> {
    let mut found = choices.into_iter().enumerate().filter(|(_, (id, label))| {
        id.eq_ignore_ascii_case(target) || label.eq_ignore_ascii_case(target)
    });
    let Some((index, (id, _))) = found.next() else {
        return Err(format!("picker has no choice named {target:?}"));
    };
    if found.next().is_some() {
        return Err(format!("picker choice {target:?} is ambiguous, use its id"));
    }
    Ok((index, id.to_owned()))
}

pub(crate) fn pick<'a>(
    weapon: bool,
    choices: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Option<usize> {
    SHOT.with_borrow_mut(|slot| {
        let shot = slot.as_mut()?;
        let pick = shot.pose.pick.as_ref()?;
        if (pick.picker == Picker::Weapon) != weapon {
            return None;
        }
        match pick_index(&pick.target, choices) {
            Ok((index, id)) => {
                shot.now.picker = Some(id);
                Some(index)
            }
            Err(why) => {
                shot.now.pick_problem = Some(why);
                None
            }
        }
    })
}

pub(crate) fn weapon() -> Option<(usize, String)> {
    SHOT.with_borrow(|slot| {
        let weapon = slot.as_ref()?.pose.weapon.as_ref()?;
        let field = match weapon.field {
            WeaponField::Primary => 0,
            WeaponField::Secondary => 1,
        };
        Some((field, weapon.query.clone()))
    })
}

pub(crate) fn weapon_drawn() {
    SHOT.with_borrow_mut(|slot| {
        if let Some(shot) = slot {
            shot.now.weapon = true;
        }
    });
}

/// Match a colour field after a whole frame has laid out every candidate.
pub(crate) fn colour(id: &str, words: &str) -> Option<(bool, Option<usize>, Option<[f32; 2]>)> {
    SHOT.with_borrow_mut(|slot| {
        let shot = slot.as_mut()?;
        let colour = shot.pose.colour.as_ref()?;
        let here = Anchor {
            id: id.into(),
            words: words.into(),
            window: super::current_window(),
            y: [0.0; 2],
            open: None,
        };
        if !named(&here, &colour.target, colour.window.as_deref()) {
            return None;
        }
        let bounds = resolve(
            &shot.before.colour_fields,
            &colour.target,
            colour.window.as_deref(),
        )
        .is_ok_and(|a| a.id == here.id && a.window == here.window);
        shot.now.colour_fields.push(here);
        bounds.then_some((colour.mode == ColourMode::Pinned, colour.stop, colour.at))
    })
}

pub(crate) fn colour_drawn(name: &str, pinned: bool, stop: Option<usize>) {
    SHOT.with_borrow_mut(|slot| {
        if let Some(shot) = slot {
            shot.now.colour = Some(OpenColour {
                name: name.into(),
                pinned,
                stop,
            });
        }
    });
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

#[derive(Serialize)]
struct ScrollReading {
    target: String,
    window: String,
    offset: f32,
    max: f32,
    delta: f32,
    queued: bool,
}

/// After the frame has laid out every candidate, queue its container's
/// scroll for the next frame. ImGui limits it to the real range.
pub(crate) fn scroll() {
    SHOT.with_borrow_mut(|slot| {
        let Some(shot) = slot else { return };
        let Some(scroll) = &shot.pose.scroll else { return };
        match scroll_to(&shot.now.anchors, scroll) {
            Ok(reading) => {
                shot.scroll_problem = (reading.delta.abs() > 1.0).then(|| {
                    format!(
                        "row or band {:?} is {:.1} pt away from its requested position",
                        reading.target, reading.delta,
                    )
                });
                shot.scroll_reading = Some(reading);
            }
            Err(problem) => {
                shot.scroll_problem = Some(problem);
                shot.scroll_reading = None;
            }
        }
    });
}

pub(crate) fn pending_scroll() -> Option<String> {
    SHOT.with_borrow(|slot| {
        let reading = slot.as_ref()?.scroll_reading.as_ref()?;
        reading.queued.then(|| format!("Scroll to {}", reading.target))
    })
}

fn scroll_to(anchors: &[Anchor], scroll: &Scroll) -> Result<ScrollReading, String> {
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
        let offset = w.Scroll.y;
        let max = w.ScrollMax.y.max(0.0);
        let clamped = (offset + delta).clamp(0.0, max);
        let queued = delta.abs() > 1.0 && (offset - clamped).abs() > 0.5;
        if queued {
            sys::igSetScrollY_WindowPtr(raw, clamped);
        }
        Ok(ScrollReading {
            target: scroll.target.clone(),
            window: a.window.clone(),
            offset,
            max,
            delta,
            queued,
        })
    }
}

/// Show the requested pane within its normal dock, in the next frame.
pub(crate) fn reveal(app: &mut App) -> Option<[f32; 4]> {
    SHOT.with_borrow_mut(|slot| {
        let shot = slot.as_mut()?;
        if shot
            .pose
            .colour
            .as_ref()
            .is_some_and(|c| c.mode == ColourMode::Pinned)
        {
            let screen = app.frame.panes.key();
            shot.layouts
                .entry(screen)
                .or_insert_with(|| app.frame.panes.edit(screen).clone());
        }
        for id in &shot.pose.closed {
            let open = app.frame.panes.seen.iter().find(|p| p.id == id && p.home.is_some() && p.open).map(|p| p.place);
            if let Some(place) = open {
                let screen = app.frame.panes.key();
                let layout = app.frame.panes.edit(screen);
                shot.layouts.entry(screen).or_insert_with(|| layout.clone());
                if crate::app::panes::stays(id) {
                    layout.away.insert(place);
                } else {
                    layout.shut.insert(id.clone());
                }
            }
        }
        let id = shot.pose.focus.as_deref()?;
        let p = app.frame.panes.seen.iter().find(|p| p.id == id)?;
        if let Some(rect) = p.rect {
            return Some(rect);
        }
        let (id, place) = (p.id, p.place);
        let screen = app.frame.panes.key();
        let layout = app.frame.panes.edit(screen);
        shot.layouts.entry(screen).or_insert_with(|| layout.clone());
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
    fn tour_pose_validates_package_move_dialog_intent() {
        for (request, valid) in [
            (json!({"package_move": {"from": "a", "to": "b"}}), true),
            (json!({"package_move": {"from": "a", "new_name": "A package"}}), true),
            (json!({"package_move": {"from": "a"}}), false),
            (json!({"package_move": {"from": "a", "to": "b", "new_name": "A package"}}), false),
            (json!({"package_move": {"from": "a", "to": "b"}, "close_level": true}), false),
        ] {
            let pose: Pose = serde_json::from_value(request).unwrap();
            assert_eq!(pose.validate().is_ok(), valid);
        }
    }

    #[test]
    fn tour_pose_hides_home_only_inside_the_capture() {
        assert!(home_tab());
        {
            let pose = serde_json::from_value(json!({"home_tab": false})).unwrap();
            let _shot = Capture::start(pose);
            assert!(!home_tab());
        }
        assert!(home_tab());
    }

    #[test]
    fn tour_pose_rejects_unknown_fields_and_duplicate_folds() {
        let conflict: Pose = serde_json::from_value(json!({"focus":"level","closed":["level"]})).unwrap();
        assert!(conflict.validate().is_err());
        assert!(serde_json::from_value::<Pose>(json!({"focus": "level", "typo": true})).is_err());
        let pose: Pose = serde_json::from_value(json!({"folds": [
            {"target": "Properties", "open": true}, {"target": "properties", "open": false}
        ]}))
        .unwrap();
        assert!(pose.validate().is_err());
    }

    #[test]
    fn tour_pose_resolves_picker_choices_by_exact_id_or_unique_caption() {
        let choices = [
            ("level-1", "Coagulation"),
            ("level-2", "Zanzibar"),
            ("level-3", "Zanzibar"),
        ];
        assert_eq!(
            pick_index("LEVEL-2", choices).unwrap(),
            (1, "level-2".to_owned())
        );
        assert!(pick_index("Zanzibar", choices).is_err());
        assert!(pick_index("Zanzi", choices).is_err());
    }

    #[test]
    fn tour_pose_resolves_a_real_editable_shortcut_and_leaves_play_fixed() {
        let rows = shortcuts::defaults();
        let request = |context: &str, key: &str| Shortcut {
            context: context.into(),
            key: key.into(),
            conflict: "F5".into(),
        };
        let movement = shortcut_index(&request("scene", "G"), &rows).unwrap();
        let play = bindings::parse("F5").unwrap();
        assert!(!bindings::conflicts(&bindings::defaults(), movement, play).is_empty());
        assert!(shortcut_index(&request("global", "F5"), &rows).is_err());
    }
}
