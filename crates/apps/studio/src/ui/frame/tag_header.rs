//! Tag metadata shared by the shell and tag.view. Fallback documents have
//! one options bar. Save, the package target and history belong to the shell.
use super::{Address, App, frame};
use crate::app::frame::Scope;
use crate::app::live::Target;
use crate::app::tag_doc::Access;

/// What tag.view reports: the maps edits reach (the package is
/// the write target's), or why nothing here can be changed.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Writes {
    To(String),
    ReadOnly(String),
}

/// The document supplies access and the index counts the maps holding the tag.
pub(super) fn writes(access: Option<&Access>, scope: &Scope, maps: Option<usize>) -> Writes {
    match access {
        Some(Access::Read(why)) | Some(Access::None(why)) => return Writes::ReadOnly((*why).to_owned()),
        None | Some(Access::Edit) => {}
    }
    Writes::To(reach_words(scope, maps))
}

/// The reach reported by `tag.view`.
pub(super) fn reach_words(scope: &Scope, maps: Option<usize>) -> String {
    match (scope, maps) {
        (Scope::Level(map), _) => format!("{map} only"),
        (Scope::Everywhere, Some(n)) => format!("every map ({n})"),
        (Scope::Everywhere, None) => "every map".to_owned(),
    }
}

/// The scope as `tag.view` says it, for tag `id`: the package edits
/// are saved into (`package` its id, `label` its name), the maps they reach
/// (`reach` the displayed scope, `maps` how many hold the tag, null while the
/// index is not ready), and `read_only` the reason nothing here can be
/// changed (null when it can).
pub(crate) fn scope_json(app: &mut App, id: map::TagId) -> serde_json::Value {
    let Some(a) = app.tag_address(id) else { return serde_json::Value::Null };
    let maps = app.index().ok().and_then(|ix| ix.reach(&a)).map(|m| m.len());
    let package = app.write_target_name();
    let label = app.package_name(&package);
    let Address::Tag { key, .. } = &a else { return serde_json::Value::Null };
    let front = app
        .frame
        .chain
        .current()
        .filter(|l| matches!(&l.address, Address::Tag { key: k, .. } if k == key))
        .map(|l| l.scope.clone());
    let scope = front.unwrap_or_else(|| app.loaded_map().map_or(Scope::Everywhere, |m| Scope::Level(m.to_owned())));
    let scope = app.browsing().map_or(scope, |m| Scope::Level(m.to_owned()));
    let access = app.shown_tags().tag(id).map(|t| t.access.clone());
    let reach = reach_words(&scope, maps);
    let read_only = match writes(access.as_ref(), &scope, maps) {
        Writes::To(_) => None,
        Writes::ReadOnly(why) => Some(why),
    };
    serde_json::json!({"package": package, "label": label, "reach": reach, "maps": maps, "read_only": read_only})
}

/// The game named in the tag menu, omitted for Halo 2.
pub(crate) fn foreign_game(app: &App) -> Option<&'static str> {
    app.loaded_halo1().map(|_| "Halo 1")
}

/// How edits reach a game in the status bar. A connected game can need the
/// next spawn, a rebuild, or the owner's intervention.
pub(crate) fn delivery(target: Target, issue: Option<crate::play::issues::Kind>) -> (&'static str, &'static str) {
    use crate::play::issues::Kind;
    match (target, issue) {
        (_, Some(Kind::Mismatch | Kind::Refused)) => ("Blocked", "The game refused an edit. See Changes, at the foot of the window, for details."),
        (_, Some(Kind::Reload)) => ("Reload needed", "The game needs a map reload to apply this edit."),
        (Target::Off, _) => ("Draft", "Local preview only. Open the same map in the game to see live edits."),
        (Target::Attached { edit: false }, _) => ("View only", "Sending edits to the attached game is off."),
        (_, Some(Kind::Waiting)) => ("Pending", "An edit is waiting for the game."),
        _ => ("Live edits", "Sending supported edits as you work. Some fields take effect at the next use or spawn."),
    }
}

/// The game issue of tag `id` that matters most: a refusal over a reload
/// over a wait.
pub(crate) fn issue_of(app: &App, id: map::TagId) -> Option<crate::play::issues::Kind> {
    let link = app.pairing.link.as_ref()?;
    link.issues
        .iter()
        .filter(|r| r.target["tag"].as_u64() == Some(u64::from(id.0)))
        .max_by_key(|r| match r.kind {
            crate::play::issues::Kind::Waiting => 0,
            crate::play::issues::Kind::Reload => 1,
            _ => 2,
        })
        .map(|r| r.kind)
}

/// The fallback frame already reserves the options row (grid::TABS_H).
/// Nothing else is inset above it, including on narrow windows.
pub(super) fn height(_: &frame::Link, _: f32) -> f32 {
    0.0
}

/// Shortcuts and the view switch both change the drawn link in place.
pub(super) fn select_lens(app: &mut App, lens: &str) {
    crate::ui::screens::tag::show(app, lens);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_routing_never_hides_a_reload_or_rejection() {
        use crate::play::issues::Kind;
        assert_eq!(delivery(Target::Own, None).0, "Live edits");
        assert_eq!(delivery(Target::Off, None).0, "Draft");
        assert_eq!(delivery(Target::Attached { edit: false }, None).0, "View only");
        assert_eq!(delivery(Target::Own, Some(Kind::Reload)).0, "Reload needed");
        assert_eq!(delivery(Target::Own, Some(Kind::Mismatch)).0, "Blocked");
    }

    #[test]
    fn the_scope_tells_this_map_from_every_map_and_read_only() {
        let level = Scope::Level("outskirts".into());
        let access = Access::Edit;
        let edit = Some(&access);
        assert_eq!(writes(edit, &level, Some(3)), Writes::To("outskirts only".into()));
        assert_eq!(writes(edit, &Scope::Everywhere, Some(3)), Writes::To("every map (3)".into()));
        assert_eq!(writes(edit, &Scope::Everywhere, None), Writes::To("every map".into()));
        // Before the document is read, the chip still names the target.
        assert_eq!(writes(None, &level, None), Writes::To("outskirts only".into()));
        let why = "Shipped tags are read-only (the disc's). Copy it to a package to change it.";
        let read = Access::Read(why);
        assert_eq!(writes(Some(&read), &level, Some(3)), Writes::ReadOnly(why.into()));
    }
}
