//! What the Properties panel says about a placement's fields
//! (docs/apps/studio/editor-scenario.md, "Properties"), with no UI toolkit
//! in sight: the panel's title, a field's label, unit and help, team names
//! and swatches, netgame flag types by game type, and what a flag's
//! identifier means. `scenario.group` answers with the same words.
use std::collections::{BTreeMap, BTreeSet};

use map::TagId;
use scenario_edit::geometry::flag_type_name;
use scenario_edit::layout::{FieldDef, FieldType, Role};
use scenario_edit::marker_view::game_markers::look;
use scenario_edit::{BlockKind, Scenario, Value};

use super::tag_api;
use super::TagDoc;

/// Halo 2's eight teams in its team order (`look::TEAMS`).
pub const TEAM_NAMES: [&str; 8] = ["Red", "Blue", "Yellow", "Green", "Purple", "Orange", "Brown", "Pink"];

/// The netgame flag team value that belongs to no team.
pub const NEUTRAL_TEAM: i64 = 8;

/// A team value's name: Red to Pink, Neutral for 8, else `Team n`.
pub fn team_name(team: i64) -> String {
    match usize::try_from(team).ok().and_then(|t| TEAM_NAMES.get(t)) {
        Some(name) => (*name).to_owned(),
        None if team == NEUTRAL_TEAM => "Neutral".to_owned(),
        None => format!("Team {team}"),
    }
}

/// A seat's control flags take precedence over its AI role.
pub(crate) fn seat_role(flags: &serde_json::Value, ai: &serde_json::Value) -> Option<String> {
    let has = |name| flags.as_array().is_some_and(|bits| bits.iter().any(|bit| bit.as_str() == Some(name)));
    if has("driver") {
        Some("Driver".to_owned())
    } else if has("gunner") {
        Some("Gunner".to_owned())
    } else {
        ai.as_str().filter(|name| *name != "none").map(crate::fields::row::words)
    }
}

/// The roles of the seats of `vehicles`, by what the seat's `name` field
/// says (`label`, or `seat_marker_name`). Vehicles that differ name each.
pub(crate) fn seat_roles(doc: &TagDoc, vehicles: impl IntoIterator<Item = TagId>, name: &str) -> BTreeMap<String, String> {
    let mut roles: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for tag in vehicles {
        let Ok(list) = super::tag_structure::list(doc, tag, "seats") else { continue };
        let field = |name: &str| list.child.fields.iter().find(|f| f.name == name);
        let (Some(named), Some(flags), Some(ai)) = (field(name), field("flags"), field("ai_seat_role")) else { continue };
        for i in 0..list.count {
            let at = list.address + i * list.child.size;
            let name = tag_api::value(doc, tag, at, named);
            let Some(name) = name.as_str().filter(|s| !s.is_empty()) else { continue };
            let flags = tag_api::value(doc, tag, at, flags);
            let ai = tag_api::value(doc, tag, at, ai);
            let of = roles.entry(name.to_ascii_lowercase()).or_default();
            of.extend(seat_role(&flags, &ai));
        }
    }
    roles.into_iter().map(|(name, roles)| (name, roles.into_iter().collect::<Vec<_>>().join(", "))).collect()
}

/// A team value's swatch (display sRGB): the team's stand-in colour, the
/// neutral blue for any other value.
pub fn team_swatch(team: i64) -> [f32; 3] {
    usize::try_from(team)
        .ok()
        .and_then(|t| look::TEAMS.get(t).copied())
        .unwrap_or(look::NEUTRAL)
}

/// The team values a block's team picker offers, in order: the eight
/// teams, and Neutral where the block has one.
pub fn team_choices(kind: BlockKind) -> Vec<i64> {
    let mut out: Vec<i64> = (0..8).collect();
    if kind == BlockKind::NetgameFlags {
        out.push(NEUTRAL_TEAM);
    }
    out
}

/// The flags values a flag's picker offers: every mix of the three bits.
pub const FLAG_RULES: std::ops::Range<i64> = 0..8;

