//! What the squads' parts are called: the map's palettes and blocks in
//! words, and what each element is in a line.

use scenario_edit::encounters::{self as enc, EncounterState, Finding, Severity, Target};
use scenario_edit::{BlockKind, TagRef};

use dear_imgui_rs::Ui;

use crate::app::{App, EncounterAction};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::MenuRow;
use crate::ui::kit::rename::Draft;
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::size;
use crate::viewport::encounters::{area_of, squad_of};

pub(in crate::ui::screens) const TEAMS: [&str; 8] = ["Default", "Player", "Human", "Covenant", "Flood", "Sentinel", "Heretic", "Prophet"];
pub(super) const COMBAT: [&str; 5] = ["None", "Asleep", "Idle", "Alert", "Combat"];
/// What an area of an order is for.
pub(super) const KINDS: [&str; 3] = ["", "search", "goal"];

pub(super) struct Names {
    pub characters: Vec<String>,
    pub weapons: Vec<String>,
    pub vehicles: Vec<String>,
    pub groups: Vec<String>,
    pub zones: Vec<String>,
    pub orders: Vec<String>,
}

/// The names a person can change. A starting location's name is a
/// read-only string ID, and firing points have ordinal labels.
pub(super) fn can_rename(target: Target) -> bool {
    enc::fields(target).iter().any(|field| field.name == "name" && !field.read_only)
}

pub(super) fn draft(state: &EncounterState, target: Target) -> Option<Draft<Target>> {
    if !can_rename(target) {
        return None;
    }
    let enc::Val::Text(name) = state.now.get(target, "name").ok()? else { return None };
    Some(Draft::new(target, &name))
}

pub(super) fn rename_row(
    ui: &Ui,
    state: &EncounterState,
    target: Target,
    id: &str,
    naming: &mut Option<Draft<Target>>,
    acts: &mut Vec<EncounterAction>,
) -> bool {
    let Some(draft) = naming.as_mut().filter(|draft| draft.of == target) else { return false };
    let answer = draft.row_checked(ui, &format!("{id}-rename"), size::ROW, |name| validate(state, target, name));
    if let Some(answer) = answer {
        *naming = None;
        if let Some(name) = answer {
            acts.push(rename_action(target, name));
        }
    }
    true
}

pub(super) fn rename_menu(ui: &Ui) -> bool {
    MenuRow::new("squad-rename", "Rename").icon(Icon::Label).does("Changes the name shown here").key(Bound::Own("F2")).show(ui)
}

pub(super) fn validate(state: &EncounterState, target: Target, name: &str) -> Result<(), String> {
    state.now.check_rename(target, name).map_err(|why| why.to_string())
}

pub(super) fn rename_action(target: Target, name: String) -> EncounterAction {
    EncounterAction::Set { target, fields: vec![("name".into(), enc::Val::Text(name))] }
}

/// A tag path's last part.
fn leaf(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

pub(super) fn named(list: &[String], i: i16) -> Option<&str> {
    usize::try_from(i).ok().and_then(|i| list.get(i)).map(String::as_str)
}

fn or_dash(name: Option<&str>) -> String {
    name.unwrap_or("\u{2014}").to_owned()
}

impl Names {
    pub fn read(app: &App, state: &EncounterState) -> Names {
        let scenario = app.session.scenario();
        let tag = |r: &TagRef| match scenario.and_then(|s| s.tags.get(&r.id)).and_then(|t| t.name.as_deref()) {
            Some(path) => leaf(path).to_owned(),
            None if r.is_none() => "none".to_owned(),
            None => format!("{} {:#x}", r.group, r.id.0),
        };
        let palette = |kind| scenario.map(|s| s.block(kind).palette.iter().map(tag).collect()).unwrap_or_default();
        let e = &state.now;
        Names {
            characters: e.characters.iter().map(tag).collect(),
            weapons: palette(BlockKind::Weapons),
            vehicles: palette(BlockKind::Vehicles),
            groups: e.groups.iter().map(|g| enc::name32(g, 0)).collect(),
            zones: e.zones.iter().map(|z| z.name()).collect(),
            orders: e.orders.iter().map(|o| o.name()).collect(),
        }
    }

    pub fn character(&self, i: i16) -> String {
        or_dash(named(&self.characters, i))
    }

    pub fn weapon(&self, i: i16) -> String {
        or_dash(named(&self.weapons, i))
    }

    pub fn zone(&self, i: i16) -> String {
        or_dash(named(&self.zones, i))
    }

    pub fn order(&self, i: i16) -> String {
        or_dash(named(&self.orders, i))
    }

    pub fn group(&self, i: i16) -> String {
        or_dash(named(&self.groups, i))
    }
}

/// Who member `i` of squad `s` is, and what it carries: its own, else its
/// squad's.
pub(super) fn member(state: &EncounterState, names: &Names, s: usize, i: usize) -> String {
    let (who, weapon) = member_parts(state, names, s, i);
    weapon.map_or_else(|| who.to_owned(), |w| format!("{who}, {w}"))
}

pub(super) fn member_parts<'a>(state: &EncounterState, names: &'a Names, s: usize, i: usize) -> (&'a str, Option<&'a str>) {
    let Some(squad) = state.now.squads.get(s) else { return ("", None) };
    let Some(raw) = squad.starts.get(i) else { return ("", None) };
    let own = |own: i16, squad: i16| if own >= 0 { own } else { squad };
    let who = named(&names.characters, own(enc::start_character(raw), squad.character()));
    let weapon = named(&names.weapons, own(enc::start_weapon(raw), squad.weapon()));
    (who.unwrap_or("nobody"), weapon)
}

