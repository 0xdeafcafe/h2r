//! The folder a package's own new tags are in: `<game>\user\<space>\<rest>`,
//! as in `halo2\user\better-sniper-9f3ac21e\effects\bang`
//! (docs/formats/content/package-paths.md).
//!
//! A space is the package's name when it was made, as a slug, and 8 random
//! hex digits. It is made once, with the package, and stays as it is when the
//! package is renamed, so two packages never make a tag of the same path. This
//! module is the one place that writes and reads the form.

/// The folder of a game's tree that made tags are in.
pub const USER: &str = "user";
/// The game a made tag is of when what it is made from says no other.
pub const GAME: &str = "halo2";
/// The games whose tags have a folder of their own.
pub(super) const GAMES: [&str; 3] = ["halo1", "halo2", "halo3"];
/// How many hex digits the id has.
const ID: usize = 8;
/// The longest slug of a name.
const MAX_SLUG: usize = 40;

/// A package id from a display name: lowercase letters, digits and `-`.
pub fn slug_of(name: &str) -> String {
    let mut slug = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
    }
    let slug = slug.trim_matches('-');
    if slug.is_empty() {
        return "my-edits".to_owned();
    }
    slug.chars().take(MAX_SLUG).collect::<String>().trim_end_matches('-').to_owned()
}

/// The space of a package or a level called `name` as it is made. `id` is
/// random.
pub fn space_of(name: &str, id: [u8; ID / 2]) -> String {
    format!("{}-{:08x}", slug_of(name), u32::from_be_bytes(id))
}

/// Whether `s` is a space: a slug, `-` and 8 lowercase hex digits.
pub fn valid_space(s: &str) -> bool {
    let hex = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
    s.rsplit_once('-').is_some_and(|(slug, id)| {
        id.len() == ID && id.bytes().all(hex) && slug.len() <= MAX_SLUG && super::valid_slug(slug)
    })
}

/// The game folder `path` starts with, and the rest.
fn split_game(path: &str) -> Option<(&'static str, &str)> {
    let (first, rest) = path.split_once('\\')?;
    let game = GAMES.into_iter().find(|g| g.eq_ignore_ascii_case(first))?;
    (!rest.is_empty()).then_some((game, rest))
}

/// The space and the short name of a made tag's path: `effects\bang` of
/// `halo2\user\better-sniper-9f3ac21e\effects\bang`. `None` for the path of
/// any other tag.
pub fn split_made(path: &str) -> Option<(&str, &str)> {
    let (_, rest) = split_game(path)?;
    let (user, rest) = rest.split_once('\\')?;
    let (space, rest) = rest.split_once('\\')?;
    (user.eq_ignore_ascii_case(USER) && valid_space(space) && !rest.is_empty()).then_some((space, rest))
}

/// `path` as a list, a title or a tip's first line has it: a made tag's
/// without the folder of its package.
pub fn short_path(path: &str) -> &str {
    split_made(path).map_or(path, |(_, rest)| rest)
}

/// What a made tag was called before it had its folder ([`place`] puts it
/// back): `halo3\objects\crate` of `halo3\user\<space>\objects\crate`. Any other
/// path is as it was.
pub fn unmade(path: &str) -> String {
    match (split_game(path), split_made(path)) {
        (Some((game, _)), Some((_, rest))) if game != GAME => format!("{game}\\{rest}"),
        (_, Some((_, rest))) => rest.to_owned(),
        _ => path.to_owned(),
    }
}

/// `<group>:<path>` as a list has it ([`short_path`]).
pub fn short_tag(tag: &str) -> String {
    match tag.split_once(':') {
        Some((group, path)) => format!("{group}:{}", short_path(path)),
        None => short_path(tag).to_owned(),
    }
}

/// Where a new tag called `path` goes for the package whose space is `space`.
/// A path that is there already stays. One of another package keeps its short
/// name, and one of another game stays with that game:
/// `halo3\objects\crate` goes to `halo3\user\<space>\objects\crate`.
pub fn place(space: &str, path: &str) -> String {
    let path = path.replace('/', "\\");
    let (game, rest) = split_game(&path).unwrap_or((GAME, &path));
    let rest = split_made(&path).map_or(rest, |(_, rest)| rest);
    format!("{game}\\{USER}\\{space}\\{rest}")
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPACE: &str = "better-sniper-9f3ac21e";

    #[test]
    fn a_space_is_the_name_and_the_id() {
        assert_eq!(space_of("Better Sniper!", [0x9f, 0x3a, 0xc2, 0x1e]), SPACE);
        assert_eq!(space_of("  ", [0, 0, 0, 1]), "my-edits-00000001");
        let long = space_of(&"long name ".repeat(20), [1; 4]);
        assert!(valid_space(&long), "{long}");
        assert!(valid_space(SPACE));
        for not in ["", "better-sniper", "9f3ac21e", "-9f3ac21e", "a-9F3AC21E", "a-9f3ac21", "a b-9f3ac21e", "A-9f3ac21e"] {
            assert!(!valid_space(not), "{not}");
        }
    }

    #[test]
    fn a_new_tag_goes_under_its_packages_space_once() {
        let made = r"halo2\user\better-sniper-9f3ac21e\effects\bang";
        assert_eq!(place(SPACE, r"effects\bang"), made);
        assert_eq!(place(SPACE, "effects/bang"), made);
        assert_eq!(place(SPACE, made), made);
        assert_eq!(place(SPACE, r"halo2\user\other-00000001\effects\bang"), made);
        assert_eq!(place(SPACE, r"halo3\objects\crate"), r"halo3\user\better-sniper-9f3ac21e\objects\crate");
        let from_halo_3 = r"halo3\user\better-sniper-9f3ac21e\objects\crate";
        assert_eq!(place(SPACE, from_halo_3), from_halo_3);
        assert_eq!(unmade(from_halo_3), r"halo3\objects\crate");
        assert_eq!(unmade(made), r"effects\bang");
        assert_eq!(unmade(r"effects\bang"), r"effects\bang");
    }

    #[test]
    fn a_made_tag_is_shown_by_its_short_name() {
        assert_eq!(short_path(r"halo2\user\better-sniper-9f3ac21e\effects\bang"), r"effects\bang");
        assert_eq!(short_tag(r"effe:halo2\user\better-sniper-9f3ac21e\effects\bang"), r"effe:effects\bang");
        for whole in [r"effects\bang", r"halo3\objects\crate", r"halo2\user\someone\effects\bang", r"halo2\user\better-sniper-9f3ac21e", ""] {
            assert_eq!(short_path(whole), whole);
        }
        assert_eq!(split_made(r"Halo2\User\better-sniper-9f3ac21e\a"), Some((SPACE, "a")));
    }
}