/// What a netgame flag's flags say it plays with, in words
/// (`layout::flag_rules`).
pub fn flag_rules_label(flags: i64) -> String {
    use scenario_edit::layout::flag_rules::{EACH_TEAM, NEUTRAL, ONE};
    if !FLAG_RULES.contains(&flags) {
        return format!("Flags {flags:#x}");
    }
    let named: Vec<&str> = [(EACH_TEAM, "One each"), (ONE, "Single"), (NEUTRAL, "Neutral")]
        .into_iter()
        .filter(|(bit, _)| flags & i64::from(*bit) != 0)
        .map(|(_, name)| name)
        .collect();
    if named.is_empty() { "None".to_owned() } else { named.join(", ") }
}

/// The game mode a netgame flag type serves, for the type picker's
/// groups.
pub fn flag_mode(ty: i64) -> &'static str {
    match ty {
        0 | 1 => "Capture the Flag",
        2 | 3 => "Assault",
        4 => "Oddball",
        7 | 8 => "Teleporters",
        10 => "Territories",
        11..=18 => "King of the Hill",
        _ => "Unidentified",
    }
}

/// The modes in the type picker's order.
pub const FLAG_MODES: [&str; 7] = [
    "Capture the Flag",
    "Assault",
    "Oddball",
    "King of the Hill",
    "Territories",
    "Teleporters",
    "Unidentified",
];

/// The flag type values the picker lists (0 to 18).
pub const FLAG_TYPES: std::ops::RangeInclusive<i64> = 0..=18;

/// A flag type's name in the picker and the title: the viewport's label,
/// `Hill n marker` for the hill types (the hill is the type less 11), and
/// `Type n` for one not identified.
pub fn flag_type_label(ty: i64) -> String {
    match (ty, flag_type_name(ty)) {
        (11..=18, _) => format!("Hill {} marker", ty - 11),
        (_, Some(name)) => name.to_owned(),
        (_, None) => format!("Type {ty}"),
    }
}

/// Whether flag type `ty` is one the game type `game` reads, as the
/// viewport's captions choose (`viewport::mirror::relevant`): teleporters
/// serve every game type; with no game type every type is.
pub fn flag_type_serves(ty: i64, game: Option<variants::GameType>) -> bool {
    use variants::GameType as T;
    if matches!(ty, 7 | 8) {
        return true;
    }
    match game {
        None | Some(T::Script | T::Other(_)) => true,
        Some(T::Slayer) => false,
        Some(T::Ctf) => matches!(ty, 0 | 1),
        Some(T::Assault) => matches!(ty, 2 | 3),
        Some(T::Oddball) => ty == 4,
        Some(T::King | T::Juggernaut) => (11..=18).contains(&ty),
        Some(T::Territories) => ty == 10,
    }
}

/// What a netgame flag's identifier means for its type: the label of its
/// row in the panel.
pub fn identifier_meaning(ty: i64) -> &'static str {
    match ty {
        7 | 8 => "Channel",
        10 => "Territory",
        11..=18 => "Corner set",
        _ => "Identifier",
    }
}

/// The unit a field's numbers are in, shown once beside its label.
pub fn unit(f: &FieldDef) -> &'static str {
    match f.role {
        Role::Position => "wu",
        Role::Rotation | Role::Facing => "°",
        _ if is_byte_angle(f) => "°",
        _ if f.name == "respawn time" || f.name == "abandon limit" => "s",
        _ => "",
    }
}

/// Whether `f` is an angle kept in one signed byte: a decal's yaw, 127 for
/// half a turn, and its pitch, 127 for a quarter. The panel shows it in
/// degrees and stores the byte.
pub fn is_byte_angle(f: &FieldDef) -> bool {
    f.ty == FieldType::U8 && matches!(f.name, "yaw" | "pitch")
}

/// The degrees 127 of an [`is_byte_angle`] field is.
fn full(f: &FieldDef) -> f32 {
    if f.name == "pitch" { 90.0 } else { 180.0 }
}

/// The degrees byte `raw` of an [`is_byte_angle`] field is.
pub fn byte_degrees(f: &FieldDef, raw: i64) -> f32 {
    f32::from(raw as u8 as i8) / 127.0 * full(f)
}

