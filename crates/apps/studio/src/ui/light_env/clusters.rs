//! The Cluster light section under Sun (docs/apps/studio/cluster-light.md):
//! the cluster the World camera stands in (or one by index), its record as
//! the game holds it, and its hand edit: the ambient hemisphere, the bounce
//! and up to four lights, each part marked live, pending or saved. The
//! state and the setters are `app::environment::clusters`'s; drawing the
//! section is what asks the game for reads.
use agent_proto_render::{CLUSTER_MAX_BOUNCE_SCALE, CLUSTER_MAX_LIGHTS, RenderCluster, RenderClusterOverride};
use dear_imgui_rs::Ui;

use crate::app::App;
use crate::app::environment::clusters::{self, Clusters, Target};
use crate::theme::{self, ValueBar};
use crate::ui::controls::{self, Mark, ToolItem};

/// Where a part of the override stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum State {
    /// As built: no override of it anywhere.
    Built,
    /// In the game and the same in the saved file.
    Saved,
    /// In the game, not as saved.
    Live,
    /// Sent or about to be: not in the game yet.
    Pending,
}

impl State {
    fn word(self) -> &'static str {
        match self {
            Self::Built => "as built",
            Self::Saved => "saved",
            Self::Live => "live, not saved",
            Self::Pending => "pending",
        }
    }

    fn colour(self) -> [f32; 4] {
        match self {
            Self::Built => theme::FAINT,
            Self::Saved => theme::DIM,
            Self::Live | Self::Pending => theme::WARN,
        }
    }
}

/// Where the part `part` of cluster `index`'s override stands.
pub(super) fn state_of<T: PartialEq>(c: &Clusters, index: u32, part: impl Fn(&RenderClusterOverride) -> Option<T>) -> State {
    let live = c.live_of(index).and_then(&part);
    if let Some(p) = c.pending.get(&index) {
        let next = p.as_ref().and_then(&part);
        if next != live {
            return State::Pending;
        }
    }
    let saved = c.source_of(index).and_then(&part);
    match (live, saved) {
        (None, None) => State::Built,
        (l, s) if l == s => State::Saved,
        _ => State::Live,
    }
}

fn tag(ui: &Ui, s: State) {
    ui.same_line();
    ui.text_colored(s.colour(), s.word());
}

pub(super) fn section(ui: &Ui, app: &mut App) {
    let root = app.data_root();
    let c = &mut app.pairing.environment.clusters;
    c.wanted = true;
    theme::group_header(ui, "Cluster light");
    if c.map().is_none() {
        ui.text_wrapped(c.note.as_deref().unwrap_or("Waiting for the game's cluster light"));
        return;
    }
    let mut said = None;
    target_row(ui, c);
    if let Some(cluster) = c.shown().cloned() {
        found_row(ui, c);
        if let Err(why) = record(ui, c, &cluster) {
            said = Some(why);
        }
    } else {
        ui.text_wrapped(c.note.as_deref().unwrap_or(match c.target {
            Target::Camera => "The camera stands in no cluster",
            Target::Index(_) => "Reading the cluster",
        }));
    }
    if let Some(why) = file_row(ui, c, &root) {
        said = Some(why);
    }
    if said.is_some() {
        c.said = said;
    }
    if let Some(why) = &c.read_only {
        controls::note(ui, why, Some(theme::WARN));
    }
    if let Some(s) = &c.said {
        controls::note(ui, s, Some(theme::DIM));
    }
}

/// At camera or By index, and the index.
fn target_row(ui: &Ui, c: &mut Clusters) {
    let mut which = usize::from(matches!(c.target, Target::Index(_)));
    if theme::segmented(ui, "env-cluster-target", &["At camera", "By index"], &mut which) {
        c.aim(if which == 0 { Target::Camera } else { Target::Index(c.chosen.unwrap_or(0)) });
    }
    ui.set_item_tooltip("Show the cluster the World camera stands in, followed as it moves, or one by its index");
    if let Target::Index(i) = c.target {
        ui.same_line();
        ui.set_next_item_width(96.0);
        let mut v = i as i32;
        if ui.input_int("##env-cluster-index", &mut v) {
            c.aim(Target::Index(v.max(0) as u32));
        }
    }
    if let Some(info) = &c.info {
        ui.same_line();
        ui.text_disabled(format!("of {}", info.count));
    }
}

/// The clusters the camera stands in, when it is more than one.
fn found_row(ui: &Ui, c: &mut Clusters) {
    let Some(info) = &c.info else { return };
    if info.clusters.len() < 2 {
        return;
    }
    let found: Vec<u32> = info.clusters.iter().map(|k| k.index).collect();
    ui.text_disabled("Overlapping here:");
    for i in found {
        ui.same_line();
        if ui.selectable_config(format!("{i}##env-cluster-found-{i}")).selected(c.chosen == Some(i)).size([0.0, 0.0]).build() {
            c.chosen = Some(i);
        }
    }
}

