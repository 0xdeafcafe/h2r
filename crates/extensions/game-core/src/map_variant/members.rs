//! A member that could not join on the lobby's map variant, told to the
//! host (`variant_member`, docs/extensions/forge/forge-map-variants-files.md,
//! "The lobby").
//!
//! The member's console sends its refusal's name through Live
//! (`live_hle::rtc::refusals`); the sentence is written here, for the
//! variant this lobby holds. The lobby's status line shows it for a while
//! ([`crate::lobby_status`]). Start Game is not held: that player never
//! joined. While the variant could not be put on Live for the members at
//! all, the line says that instead.

use forge::files::variants::Problem;

use super::{Prep, Refusal, picked};

/// What refusal `code` says of the variant `name` of `map`. A name this
/// build does not know is a variant that player could not build.
fn refusal(code: &str, name: &str, map: &str) -> Refusal {
    const PROBLEMS: [Problem; 6] = [
        Problem::BaseMissing,
        Problem::BaseHash,
        Problem::Builder,
        Problem::Format,
        Problem::Tier,
        Problem::Unreadable,
    ];
    if let Some(p) = PROBLEMS.into_iter().find(|p| p.code() == code) {
        return Refusal::new(p.code(), p.sentence(name, map));
    }
    match code {
        "variant_missing" => Refusal::new("variant_missing", format!("{name} is not available.")),
        "variant_print" => Refusal::new("variant_print", format!("{name} does not match this map.")),
        "variant_expect" => {
            Refusal::new("variant_expect", format!("{name} did not build to the map its author saved."))
        }
        _ => Refusal::new("variant_build", format!("{name} could not be built.")),
    }
}

/// The player who last could not join on the lobby's variant, and why, for
/// a while after they tried; or why Live has no copy for any of them
/// ([`crate::map_variants_live::share_line`]). `None` on Original, and while the pick is not
/// built.
pub fn line() -> Option<String> {
    let pick = picked().filter(|p| !p.kit && matches!(p.prep, Prep::Ready(_)))?;
    let id = pick.id?;
    if let Some(why) = crate::map_variants_live::share_line(&id) {
        return Some(why);
    }
    let who = live_hle::rtc::member_refusal(&id)?;
    Some(Refusal::member(&who.gamertag, &refusal(&who.code, &pick.name, &pick.map)).sentence)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_host_reads_each_refusal_about_its_own_variant() {
        let says = |code: &str| refusal(code, "Castle", "lockout").sentence;
        assert_eq!(says("variant_base_missing"), "Castle needs lockout, which is not installed.");
        assert_eq!(says("variant_base_hash"), "Castle was made for another version of lockout.");
        assert_eq!(says("variant_builder"), "Castle was made with another version of Forge.");
        assert_eq!(says("variant_missing"), "Castle is not available.");
        assert_eq!(says("variant_print"), "Castle does not match this map.");
        // Another build's refusal has no row here, and no words of its own.
        let unknown = refusal("variant_from_the_future", "Castle", "lockout");
        assert_eq!((unknown.code, unknown.sentence.as_str()), ("variant_build", "Castle could not be built."));
    }

    #[test]
    fn original_has_no_members_refusal() {
        crate::map_variant::clear();
        assert_eq!(line(), None);
    }
}