/// The byte nearest `deg` degrees: [`byte_degrees`]' inverse. A yaw past
/// what a byte holds comes round, and a pitch stops at straight up or down.
pub fn degrees_byte(f: &FieldDef, deg: f32) -> i64 {
    let near = |deg: f32| (deg / full(f) * 127.0).round();
    let mut n = near(deg);
    if !(-128.0..=127.0).contains(&n) && f.name != "pitch" {
        n = near(snap_degrees(deg, 0.0));
    }
    i64::from(n as i8 as u8)
}

/// A field's label in the panel.
pub fn label(kind: BlockKind, f: &FieldDef, flag_type: Option<i64>) -> String {
    let name = match (kind, f.name) {
        (BlockKind::NetgameFlags, "identifier") => {
            return identifier_meaning(flag_type.unwrap_or(-1)).to_owned();
        }
        (_, "palette index") => "Object",
        (_, "name index") => "Name",
        (BlockKind::NetgameFlags, "flags") => "Plays with",
        (BlockKind::NetgameEquipment, "item") => "Item",
        (BlockKind::NetgameEquipment, "type") => "Spawn type",
        (_, name) => name,
    };
    let mut chars = name.chars();
    chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

/// A field's help: what it does in plain words, how to edit it, and the
/// schema's evidence on the last line. The label's tooltip.
pub fn help(kind: BlockKind, f: &FieldDef, flag_type: Option<i64>) -> String {
    let what = match (kind, f.role, f.name) {
        (_, Role::Position, _) => {
            "Where it stands, in world units. Drag a number to scrub (Shift ×10, Alt ×0.1), \
             double-click to type. Right-click to copy, paste or snap to the ground."
        }
        (_, Role::Rotation, _) => {
            "Its turn in degrees: X rolls, Y pitches (down is positive in the map), Z yaws \
             counter-clockwise from +X. Right-click for Face camera."
        }
        (_, Role::Facing, _) => {
            "Which way it faces, degrees counter-clockwise from +X. Drag the dial (it snaps to \
             15°, hold Shift for any angle) or the number."
        }
        (BlockKind::Decals, _, "yaw") => {
            "The way it points, into the surface it lies on: degrees counter-clockwise from +X. \
             The map keeps it in steps of about 1.4°."
        }
        (BlockKind::Decals, _, "pitch") => {
            "How far up it points, into the surface it lies on, in degrees: -90 is a floor, 0 a \
             wall and 90 a ceiling. The map keeps it in steps of about 0.7°."
        }
        (_, Role::Scale, _) => "Its size. 0 in the map reads as 1.",
        (_, Role::PaletteIndex, _) => "The object it places, an entry of the map's palette.",
        (BlockKind::NetgameFlags, _, "type") => {
            "What the flag is for. The list starts with the types the edited game type reads."
        }
        (BlockKind::NetgameFlags, _, "team") => "The team it belongs to. Neutral belongs to none.",
        (BlockKind::NetgameFlags, _, "flags") => {
            "The flag or bomb settings of the game type that use it: one for each team, a single one, \
             or a neutral one. A flag spawn, bomb spawn or goal with none is left out of every game. \
             It follows the type and team until you choose it."
        }
        (BlockKind::StartingLocations, _, "team") => "The team that spawns here in team games.",
        (BlockKind::NetgameFlags, _, "identifier") => match flag_type.unwrap_or(-1) {
            7 | 8 => "The teleporter channel: a sender sends to the receivers of its channel.",
            10 => "The territory this flag marks.",
            11..=18 => "Three or more corners of one hill and number outline one hill.",
            _ => "A number the game type reads with the flag.",
        },
        (BlockKind::NetgameEquipment, _, "respawn time") => {
            "Seconds before it comes back. 0 uses the collection's default."
        }
        (_, _, "name index") => "The scenario object name scripts call it by. Read only.",
        _ => "",
    };
    let evidence = format!("{} at {:#x} · {}", f.name, f.offset, f.evidence);
    if what.is_empty() { evidence } else { format!("{what}\n{evidence}") }
}

/// The panel's title for one placement: a readable name, and a detail
/// line that says where it sits among its kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Title {
    pub name: String,
    pub detail: String,
}