/// The shown cluster's record and its edit.
fn record(ui: &Ui, c: &mut Clusters, k: &RenderCluster) -> Result<(), String> {
    let i = k.index;
    let cur = c.current(i).unwrap_or_default();
    ui.text(format!("Cluster {i}"));
    ui.same_line();
    ui.text_disabled(format!("open to the sky {:.0}%", k.openness * 100.0));

    // Ambient: the hemisphere's upper and lower colours.
    let mut on = cur.hemi.is_some();
    let [mut up, mut low] = cur.hemi.unwrap_or([k.upper, k.ground]);
    let grey = theme::off(ui, c.read_only.as_deref());
    let toggled = theme::checkbox(ui, "Override ambient##env-cluster-hemi", &mut on);
    drop(grey);
    tag(ui, state_of(c, i, |e| e.hemi));
    let grey = theme::off(ui, c.read_only.as_deref());
    let mut painted = controls::swatch(ui, "env-cluster-up", &mut up, "The sky half's ambient colour");
    ui.same_line();
    painted |= controls::swatch(ui, "env-cluster-low", &mut low, "The ground half's ambient colour");
    drop(grey);
    ui.same_line();
    ui.text_disabled(format!("built {} / {}", colour_text(k.upper), colour_text(k.ground)));
    // Touching a colour turns the override on.
    if painted || (toggled && on) {
        c.edit(i, |e| e.hemi = Some([up, low]))?;
    } else if toggled {
        c.edit(i, |e| e.hemi = None)?;
    }

    // Bounce.
    let mut bounce = cur.bounce.unwrap_or(1.0);
    let bar = ValueBar { label: "Bounce", lo: 0.0, hi: CLUSTER_MAX_BOUNCE_SCALE, decimals: 2, unit: "\u{d7}" };
    let grey = theme::off(ui, c.read_only.as_deref());
    let moved = controls::value_bar(ui, "env-cluster-bounce", &mut bounce, 150.0, bar);
    drop(grey);
    ui.set_item_tooltip(format!("A scale on the bounce light (built {}); 1 is as built", colour_text(k.bounce)));
    tag(ui, state_of(c, i, |e| e.bounce.map(f32::to_bits)));
    if cur.bounce.is_some() {
        ui.same_line();
        let back = ToolItem::new(Mark::Font(theme::icon::UNDO), "env-cluster-bounce-back", "The bounce as built");
        if controls::icon_tool(ui, &back.off(c.read_only.clone())) {
            c.edit(i, |e| e.bounce = None)?;
        }
    }
    if moved {
        c.edit(i, |e| e.bounce = Some(bounce))?;
    }

    // Lights: held first, then the spares and why they are out.
    let held: Vec<u32> = cur.lights.clone().unwrap_or_else(|| k.lights.iter().map(|l| l.id).collect());
    ui.text(format!("Lights {} / {CLUSTER_MAX_LIGHTS}", held.len()));
    tag(ui, state_of(c, i, |e| e.lights.clone()));
    if cur.lights.is_some() {
        ui.same_line();
        let back = ToolItem::new(Mark::Font(theme::icon::UNDO), "env-cluster-lights-back", "The lights as built: the strongest four");
        if controls::icon_tool(ui, &back.off(c.read_only.clone())) {
            c.edit(i, |e| e.lights = None)?;
        }
    }
    let mut toggle = None;
    for l in k.lights.iter().chain(&k.spare) {
        let mut on = held.contains(&l.id);
        let full = !on && held.len() >= CLUSTER_MAX_LIGHTS;
        let grey = theme::off(
            ui,
            if let Some(why) = c.read_only.as_deref() {
                Some(why)
            } else if full {
                Some("The light limit is reached: turn one off first")
            } else {
                None
            },
        );
        if theme::checkbox(ui, &format!("Light {}##env-cluster-light-{}", l.id, l.id), &mut on) {
            toggle = Some(l.id);
        }
        drop(grey);
        ui.same_line();
        let why = if k.lights.iter().any(|h| h.id == l.id) {
            match l.why {
                agent_proto_render::RenderClusterLightWhy::Strongest => "held: among the strongest",
                agent_proto_render::RenderClusterLightWhy::Override => "held: by the override",
            }
        } else {
            clusters::spare_why(k)
        };
        ui.text_disabled(format!("strength {:.2} \u{b7} {why}", l.strength));
        if full {
            ui.set_item_tooltip(format!("A cluster holds at most {CLUSTER_MAX_LIGHTS} lights: take one out first"));
        }
    }
    if k.lights.is_empty() && k.spare.is_empty() {
        ui.text_disabled("No light reaches this cluster");
    }
    if let Some(id) = toggle {
        c.toggle_light(i, id)?;
    }
    if c.current(i).is_some() || c.pending.contains_key(&i) {
        let clear = ToolItem::new(Mark::Font(theme::icon::TRASH), "env-cluster-clear", "Clear this cluster's edit: back to as built");
        if controls::icon_tool(ui, &clear.off(c.read_only.clone())) {
            c.put(i, None)?;
        }
    }
    Ok(())
}

