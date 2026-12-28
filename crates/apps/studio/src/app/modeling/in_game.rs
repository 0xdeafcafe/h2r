//! How far a geometry edit has reached the paired game, whose picture the
//! World is.

use geometry_edit::{Target, TargetKind, WriteClass};
use serde_json::Value;

use super::App;

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// How far open target `t`'s edit has reached the paired game: `None` while
    /// it is not open, has no edit and nothing of it waits in Pending, or
    /// the session is still over a map no longer open.
    pub fn modeling_in_game(&self, t: Target) -> Option<InGame> {
        if self.modeling.for_rev != Some(self.session.world_rev()) {
            return None;
        }
        // One made of a file reaches a game with the file.
        if self.modeling.session.is_apart(t) {
            return None;
        }
        let class = self.modeling.session.class(t)?;
        in_game(t, class, self.play_edits_blocked().as_deref(), self.pairing.pending.as_slice())
    }

    /// The furthest-behind [`Self::modeling_in_game`] of the whole BSP's
    /// own targets (`Desk::whole_targets`): its strip's one line. Other
    /// open targets (a model section, a `coll` BSP, another structure) are
    /// not the whole BSP's.
    pub fn geometry_in_game(&self) -> Option<InGame> {
        self.desk().whole_targets()
            .into_iter()
            .filter_map(|t| self.modeling_in_game(t))
            .max_by_key(InGame::rank)
    }

    /// Why Play sends no edit now, as Play last published it
    /// (`Play::edits_blocked`): "not paired" before Play has published.
    pub(in crate::app) fn play_edits_blocked(&self) -> Option<String> {
        match &self.pairing.published {
            None => Some(NOT_PAIRED.to_owned()),
            Some(p) => p["edits_blocked"].as_str().map(str::to_owned),
        }
    }
}

/// `Play::edits_blocked`'s reasons the panel words itself.
const NOT_PAIRED: &str = "not paired";
const VIEW_MODE: &str = "View mode";

/// How far a geometry edit has reached the paired game. The World draws
/// only that game, so an edit can show only once the game has taken it
/// (`play/raw_sync.rs` for the mesh, `play/collision_sync.rs` for a
/// collision BSP); Studio draws no second copy of the level over it
/// (docs/tools/mesh-edit/modeling.md, "In the World"). Pending says what
/// the game has not acknowledged; an empty Pending says the game took the
/// bytes, not that the picture already shows them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InGame {
    /// Nothing of it is pending: the game acknowledged the bytes. `grown`:
    /// the section went as a new block, which shows once it pages in and
    /// the native world reloads. `model`: a render model's section, which
    /// shows in each native copy of the model after that copy reloads.
    Taken { grown: bool, model: bool },
    /// In Pending as `now`: on its way. `grown`: the level rebuilds for a
    /// moment while the section's new block pages in.
    Sending { grown: bool },
    /// The mesh went, but a tag block of the edit grows (a sculpted
    /// structure's portal), which the game's copy has no room for: it
    /// takes effect on a reload. The row's reason.
    GrownBlock(String),
    /// Play sends no edit: no game is paired.
    NotPaired,
    /// Play sends no edit: the paired game is in View mode.
    ViewMode,
    /// Play sends no edit, for this reason (another map, a refused game).
    Blocked(String),
    /// Held under Reload with this reason: the game cannot take it live.
    AfterReload(String),
    /// The game answered that it holds other bytes than Studio sent.
    Conflict(String),
}

impl InGame {
    /// The order the whole BSP's line picks from: the furthest behind wins.
    fn rank(&self) -> u8 {
        match self {
            InGame::Taken { grown: false, .. } => 0,
            InGame::Taken { grown: true, .. } => 1,
            InGame::Sending { grown: false } => 2,
            InGame::Sending { grown: true } => 3,
            InGame::GrownBlock(_) => 4,
            InGame::NotPaired | InGame::ViewMode | InGame::Blocked(_) => 5,
            InGame::AfterReload(_) => 6,
            InGame::Conflict(_) => 7,
        }
    }

    /// Whether the whole edit has gone, or is going, to the game live.
    pub fn sent(&self) -> bool {
        matches!(self, InGame::Taken { .. } | InGame::Sending { .. })
    }