/// The title of placement `index` of `kind`.
pub fn title(s: &Scenario, kind: BlockKind, index: usize) -> Title {
    let int = |field: &str| s.get(kind, index, field).ok().and_then(Value::as_int);
    let script = tag_api::placement_name(s, kind, index).map(str::to_owned);
    let object = s
        .object_tag(kind, index)
        .filter(|r| !r.is_none())
        .map(|r| tag_api::path_name(s.tag_name(r.id).unwrap_or(""), r.group));
    let mut parts: Vec<String> = Vec::new();
    let name = match kind {
        BlockKind::NetgameFlags => {
            let ty = int("type").unwrap_or(-1);
            let id = int("identifier").unwrap_or(-1);
            let group = s.flag_group(index);
            let at = group.iter().position(|&i| i == index).map_or(0, |p| p + 1);
            match ty {
                11..=18 if s.is_hill_corner(index) => {
                    parts.push(format!("Hill {}, corner {at} of {}", ty - 11, group.len()));
                }
                11..=18 => parts.push(format!("Hill {}", ty - 11)),
                7 | 8 => {
                    let senders = group.iter().filter(|&&i| s.get(kind, i, "type").ok().and_then(Value::as_int) == Some(7)).count();
                    let receivers = group.len() - senders;
                    parts.push(format!(
                        "Channel {id} · {senders} sender{}, {receivers} receiver{}",
                        if senders == 1 { "" } else { "s" },
                        if receivers == 1 { "" } else { "s" }
                    ));
                }
                10 => parts.push(format!("Territory {id}")),
                _ => {}
            }
            if let Some(team) = int("team").filter(|_| matches!(ty, 0..=3)) {
                parts.push(team_name(team));
            }
            flag_type_label(ty)
        }
        BlockKind::StartingLocations => {
            if let Some(team) = int("team") {
                parts.push(format!("{} team", team_name(team)));
            }
            "Player spawn".to_owned()
        }
        BlockKind::NetgameEquipment => {
            let item = s
                .get(kind, index, "item")
                .ok()
                .and_then(|v| match v {
                    Value::Tag(r) if !r.is_none() => {
                        Some(tag_api::path_name(s.tag_name(r.id).unwrap_or(""), r.group))
                    }
                    _ => None,
                });
            match int("respawn time") {
                Some(0) => parts.push("Default respawn".to_owned()),
                Some(t) => parts.push(format!("Respawns in {t} s")),
                None => {}
            }
            item.unwrap_or_else(|| "Item spawner".to_owned())
        }
        _ => match (&script, &object) {
            (Some(name), Some(object)) => {
                parts.push(object.clone());
                name.clone()
            }
            (Some(name), None) => name.clone(),
            (None, Some(object)) => object.clone(),
            (None, None) => s.block(kind).def.label.to_owned(),
        },
    };
    if kind == BlockKind::NetgameFlags
        && let Some(script) = &script
    {
        parts.insert(0, script.clone());
    }
    parts.push(format!("{} #{index}", s.block(kind).def.label));
    Title { name, detail: parts.join(" · ") }
}

/// The entries before and after `index` among `len`, wrapping round: the
/// header's previous and next. `None` with one entry or none.
pub fn neighbours(len: usize, index: usize) -> Option<(usize, usize)> {
    (len > 1 && index < len).then(|| ((index + len - 1) % len, (index + 1) % len))
}

/// A vector as the clipboard's text: `x, y, z`.
pub fn vector_text(v: [f32; 3]) -> String {
    format!("{}, {}, {}", v[0], v[1], v[2])
}

/// Three numbers read from text (commas, spaces, brackets or a JSON array
/// between them): what Paste takes. `None` unless there are exactly three.
pub fn parse_vector(text: &str) -> Option<[f32; 3]> {
    let numbers: Vec<f32> = text
        .split(|c: char| c == ',' || c.is_whitespace() || c == '[' || c == ']' || c == '(' || c == ')')
        .filter(|w| !w.is_empty())
        .map(str::parse::<f32>)
        .collect::<Result<_, _>>()
        .ok()?;
    match numbers[..] {
        [x, y, z] if [x, y, z].iter().all(|v| v.is_finite()) => Some([x, y, z]),
        _ => None,
    }
}