pub(super) fn area(state: &EncounterState, zone: i16, area: i16) -> Option<String> {
    state.now.zones.get(usize::try_from(zone).ok()?)?.area_name(usize::try_from(area).ok()?)
}

/// `n` of something, in words.
pub(super) fn count(n: usize, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

/// What `target` is called, and what it is.
pub(super) fn title(state: &EncounterState, names: &Names, target: Target) -> (String, String) {
    let e = &state.now;
    match target {
        Target::Group(g) => (names.group(g as i16), "Squad group".into()),
        Target::Squad(s) => {
            let members = e.squads.get(s).map_or(0, |q| q.starts.len());
            (e.squads.get(s).map(enc::Squad::name).unwrap_or_default(), count(members, "member"))
        }
        Target::Start(s, i) => {
            let squad = e.squads.get(s).map(enc::Squad::name).unwrap_or_default();
            let own = e.squads.get(s).and_then(|q| state.start_name(q.starts.get(i)?));
            let place = own.map_or_else(|| format!("member {}", i + 1), str::to_owned);
            (squad, format!("{place}, {}", member(state, names, s, i)))
        }
        Target::Zone(z) => (names.zone(z as i16), count(e.zones.get(z).map_or(0, |z| z.areas.len()), "area")),
        Target::Area(z, a) => {
            let points = e.zones.get(z).map_or(0, |z| z.area_positions(a).len());
            (area(state, z as i16, a as i16).unwrap_or_default(), count(points, "firing point"))
        }
        Target::Position(z, _) => {
            let area = area_of(state, Some(target)).and_then(|(_, a)| area(state, z as i16, a as i16));
            (area.unwrap_or_else(|| names.zone(z as i16)), "Firing point".into())
        }
        Target::Order(o) => (names.order(o as i16), "Order".into()),
    }
}

pub(super) const fn icon(target: Target) -> Icon {
    match target {
        Target::Group(_) => Icon::Group,
        Target::Squad(_) => Icon::Squad,
        Target::Start(..) => Icon::Encounter,
        Target::Zone(_) => Icon::Layers,
        Target::Area(..) => Icon::Marquee,
        Target::Position(..) => Icon::Target,
        Target::Order(_) => Icon::List,
    }
}

pub(super) const fn severity_icon(s: Severity) -> Icon {
    match s {
        Severity::Error => Icon::Error,
        Severity::Warning => Icon::Warning,
        Severity::Info => Icon::Info,
    }
}

/// Whether a finding about `about` is one of `target`: the element itself,
/// a squad's members, a zone's areas and points, an area's points.
pub(super) fn concerns(state: &EncounterState, target: Target, about: Target) -> bool {
    about == target
        || match target {
            Target::Squad(s) => squad_of(Some(about)) == Some(s),
            Target::Zone(z) => matches!(about, Target::Area(x, _) | Target::Position(x, _) if x == z),
            Target::Area(z, a) => matches!(about, Target::Position(..)) && area_of(state, Some(about)) == Some((z, a)),
            _ => false,
        }
}

/// The findings that want something done, of `target` or of the level.
pub(super) fn wrong(findings: &[Finding]) -> impl Iterator<Item = &Finding> {
    findings.iter().filter(|f| f.severity != Severity::Info)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_squad_has_its_members_findings_and_a_zone_its_areas() {
        let state = EncounterState::default();
        assert!(concerns(&state, Target::Squad(1), Target::Squad(1)));
        assert!(concerns(&state, Target::Squad(1), Target::Start(1, 0)));
        assert!(!concerns(&state, Target::Squad(1), Target::Start(2, 0)));
        assert!(!concerns(&state, Target::Start(1, 0), Target::Squad(1)));
        assert!(concerns(&state, Target::Zone(0), Target::Position(0, 4)));
        assert!(!concerns(&state, Target::Zone(0), Target::Position(1, 4)));
    }

    #[test]
    fn a_path_is_said_by_its_last_part_and_counts_read_as_words() {
        assert_eq!(leaf("objects\\characters\\grunt\\grunt_major"), "grunt_major");
        assert_eq!(leaf("plain"), "plain");
        assert_eq!(count(1, "member"), "1 member");
        assert_eq!(count(0, "area"), "0 areas");
    }
}
