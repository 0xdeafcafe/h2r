//! Who somebody is: a body, and which of its looks. Most of the game's people
//! are one body in many looks (the variants of its model): Sergeant Johnson
//! is the marine's body with another head, and every rank of the elites is
//! the elite's in other colours. A film names both, and a list says both in
//! words a person has for them.

use short_film::Person;

/// Between a body and its look in the written form.
const LOOK: char = '#';

/// Somebody as a call, a drag and a list name them:
/// `bipd:objects/characters/marine/marine#johnson`, or the body alone for
/// the look the game gives it when nothing says another.
pub fn written(model: &str, variant: Option<&str>) -> String {
    match variant {
        Some(variant) => format!("{model}{LOOK}{variant}"),
        None => model.to_owned(),
    }
}

/// [`written`], of somebody in a film.
pub fn of(person: &Person) -> String {
    written(&person.model, person.variant.as_deref())
}

/// The body and the look of a [`written`] name.
pub fn read(who: &str) -> (&str, Option<&str>) {
    match who.split_once(LOOK) {
        Some((model, variant)) => (model, Some(variant).filter(|v| !v.is_empty())),
        None => (who, None),
    }
}

/// A variant of a body's model, as far as a picture of it goes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Variant {
    /// None for a body with no variants.
    pub name: Option<String>,
    /// The body has this one when nothing says another.
    pub usual: bool,
    /// What of its model is drawn: the head, the helmet, the armour.
    pub parts: String,
    /// The colours it is painted.
    pub colours: String,
}

/// One look of a body, in a list.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    /// `Elite, zealot`, or `Johnson`.
    pub name: String,
    /// What it is listed under: `Elite`, or `Johnson`.
    pub group: String,
    /// The variants that look like this, by their place. The first is the one
    /// to draw.
    pub of: Vec<usize>,
}

/// Variants that are somebody by name, and not a kind of their body.
const NAMED: [(&str, &str); 2] = [("johnson", "Johnson"), ("tartarus", "Tartarus")];
/// How somebody talks, which the game writes after the look: a gruff
/// sergeant, a dopey grunt.
const MOODS: [&str; 16] = ["nrl", "cky", "ntz", "tmd", "grf", "cts", "tgh", "ssy", "scl", "dog", "crz", "dop", "bth", "crl", "her", "por"];
/// Words that say nothing more: the body as everybody knows it, and the
/// guard of an `honor_guard`, whom the elites have as `honor`.
const PLAIN: [&str; 5] = ["default", "base", "standard", "minor", "guard"];
/// What a word of the game's is in ours.
const WORDS: [(&str, &str); 6] =
    [("sarge", "sergeant"), ("odst", "ODST"), ("honor", "honour guard"), ("council", "councillor"), ("soc", "spec ops commander"), ("nude", "without armour")];

/// The look of a variant, without how he talks.
fn look_of(variant: &str) -> &str {
    match variant.rsplit_once('_') {
        Some((look, mood)) if MOODS.contains(&mood) => look,
        _ => variant,
    }
}

/// What `variant` of `body` is listed under, and its name there.
fn called(body: &str, variant: &str) -> (String, String) {
    let look = look_of(variant);
    let words = |of: &str, but: &[String]| {
        let said = of.split('_').filter(|w| !w.is_empty() && !PLAIN.contains(w) && !but.iter().any(|b| b == w));
        said.map(|w| WORDS.iter().find(|(game, _)| *game == w).map_or(w, |(_, ours)| *ours)).collect::<Vec<_>>().join(" ")
    };
    let told = |group: &str, rest: String| {
        let name = if rest.is_empty() { group.to_owned() } else { format!("{group}, {rest}") };
        (group.to_owned(), name)
    };
    let named = NAMED.iter().find(|(game, _)| look.split('_').next() == Some(*game));
    if let Some((game, ours)) = named {
        return told(*ours, words(look, &[(*game).to_owned()]));
    }
    let own: Vec<String> = body.split_whitespace().map(str::to_lowercase).collect();
    told(body, words(look, &own))
}