/// An angle in degrees snapped to the nearest multiple of `step` and put
/// in (-180, 180].
pub fn snap_degrees(deg: f32, step: f32) -> f32 {
    let snapped = if step > 0.0 { (deg / step).round() * step } else { deg };
    let d = snapped % 360.0;
    if d > 180.0 {
        d - 360.0
    } else if d <= -180.0 {
        d + 360.0
    } else {
        d
    }
}

/// The yaw in degrees a dial point gives: `dx`, `dy` from the dial's
/// centre in screen space (y down), counter-clockwise from +X (screen
/// right), snapped to `step` (0 for none).
pub fn dial_degrees(dx: f32, dy: f32, step: f32) -> f32 {
    snap_degrees((-dy).atan2(dx).to_degrees(), step)
}

#[cfg(test)]
mod tests {
    use super::*;
    use scenario_edit::layout;

    #[test]
    fn teams_have_names_and_halo_2_order() {
        assert_eq!(team_name(0), "Red");
        assert_eq!(team_name(1), "Blue");
        assert_eq!(team_name(7), "Pink");
        assert_eq!(team_name(8), "Neutral");
        assert_eq!(team_name(12), "Team 12");
        assert_eq!(team_swatch(0), look::TEAMS[0]);
        assert_eq!(team_swatch(8), look::NEUTRAL);
        assert_eq!(team_choices(BlockKind::NetgameFlags).last(), Some(&NEUTRAL_TEAM));
        assert!(!team_choices(BlockKind::StartingLocations).contains(&NEUTRAL_TEAM));
    }

    #[test]
    fn flag_types_name_their_hill_and_serve_their_game_type() {
        use variants::GameType as T;
        assert_eq!(flag_type_label(0), "CTF flag spawn");
        assert_eq!(flag_type_label(11), "Hill 0 marker");
        assert_eq!(flag_type_label(18), "Hill 7 marker");
        assert_eq!(flag_type_label(5), "Type 5");
        assert!(flag_type_serves(12, Some(T::King)));
        assert!(!flag_type_serves(0, Some(T::King)));
        assert!(flag_type_serves(7, Some(T::Slayer)), "teleporters serve every game type");
        assert!(flag_type_serves(0, None));
        for ty in FLAG_TYPES {
            assert!(FLAG_MODES.contains(&flag_mode(ty)), "{ty}");
        }
        assert_eq!(identifier_meaning(8), "Channel");
        assert_eq!(identifier_meaning(14), "Corner set");
    }

    #[test]
    fn fields_have_a_unit_a_label_and_help_with_their_evidence() {
        let flags = layout::block(BlockKind::NetgameFlags);
        let f = |name: &str| flags.field(name).unwrap();
        assert_eq!(unit(f("position")), "wu");
        assert_eq!(unit(f("facing")), "°");
        assert_eq!(unit(f("team")), "");
        assert_eq!(label(BlockKind::NetgameFlags, f("identifier"), Some(7)), "Channel");
        assert_eq!(label(BlockKind::NetgameFlags, f("team"), None), "Team");
        assert_eq!(label(BlockKind::NetgameFlags, f("flags"), None), "Plays with");
        assert_eq!(label(BlockKind::Weapons, layout::block(BlockKind::Weapons).field("palette index").unwrap(), None), "Object");
        let h = help(BlockKind::NetgameFlags, f("facing"), None);
        assert!(h.starts_with("Which way it faces"), "{h}");
        assert!(h.ends_with(f("facing").evidence), "{h}");
    }

