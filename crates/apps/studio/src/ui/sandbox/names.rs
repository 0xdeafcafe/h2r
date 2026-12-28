//! What the Halo and Halo 3 HUD editors call a piece. The converted HUDs
//! keep the names in the games' own tags, some of them one name for every
//! grenade, so the grenade comes from the piece itself.

use hud_edit::{Hud, Widget, WidgetKind};

const GRENADES: [(&str, u8, u16); 4] =
    [("Frag", 20, 0x0004), ("Plasma", 21, 0x0008), ("Spike", 0x28, 0x4000), ("Firebomb", 0x29, 0x8000)];

/// The last part of a tag or a piece's name.
pub(super) fn leaf(name: &str) -> &str {
    name.rsplit(['/', '\\']).next().unwrap_or(name)
}

/// The tag's name for the piece, without the game it was converted from.
pub(super) fn plain(widget: &Widget) -> &str {
    let name = leaf(&widget.name);
    ["h1_", "h2_", "h3_"].into_iter().find_map(|game| name.strip_prefix(game)).unwrap_or(name)
}

/// `name` as words, with a capital.
pub(super) fn words(name: &str) -> String {
    let name = name.replace('_', " ");
    let mut chars = name.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// A weapon's name from its HUD's: `assault rifle_h1_weapon_hud`.
pub(super) fn weapon(hud: &str) -> String {
    let name = leaf(hud);
    words(["_h1_weapon_hud", "_h1_hud", "_h3_hud", "_hud"].into_iter().find_map(|end| name.strip_suffix(end)).unwrap_or(name))
}

/// A picture or a selection light of one grenade. Halo 3's tags call them
/// this whichever grenade it is.
fn unnamed(name: &str) -> Option<&'static str> {
    match name {
        "schematic" | "scematic" => Some("picture"),
        "hilight" => Some("selection"),
        _ => None,
    }
}

/// The grenade the piece is for: the one that shows it, the one it counts,
/// or for a picture the one the next piece counts.
fn grenade(hud: &Hud, widget: &Widget) -> Option<&'static str> {
    let shows = u16::from_le_bytes([widget.state()[0], widget.state()[1]]);
    let mut by_state = GRENADES.iter().filter(|(.., bit)| shows & bit != 0);
    if let (Some((name, ..)), None) = (by_state.next(), by_state.next()) {
        return Some(name);
    }
    let counted = |w: &Widget| GRENADES.iter().find(|(_, input, _)| w.inputs()[0] == *input).map(|(name, ..)| *name);
    counted(widget).or_else(|| {
        unnamed(plain(widget))?;
        let after = |w: &&Widget| w.key.kind == widget.key.kind && w.key.index > widget.key.index;
        hud.widgets.iter().filter(after).find_map(counted)
    })
}

/// Whether the piece is part of a grenade's counter, though its name does
/// not say so.
pub(super) fn is_grenade(hud: &Hud, widget: &Widget) -> bool {
    unnamed(plain(widget)).is_some() && grenade(hud, widget).is_some()
}

pub(super) fn piece(hud: &Hud, widget: &Widget) -> String {
    let name = plain(widget);
    let vital = widget.inputs().contains(&16);
    let known = match name {
        "" if widget.key.kind == WidgetKind::Bitmap => return format!("Picture {}", widget.key.index + 1),
        "" => return format!("Text {}", widget.key.index + 1),
        "flahsy" => Some("Shield glow"),
        "border" if vital => Some("Shield frame"),
        "meter" if vital => Some("Shield meter"),
        "motion_background" => Some("Tracker background"),
        "motion_foreground" => Some("Tracker foreground"),
        "motion_tracker_25m" => Some("Tracker range"),
        _ => None,
    };
    if let Some(known) = known {
        return known.into();
    }
    let part = unnamed(name).or_else(|| name.strip_prefix("grenade_"));
    let Some((part, grenade)) = part.zip(grenade(hud, widget)) else { return words(name) };
    let part = part.trim_end_matches(|c: char| c == '_' || c.is_ascii_digit()).replace('_', " ");
    let place = match tags::hud_digit::parse(widget.special()) {
        Some((1, _)) => ", tens",
        Some((2, _)) => ", hundreds",
        _ => "",
    };
    format!("{grenade} grenade {part}{place}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use hud_edit::WidgetKey;

    fn widget(index: usize, name: &str, shows: u16, input: u8, special: u16) -> Widget {
        let mut bytes = vec![0; hud_edit::layout::BITMAP_SIZE];
        bytes[4] = input;
        bytes[8..10].copy_from_slice(&shows.to_le_bytes());
        let at = hud_edit::layout::bitmap::SPECIAL;
        bytes[at..at + 2].copy_from_slice(&special.to_le_bytes());
        Widget { key: WidgetKey { kind: WidgetKind::Bitmap, index }, address: 0, name: name.into(), original: bytes.clone(), bytes }
    }

    #[test]
    fn a_grenades_pieces_say_which_grenade_and_which_digit() {
        use tags::hud_digit::centred;
        let hud = Hud {
            widgets: vec![
                widget(0, "h1_grenade_background", 4, 0, 0),
                widget(1, "h1_grenade_count_1", 8, 21, 0x100),
                widget(2, "h1_motion_background", 0x1000, 0, 0),
                widget(3, "schematic", 0x1000, 0, 0),
                widget(4, "hilight", 0x4000, 0, 0),
                widget(5, "grenade_count", 0x1000, 0x28, centred(0, 2)),
                widget(6, "grenade_count", 0x1000, 0x28, centred(1, 2)),
                widget(7, "damage_glow", 0x1000, 0, 0),
            ],
            id: map::TagId(0),
            name: String::new(),
        };
        let names: Vec<_> = hud.widgets.iter().map(|w| piece(&hud, w)).collect();
        assert_eq!(names, [
            "Frag grenade background", "Plasma grenade count", "Tracker background", "Spike grenade picture",
            "Spike grenade selection", "Spike grenade count", "Spike grenade count, tens", "Damage glow",
        ]);
        assert!(is_grenade(&hud, &hud.widgets[3]) && !is_grenade(&hud, &hud.widgets[7]));
        assert_eq!(weapon("halo1\\weapons\\assault rifle\\assault rifle_h1_weapon_hud"), "Assault rifle");
    }
}
