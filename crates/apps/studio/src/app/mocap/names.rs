//! What the parts of a character's clips are called on the page: his way of
//! being (`combat`, a vehicle's seat) and the kind of weapon he holds. The
//! disc's own code stays in the tooltip.

/// Where a way of being is listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Among {
    OnFoot,
    Seats,
    Cover,
}

impl Among {
    pub(crate) fn of(mode: &str) -> Self {
        if seat(mode).is_some() {
            return Self::Seats;
        }
        if ["corner_", "bunker_"].iter().any(|start| mode.starts_with(start)) { Self::Cover } else { Self::OnFoot }
    }

    /// What its folder is called. None for those that stand by themselves.
    pub(crate) fn words(self) -> Option<&'static str> {
        match self {
            Self::OnFoot => None,
            Self::Seats => Some("In a seat"),
            Self::Cover => Some("Behind cover"),
        }
    }
}

fn big(words: &str) -> String {
    let mut letters = words.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

/// `spectre_b_p_l` as the vehicle and what is done in it: a seat's code is
/// `d`, `p` or `g`, `b` is getting on somebody else's, and a side ends it.
fn seat(mode: &str) -> Option<(&str, Vec<&str>)> {
    let letter = |part: &str| matches!(part, "b" | "d" | "p" | "g");
    let (at, _) = mode.match_indices('_').find(|(at, _)| letter(mode[at + 1..].split('_').next().unwrap_or_default()))?;
    let parts: Vec<&str> = mode[at + 1..].split('_').collect();
    let known = parts.iter().all(|part| matches!(*part, "b" | "d" | "p" | "g" | "l" | "r"));
    (at > 0 && known).then(|| (&mode[..at], parts))
}

/// A way of being in words: `combat`, `Warthog passenger`, `Ghost, boarding
/// from behind`.
pub(crate) fn mode_words(mode: &str) -> String {
    let Some((craft, parts)) = seat(mode) else { return mode.replace('_', " ") };
    let (craft, fixed) = match craft {
        "c_turret_ap" => ("Covenant turret".to_owned(), true),
        "h_turret_ap" => ("Human turret".to_owned(), true),
        craft => (big(&craft.replace('_', " ")), craft.contains("turret")),
    };
    let role = |part: &str| match part {
        // Whoever has a turret's only seat fires it.
        "d" if fixed => "gunner",
        "d" => "driver",
        "p" => "passenger",
        _ => "gunner",
    };
    let side = |part: &str| if part == "l" { "left" } else { "right" };
    match parts.as_slice() {
        ["b"] => format!("{craft}, boarding"),
        ["b", "b"] => format!("{craft}, boarding from behind"),
        ["b", at @ ("l" | "r")] => format!("{craft}, boarding from the {}", side(at)),
        ["b", "p", at @ ("l" | "r")] => format!("{craft}, boarding the {} passenger", side(at)),
        ["b", who @ ("d" | "g" | "p")] => format!("{craft}, boarding the {}", role(who)),
        ["b", who @ ("d" | "g"), at @ ("l" | "r")] => format!("{craft}, boarding the {} from the {}", role(who), side(at)),
        [who @ ("d" | "g" | "p")] => format!("{craft} {}", role(who)),
        [who @ ("d" | "g" | "p"), at @ ("l" | "r")] => format!("{craft} {} {}", side(at), role(who)),
        _ => mode.replace('_', " "),
    }
}

/// A kind of weapon in words. The game's `any` is what he does whatever he
/// holds.
pub(crate) fn class_words(class: &str) -> String {
    if class == "any" { "any weapon".to_owned() } else { class.replace('_', " ") }
}

/// Kinds of weapons as one line: `Pistol, sword`.
pub(crate) fn classes_words(classes: &[String]) -> String {
    let words: Vec<String> = classes.iter().map(|class| class_words(class)).collect();
    big(&words.join(", "))
}

/// Whether a search for `find`, in small letters, means this folder: by its
/// words or by the disc's code.
pub(crate) fn answers(find: &str, code: &str, words: &str) -> bool {
    !find.is_empty() && (code.contains(find) || words.to_lowercase().contains(find))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_seat_is_said_in_words() {
        let all = [
            ("ghost_d", "Ghost driver"),
            ("warthog_p", "Warthog passenger"),
            ("warthog_g", "Warthog gunner"),
            ("warthog_b_p", "Warthog, boarding the passenger"),
            ("ghost_b_l", "Ghost, boarding from the left"),
            ("ghost_b_b", "Ghost, boarding from behind"),
            ("spectre_p_r", "Spectre right passenger"),
            ("spectre_b_p_l", "Spectre, boarding the left passenger"),
            ("scorpion_b_d_r", "Scorpion, boarding the driver from the right"),
            ("c_turret_ap_d", "Covenant turret gunner"),
            ("h_turret_ap_d", "Human turret gunner"),
        ];
        for (code, words) in all {
            assert_eq!(mode_words(code), words);
            assert_eq!(Among::of(code), Among::Seats);
        }
    }

    #[test]
    fn what_is_no_seat_keeps_its_name() {
        assert_eq!(mode_words("combat"), "combat");
        assert_eq!(Among::of("combat"), Among::OnFoot);
        assert_eq!(mode_words("corner_open_left"), "corner open left");
        assert_eq!(Among::of("corner_open_left"), Among::Cover);
        assert_eq!((mode_words("_d"), Among::of("_d")), (" d".to_owned(), Among::OnFoot));
        assert_eq!(mode_words("ghost_d_dance"), "ghost d dance", "a code nobody knows is left as it is");
    }

    #[test]
    fn kinds_of_weapons_are_one_line() {
        assert_eq!(classes_words(&["pistol".to_owned(), "support_high".to_owned()]), "Pistol, support high");
        assert_eq!(classes_words(&[]), "");
        assert_eq!(class_words("any"), "any weapon");
    }

    #[test]
    fn a_folder_is_found_by_its_words_and_by_its_code() {
        assert!(answers("board", "ghost_b_l", "Ghost, boarding from the left"));
        assert!(answers("ghost_b", "ghost_b_l", "Ghost, boarding from the left"));
        assert!(!answers("", "combat", "combat"));
        assert!(!answers("sword", "combat", "combat"));
    }
}