    /// The panel's line.
    pub fn line(&self) -> String {
        match self {
            InGame::Taken { model: true, .. } => {
                "Sent: the game took it; each copy of the model shows it once that copy reloads".into()
            }
            InGame::Taken { grown: false, .. } => "Sent: the game took it, nothing of it is pending".into(),
            InGame::Taken { grown: true, .. } => {
                "Sent: the game took the new block; the section shows once it pages in and the level reloads".into()
            }
            InGame::Sending { grown: false } => "Sending to the game: it shows on the next frame once taken".into(),
            InGame::Sending { grown: true } => {
                "Sending to the game: the level rebuilds for a moment, then the section shows".into()
            }
            InGame::GrownBlock(why) => format!("Partly after a reload: {why}"),
            InGame::NotPaired => "Not in the World: no game is paired".into(),
            InGame::ViewMode => "Not sent: the paired game is in View mode".into(),
            InGame::Blocked(why) => format!("Not sent to the game: {why}"),
            InGame::AfterReload(why) => format!("Shows after a reload: {why}"),
            InGame::Conflict(why) => format!("Conflict with the game: {why}"),
        }
    }

    /// What to do to see it, when the World does not show all of it yet.
    pub fn hint(&self) -> Option<&'static str> {
        match self {
            InGame::Taken { .. } | InGame::Sending { .. } | InGame::Blocked(_) => None,
            InGame::GrownBlock(_) => {
                Some("The rest of the edit went to the game. Reload map in Play's Pending list applies the grown block.")
            }
            InGame::NotPaired => Some("The World draws the paired game. Play the map to see the edit: Play sends it to the game."),
            InGame::ViewMode => Some("Turn on Send edits to game in Play to send it."),
            InGame::AfterReload(_) => Some(
                "Until then the World shows what the game last took. Reload map in Play's Pending list to see it, or undo the edit.",
            ),
            InGame::Conflict(_) => Some("Send in Play's Pending list tries again; Reload map there starts the game from the file."),
        }
    }
}

/// [`InGame`] for target `t`, whose edit is of `class`, from why Play
/// sends nothing (`blocked`, `Play::edits_blocked`) and Pending's rows
/// (`play::tag_sync::row`: `doc`, `tag`, `path`, `effect`, `why`,
/// `conflict`, `grown`). A target's rows are the ones whose path is its
/// id: the mesh's (`geometry`) or a `coll` BSP's (`collision`). A cluster
/// also reads its structure's level collision row, and a structure target
/// (cluster, instanced geometry) the structure's grown block rows
/// (`geometry`, path `grown:<block>:<pair>`, `tag` its structure). `None`
/// with no edit and no row.
pub fn in_game(t: Target, class: WriteClass, blocked: Option<&str>, pending: &[Value]) -> Option<InGame> {
    let id = t.id();
    let structure = matches!(t.kind, TargetKind::Cluster | TargetKind::InstanceDef);
    let level = (t.kind == TargetKind::Cluster).then(|| format!("structure_collision:{:08x}:0", t.tag.0));
    let tag = format!("{:#010x}", t.tag.0);
    let grown_block = |r: &Value| {
        structure
            && r["doc"] == "geometry"
            && r["tag"] == tag.as_str()
            && r["path"].as_str().is_some_and(|p| p.starts_with("grown:"))
    };
    let rows: Vec<&Value> = pending
        .iter()
        .filter(|r| matches!(r["doc"].as_str(), Some("geometry" | "collision")))
        .filter(|r| r["path"].as_str().is_some_and(|p| p == id || level.as_deref() == Some(p)) || grown_block(r))
        .collect();
    if class == WriteClass::Unchanged && rows.is_empty() {
        return None;
    }
    match blocked {
        Some(NOT_PAIRED) => return Some(InGame::NotPaired),
        Some(VIEW_MODE) => return Some(InGame::ViewMode),
        Some(why) => return Some(InGame::Blocked(why.to_owned())),
        None => {}
    }
    let why = |r: &Value| {
        let why = r["why"].as_str().unwrap_or_default();
        if r["doc"] == "collision" && t.kind == TargetKind::Cluster {
            format!("level collision: {why}")
        } else {
            why.to_owned()
        }
    };
    let grown = class == WriteClass::Grown;
    let model = t.kind == TargetKind::ModeSection;
    rows.into_iter()
        .map(|r| {
            if r["conflict"] == true {
                InGame::Conflict(why(r))
            } else if grown_block(r) && r["effect"] != "now" {
                InGame::GrownBlock(why(r))
            } else if r["effect"] == "now" {
                InGame::Sending { grown: grown || r["grown"] == true }
            } else {
                InGame::AfterReload(why(r))
            }
        })
        .max_by_key(InGame::rank)
        .or(Some(InGame::Taken { grown, model }))
}