    /// A decal's angles read in degrees. Each byte's degrees, as the row
    /// shows them, are that byte again: a value opened and left alone
    /// changes nothing.
    #[test]
    fn a_decals_byte_reads_in_degrees_and_back_to_the_same_byte() {
        let decal = layout::block(BlockKind::Decals);
        let [yaw, pitch] = ["yaw", "pitch"].map(|name| decal.field(name).unwrap());
        for f in [yaw, pitch] {
            assert!(is_byte_angle(f));
            assert_eq!(unit(f), "°");
            for raw in 0..=255 {
                let deg = byte_degrees(f, raw);
                assert_eq!(degrees_byte(f, deg), raw);
                assert_eq!(degrees_byte(f, format!("{deg:.1}").parse().unwrap()), raw, "{deg:.1}");
            }
        }
        assert!(layout::BLOCKS.iter().filter(|b| b.kind != BlockKind::Decals).all(|b| !b.fields.iter().any(is_byte_angle)));
        assert_eq!([0, 127, 129].map(|raw| byte_degrees(yaw, raw)), [0.0, 180.0, -180.0]);
        assert_eq!([0, 127, 129].map(|raw| byte_degrees(pitch, raw)), [0.0, 90.0, -90.0]);
        assert_eq!(degrees_byte(yaw, 45.0), 32);
        assert_eq!(degrees_byte(yaw, -45.0), 224);
        assert_eq!(degrees_byte(yaw, 315.0), 224, "past half a turn comes round");
        assert_eq!(degrees_byte(pitch, -45.0), 192);
        assert_eq!(degrees_byte(pitch, 200.0), 127, "no further up than up");
    }

    #[test]
    fn a_flags_settings_are_said_in_words() {
        assert_eq!(flag_rules_label(3), "One each, Single");
        assert_eq!(flag_rules_label(4), "Neutral");
        assert_eq!(flag_rules_label(0), "None");
        assert_eq!(flag_rules_label(0x10), "Flags 0x10");
    }

    #[test]
    fn neighbours_wrap_round_the_block() {
        assert_eq!(neighbours(5, 0), Some((4, 1)));
        assert_eq!(neighbours(5, 4), Some((3, 0)));
        assert_eq!(neighbours(1, 0), None);
        assert_eq!(neighbours(3, 7), None);
    }

    #[test]
    fn vectors_go_to_text_and_back() {
        let v = [1.5, -2.0, 0.25];
        assert_eq!(parse_vector(&vector_text(v)), Some(v));
        assert_eq!(parse_vector("[1, 2, 3]"), Some([1.0, 2.0, 3.0]));
        assert_eq!(parse_vector("1 2 3"), Some([1.0, 2.0, 3.0]));
        assert_eq!(parse_vector("1, 2"), None);
        assert_eq!(parse_vector("1, 2, x"), None);
        assert_eq!(parse_vector("1, 2, inf"), None);
    }

    #[test]
    fn the_dial_snaps_and_reads_counter_clockwise() {
        assert_eq!(dial_degrees(1.0, 0.0, 15.0), 0.0);
        assert_eq!(dial_degrees(0.0, -1.0, 15.0), 90.0, "up the screen is +90");
        assert_eq!(dial_degrees(-1.0, 0.0, 15.0), 180.0);
        assert_eq!(dial_degrees(1.0, -0.2, 15.0), 15.0);
        assert!((dial_degrees(1.0, -0.2, 0.0) - 11.309_932).abs() < 1e-3);
        assert_eq!(snap_degrees(187.0, 15.0), 180.0);
        assert_eq!(snap_degrees(200.0, 15.0), -165.0);
        assert_eq!(snap_degrees(-180.0, 15.0), 180.0);
    }

    #[test]
    fn a_flag_titles_by_type_and_where_it_sits_in_its_group() {
        let t = crate::play::testing::Temp::new("props-title");
        let mut app = crate::App::new();
        app.set_data_root(t.0.join("data"));
        app.dispatch(crate::app::Action::OpenSource(t.map("example")));
        let s = app.session.scenario().expect("the invented map");
        // The invented flag is a bomb spawn (type 2) of team 1.
        let title = title(s, BlockKind::NetgameFlags, 0);
        assert_eq!(title.name, "Bomb spawn");
        assert!(title.detail.contains("Blue"), "{title:?}");
        assert!(title.detail.ends_with("Netgame flags #0"), "{title:?}");
        let spawn = super::title(s, BlockKind::StartingLocations, 0);
        assert_eq!(spawn.name, "Player spawn");
        assert_eq!(spawn.detail, "Blue team · Player starting locations #0");
    }
}