/// Save, Load, Reapply and Clear all, greyed with the reason.
fn file_row(ui: &Ui, c: &mut Clusters, root: &std::path::Path) -> Option<String> {
    controls::strip_rule(ui);
    let differs = match (&c.saved, c.effective()) {
        (Some(s), Some(e)) => s.clusters != e.clusters,
        (None, Some(e)) => !e.clusters.is_empty(),
        _ => false,
    };
    let ro = c.read_only.clone();
    let save = ToolItem::new(Mark::Font(theme::icon::SAVE), "env-cluster-save", "Save cluster light: keep these edits for this map");
    let save_off = c.read_only.as_deref()
        .or_else(|| c.replacing().then_some("Waiting for the game to confirm the cluster file"))
        .or_else(|| (!differs).then_some("Nothing changed since the last save"));
    let load = ToolItem::new(Mark::Font(theme::icon::FOLDER_OPEN), "env-cluster-load", "Load the saved file again and put it on the game");
    let again = ToolItem::new(Mark::Font(theme::icon::ROTATE), "env-cluster-reapply", "Put the saved edits on the game again");
    let none = c.saved.is_none().then_some("Nothing is saved for this map");
    let clear = ToolItem::new(Mark::Font(theme::icon::TRASH), "env-cluster-clear-all", "Clear every cluster edit in the game");
    let empty = c.effective().is_some_and(|e| e.clusters.is_empty()).then_some("No cluster is edited");
    let mut out = None;
    let mut note = |r: Result<String, String>| out = Some(r.unwrap_or_else(|e| e));
    if controls::icon_tool(ui, &save.off(save_off)) {
        note(c.save(root).map(|p| format!("Saved to {}", p.display())));
    }
    ui.same_line();
    if controls::icon_tool(ui, &load.off(ro.clone())) {
        note(c.load(root).map(|n| format!("Loading {n} saved cluster edits")));
    }
    ui.same_line();
    if controls::icon_tool(ui, &again.off(ro.clone().or(none.map(str::to_owned)))) {
        note(c.reapply().map(|n| format!("Reapplying {n} saved cluster edits")));
    }
    ui.same_line();
    if controls::icon_tool(ui, &clear.off(ro.or(empty.map(str::to_owned)))) {
        note(c.clear_all().map(|()| "Clearing every cluster edit".to_owned()));
    }
    if !c.pending.is_empty() {
        ui.same_line();
        ui.text_colored(theme::WARN, format!("{} pending", c.pending.len()));
    }
    ui.same_line();
    ui.text_disabled(clusters::path(root, c.map().unwrap_or_default()).display().to_string());
    out
}

fn colour_text([r, g, b]: [f32; 3]) -> String {
    format!("{r:.2} {g:.2} {b:.2}")
}

#[cfg(test)]
mod tests {
    use agent_proto_render::RenderClusterOverrideFile;

    use super::*;

    fn with(live: Option<f32>, pending: Option<Option<f32>>, saved: Option<f32>) -> State {
        let o = |b: Option<f32>| b.map(|b| RenderClusterOverride { bounce: Some(b), ..Default::default() });
        let file = |b: Option<f32>| RenderClusterOverrideFile { map: "m".into(), clusters: o(b).map(|e| (1, e)).into_iter().collect() };
        let mut c = Clusters::default();
        c.live = Some(file(live));
        c.saved = Some(file(saved));
        if let Some(p) = pending {
            c.pending.insert(1, o(p));
        }
        state_of(&c, 1, |e| e.bounce.map(f32::to_bits))
    }

    #[test]
    fn each_part_says_whether_it_is_built_saved_live_or_pending() {
        assert_eq!(with(None, None, None), State::Built);
        assert_eq!(with(Some(2.0), None, Some(2.0)), State::Saved);
        assert_eq!(with(Some(2.0), None, None), State::Live);
        assert_eq!(with(None, None, Some(2.0)), State::Live, "saved, cleared in the game");
        assert_eq!(with(Some(2.0), Some(Some(3.0)), Some(2.0)), State::Pending);
        assert_eq!(with(Some(2.0), Some(None), Some(2.0)), State::Pending, "a clear on its way");
        assert_eq!(with(Some(2.0), Some(Some(2.0)), Some(2.0)), State::Saved, "pending the same as live");
    }
}