#[cfg(test)]
mod tests {
    use geometry_edit::mesh_edit::MeshOp;

    use super::*;
    use crate::app::Action;
    use crate::app::modeling::ModelAction;

    fn cluster() -> Target {
        Target::new(TargetKind::Cluster, scenario_edit::fixture::id(4), 0)
    }

    fn row(doc: &str, path: &str, effect: &str, why: &str) -> Value {
        serde_json::json!({"doc": doc, "path": path, "effect": effect, "why": why})
    }

    #[test]
    fn an_unedited_target_with_nothing_pending_has_no_line() {
        assert_eq!(in_game(cluster(), WriteClass::Unchanged, None, &[]), None);
        assert_eq!(in_game(cluster(), WriteClass::Unchanged, Some(NOT_PAIRED), &[]), None);
    }

    #[test]
    fn with_no_game_or_in_view_mode_the_edit_is_not_in_the_world_and_says_what_to_do() {
        let t = cluster();
        let off = in_game(t, WriteClass::Grown, Some(NOT_PAIRED), &[]).unwrap();
        assert_eq!(off, InGame::NotPaired);
        assert!(!off.sent());
        assert!(off.hint().unwrap().contains("Play the map"));
        let view = in_game(t, WriteClass::InPlace, Some(VIEW_MODE), &[]).unwrap();
        assert_eq!(view, InGame::ViewMode);
        assert!(view.hint().unwrap().contains("Send edits to game"));
        let other = in_game(t, WriteClass::InPlace, Some("the game runs zanzibar"), &[]).unwrap();
        assert_eq!(other.line(), "Not sent to the game: the game runs zanzibar");
    }

    #[test]
    fn a_paired_edit_reads_its_own_pending_row() {
        let t = cluster();
        let other = Target::new(TargetKind::Cluster, t.tag, 1);
        // Nothing pending: the game took the bytes, which is all Pending can say.
        let taken = in_game(t, WriteClass::InPlace, None, &[]).unwrap();
        assert_eq!(taken, InGame::Taken { grown: false, model: false });
        assert!(taken.line().contains("took it") && !taken.line().contains("World shows"), "{}", taken.line());
        assert_eq!(in_game(t, WriteClass::Grown, None, &[]), Some(InGame::Taken { grown: true, model: false }));
        // Another cluster's row is not this one's.
        let elsewhere = [row("geometry", &other.id(), "reload", "not loaded")];
        assert_eq!(in_game(t, WriteClass::InPlace, None, &elsewhere), Some(InGame::Taken { grown: false, model: false }));
        // A topology change on its way: the level rebuilds for a moment.
        let mut sending = row("geometry", &t.id(), "now", "a grown section: the level rebuilds for a moment");
        sending["grown"] = serde_json::json!(true);
        let s = in_game(t, WriteClass::Grown, None, &[sending]).unwrap();
        assert_eq!(s, InGame::Sending { grown: true });
        assert!(s.sent() && s.hint().is_none());
        assert!(s.line().contains("rebuilds"));
    }

    #[test]
    fn a_held_or_conflicting_row_names_its_reason_and_the_furthest_behind_wins() {
        let t = cluster();
        let held = row("geometry", &t.id(), "reload", "the section is bucket-lit");
        let r = in_game(t, WriteClass::Grown, None, std::slice::from_ref(&held)).unwrap();
        assert_eq!(r, InGame::AfterReload("the section is bucket-lit".into()));
        assert!(!r.sent());
        assert!(r.hint().unwrap().contains("Reload map"));
        // The structure's level collision row is read for a cluster, named.
        let level = format!("structure_collision:{:08x}:0", t.tag.0);
        let mut conflict = row("collision", &level, "now", "the game holds other blocks");
        conflict["conflict"] = serde_json::json!(true);
        let c = in_game(t, WriteClass::InPlace, None, &[held, conflict.clone()]).unwrap();
        assert_eq!(c, InGame::Conflict("level collision: the game holds other blocks".into()));
        // An undo on its way back to the file still has its line.
        let undo = row("geometry", &t.id(), "now", "moved vertices show on the next frame");
        assert_eq!(in_game(t, WriteClass::Unchanged, None, &[undo]), Some(InGame::Sending { grown: false }));
        // A model section does not read a structure's collision.
        let mode = Target::new(TargetKind::ModeSection, t.tag, 0);
        let taken = in_game(mode, WriteClass::InPlace, None, &[conflict]).unwrap();
        assert_eq!(taken, InGame::Taken { grown: false, model: true });
        assert!(taken.line().contains("once that copy reloads"), "a taken model edit does not claim the World shows it");
    }