/// The looks of a body called `body`, the usual one first. Variants that make
/// the same picture are one look, and so are those that only talk
/// differently.
pub fn looks(body: &str, variants: &[Variant]) -> Vec<Look> {
    let look = |n: usize| variants[n].name.as_deref().map_or("", look_of);
    let mut order: Vec<usize> = (0..variants.len()).collect();
    order.sort_by_key(|n| !variants[*n].usual);
    let mut of: Vec<Vec<usize>> = Vec::new();
    for n in order {
        let same = |first: usize| variants[first].parts == variants[n].parts && (look(first) == look(n) || variants[first].colours == variants[n].colours);
        match of.iter_mut().find(|of| same(of[0])) {
            Some(of) => of.push(n),
            None => of.push(vec![n]),
        }
    }
    let mut looks: Vec<Look> = Vec::new();
    for of in of {
        let (group, name) = called(body, variants[of[0]].name.as_deref().unwrap_or_default());
        // Two that only their faces tell apart are numbered.
        let before = looks.iter().filter(|l| l.name == name || l.name.strip_prefix(&name).is_some_and(|n| n.trim_start().parse::<usize>().is_ok())).count();
        let name = if before == 0 { name } else { format!("{name} {}", before + 1) };
        looks.push(Look { name, group, of });
    }
    // A body with one look is called what it is.
    if let [one] = looks.as_mut_slice()
        && one.group == body
        && variants[one.of[0]].usual
    {
        body.clone_into(&mut one.name);
    }
    looks
}

#[cfg(test)]
mod tests {
    use super::*;

    fn variants(all: &[(&str, &str, &str)], usual: &str) -> Vec<Variant> {
        all.iter().map(|(name, parts, colours)| Variant { name: Some((*name).to_owned()), usual: *name == usual, parts: (*parts).to_owned(), colours: (*colours).to_owned() }).collect()
    }

    fn names(body: &str, of: &[Variant]) -> Vec<String> {
        looks(body, of).into_iter().map(|l| l.name).collect()
    }

    const MARINES: [(&str, &str, &str); 10] = [
        ("johnson", "johnson", ""),
        ("default_nrl", "perez helmet", ""),
        ("default_cky", "banks helmet", ""),
        ("default_ntz", "smith helmet", ""),
        ("pilot_nrl", "morgan", ""),
        ("sarge_grf", "morgan packs", ""),
        ("johnson_combat", "johnson", ""),
        ("johnson_dress", "johnson dress", "blue"),
        ("dress_grf", "morgan dress", ""),
        ("dress_cts", "walter dress", ""),
    ];

    #[test]
    fn a_name_is_written_and_read_back() {
        let marine = "bipd:objects/characters/marine/marine";
        assert_eq!(written(marine, None), marine);
        assert_eq!(read(marine), (marine, None));
        let johnson = written(marine, Some("johnson"));
        assert_eq!(johnson, "bipd:objects/characters/marine/marine#johnson");
        assert_eq!(read(&johnson), (marine, Some("johnson")));
        assert_eq!(read("bipd:a#"), ("bipd:a", None));
    }

    #[test]
    fn johnson_is_johnson_and_not_a_kind_of_marine() {
        let of = variants(&MARINES, "default_nrl");
        assert_eq!(
            names("Marine", &of),
            ["Marine", "Johnson", "Marine 2", "Marine 3", "Marine, pilot", "Marine, sergeant", "Johnson, dress", "Marine, dress", "Marine, dress 2"]
        );
        let looks = looks("Marine", &of);
        assert_eq!((looks[0].of.as_slice(), looks[1].of.as_slice()), ([1].as_slice(), [0, 6].as_slice()), "the same picture is one look");
        let groups: Vec<&str> = looks.iter().map(|l| l.group.as_str()).collect();
        assert_eq!(groups, ["Marine", "Johnson", "Marine", "Marine", "Marine", "Marine", "Johnson", "Marine", "Marine"]);
    }

    #[test]
    fn a_rank_is_told_by_its_colours_and_not_by_how_he_talks() {
        let elites = [("minor_scl", "", "blue"), ("minor_dog", "", "bluer"), ("zealot_scl", "", "gold"), ("zealot_dog", "", "gold too"), ("stealth_major_dog", "", "grey"), ("honor_guard_scl", "guard", "red"), ("soc", "scar", "white")];
        assert_eq!(names("Elite", &variants(&elites, "minor_scl")), ["Elite", "Elite, zealot", "Elite, stealth major", "Elite, honour guard", "Elite, spec ops commander"]);
        // A level that has none of the usual ones.
        assert_eq!(names("Elite", &variants(&elites[2..5], "minor_scl")), ["Elite, zealot", "Elite, stealth major"]);
    }

    #[test]
    fn a_body_with_one_look_is_one_row() {
        assert_eq!(names("Lord hood", &[Variant { usual: true, ..Variant::default() }]), ["Lord hood"]);
        assert_eq!(names("Prophet truth", &variants(&[("truth", "", "")], "truth")), ["Prophet truth"]);
        assert_eq!(names("Miranda", &variants(&[("default", "a", ""), ("combat", "a", ""), ("dress", "b", "")], "default")), ["Miranda", "Miranda, dress"]);
        assert!(looks("Nobody", &[]).is_empty());
    }
}