    #[test]
    fn a_grown_portal_block_of_the_structure_is_partly_after_a_reload() {
        let t = cluster();
        let portal = serde_json::json!({
            "doc": "geometry",
            "tag": format!("{:#010x}", t.tag.0),
            "path": "grown:portal vertices:0x00001000",
            "effect": "reload",
            "why": "the portal vertices block grows; it takes effect on a reload",
        });
        let r = in_game(t, WriteClass::InPlace, None, std::slice::from_ref(&portal)).unwrap();
        assert_eq!(r, InGame::GrownBlock("the portal vertices block grows; it takes effect on a reload".into()));
        assert!(!r.sent());
        assert!(r.hint().unwrap().contains("Reload map"));
        // The mesh still on its way does not hide the block that waits.
        let sending = row("geometry", &t.id(), "now", "moved vertices show on the next frame");
        assert!(matches!(in_game(t, WriteClass::InPlace, None, &[sending, portal.clone()]), Some(InGame::GrownBlock(_))));
        // Another structure's block, or a model section, is not this one's.
        let other = Target::new(TargetKind::Cluster, scenario_edit::fixture::id(5), 0);
        assert_eq!(in_game(other, WriteClass::InPlace, None, std::slice::from_ref(&portal)), Some(InGame::Taken { grown: false, model: false }));
        let mode = Target::new(TargetKind::ModeSection, t.tag, 0);
        assert_eq!(in_game(mode, WriteClass::InPlace, None, &[portal]), Some(InGame::Taken { grown: false, model: true }));
    }

    #[test]
    fn the_app_reads_play_s_published_state_and_pending_for_an_open_cluster() {
        use scenario_edit::fixture;
        let dir = std::env::temp_dir().join(format!("h2s-modeling-in-game-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let map = dir.join("textured.map");
        std::fs::write(&map, fixture::fixture_with_textured_level()).unwrap();
        let mut app = App::new();
        app.set_data_root(dir.join("data"));
        app.dispatch(Action::OpenSource(map));
        let t = cluster();
        app.dispatch(Action::Model(ModelAction::Open(t)));
        assert_eq!(app.modeling_in_game(t), None, "open, not edited");
        let mesh = app.modeling.session.mesh(t).expect("open").clone();
        let v = mesh.vert_ids().next().expect("a vertex");
        let [x, y, z] = mesh.position(v);
        app.modeling
            .session
            .apply(t, &[MeshOp::MoveVerts { moves: vec![(v.0, [x, y, z + 0.5])] }], None)
            .expect("moved");
        // Before Play has published anything there is no game.
        assert_eq!(app.modeling_in_game(t), Some(InGame::NotPaired));
        app.pairing.published = Some(serde_json::json!({"state": "connected", "edits_blocked": "View mode"}));
        assert_eq!(app.modeling_in_game(t), Some(InGame::ViewMode));
        app.pairing.published = Some(serde_json::json!({"state": "connected", "edits_blocked": null}));
        assert_eq!(app.modeling_in_game(t), Some(InGame::Taken { grown: false, model: false }));
        app.pairing.pending.push(row("geometry", &t.id(), "now", "moved vertices show on the next frame"));
        assert_eq!(app.modeling_in_game(t), Some(InGame::Sending { grown: false }));
        // The whole BSP's line reads only the whole BSP's targets: none is open.
        assert!(app.desk().whole_targets().is_empty());
        assert_eq!(app.geometry_in_game(), None, "an edited cluster outside the whole BSP is not its line");
        let _ = std::fs::remove_dir_all(dir);
    }
}
