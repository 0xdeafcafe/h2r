//! The catalogue as text, a line an entry.

use std::fmt::Write;

use crate::catalogue::{Catalogue, Entry, Source};
use crate::sort::{Aside, Palette};

/// What to print.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Show {
    /// One palette, or all of them.
    pub palette: Option<Palette>,
    /// Only what could not be sorted.
    pub unsorted: bool,
    /// Name what is set aside as well as counting it.
    pub aside: bool,
    /// Each entry's source, reason, materials and needs.
    pub full: bool,
}

/// Maps named on a line before the rest are counted.
const MAPS: usize = 3;

impl Catalogue {
    pub fn text(&self, show: &Show) -> String {
        let mut out = String::new();
        if !show.unsorted {
            for palette in Palette::ALL {
                if show.palette.is_none_or(|p| p == palette) {
                    let entries: Vec<&Entry> = self.palette(palette).collect();
                    section(&mut out, palette.title(), &entries, show, false);
                }
            }
        }
        if show.palette.is_some() {
            return out;
        }
        // The reason is the point of these.
        let unsorted: Vec<&Entry> = self.unsorted().collect();
        section(&mut out, "Not sorted", &unsorted, show, true);
        if show.unsorted {
            return out;
        }
        if show.aside {
            for aside in Aside::ALL {
                let entries: Vec<&Entry> = self.aside(aside).collect();
                section(&mut out, aside.title(), &entries, show, true);
            }
        } else {
            let _ = writeln!(out, "Set aside");
            for aside in Aside::ALL {
                let _ = writeln!(out, "  {:<34} {}", aside.title(), self.aside(aside).count());
            }
        }
        out
    }
}

fn section(out: &mut String, title: &str, entries: &[&Entry], show: &Show, reason: bool) {
    let _ = writeln!(out, "{title}: {}", entries.len());
    for e in entries {
        line(out, e);
        if show.full {
            full(out, e);
        } else if reason {
            let _ = writeln!(out, "      {}", e.why);
        }
    }
    out.push('\n');
}

fn line(out: &mut String, e: &Entry) {
    let maps = if e.maps.len() > MAPS {
        format!("{} +{}", e.maps[..MAPS].join(", "), e.maps.len() - MAPS)
    } else {
        e.maps.join(", ")
    };
    let _ = writeln!(
        out,
        "  {:<38} {:<14} {:<10} {:<18} {:<13} {:<12} {maps}",
        e.name,
        e.kind.name(),
        e.look.map_or("-", |l| l.name()),
        size(e),
        e.moves.name(),
        if e.collision { "solid" } else { "no collision" },
    );
}

/// "3.1 x 2.0 x 1.4", or "about 2.0" from the tag's own radius.
fn size(e: &Entry) -> String {
    match e.extents {
        Some([x, y, z]) => format!("{x:.1} x {y:.1} x {z:.1}"),
        None if e.radius > 0.0 => format!("about {:.1}", e.radius * 2.0),
        None => "-".to_string(),
    }
}

fn full(out: &mut String, e: &Entry) {
    match &e.source {
        Source::Tag { group, path } => {
            let _ = writeln!(out, "      {group} {path}");
        }
        Source::Level(spots) => {
            for s in spots {
                let _ = writeln!(
                    out,
                    "      {} structure {}, object {}, stands {} times",
                    s.level, s.bsp, s.object, s.times
                );
            }
        }
    }
    if let Some(r) = &e.recipe {
        let from: Vec<String> = r.placements.iter().flatten().map(u32::to_string).collect();
        let _ = writeln!(
            out,
            "      built as {} from placement {} of {}",
            r.key,
            from.join(", "),
            r.level
        );
    }
    let _ = writeln!(out, "      {}", e.why);
    if !e.materials.is_empty() {
        let _ = writeln!(out, "      materials: {}", e.materials.join(", "));
    }
    for n in &e.needs {
        let _ = writeln!(out, "      needs {} {}", n.group, n.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalogue::tests::catalogue;

    #[test]
    fn the_whole_list_has_every_palette_and_says_why_a_thing_is_not_sorted() {
        let text = catalogue().text(&Show::default());
        for palette in Palette::ALL {
            assert!(text.contains(&format!("{}: ", palette.title())), "{text}");
        }
        assert!(text.contains("Not sorted: 1\n  flag "), "{text}");
        assert!(text.contains("neither its materials (plain)"), "{text}");
        // What is set aside is counted and not named.
        assert!(text.contains(Aside::Ground.title()) && !text.contains("Ground 1"));
    }

    #[test]
    fn one_palette_is_only_that_palette() {
        let show = Show {
            palette: Some(Palette::Rocks),
            ..Show::default()
        };
        let text = catalogue().text(&show);
        assert!(text.starts_with("Rocks: 2\n  Rock 1 (ONE) "), "{text}");
        assert!(text.contains("3.0 x 3.0 x 3.0"), "{text}");
        assert!(!text.contains("Vehicles") && !text.contains("Not sorted"));
    }

    #[test]
    fn in_full_an_entry_says_where_it_is_from() {
        let show = Show {
            full: true,
            aside: true,
            ..Show::default()
        };
        let text = catalogue().text(&show);
        assert!(
            text.contains("two structure 0, object 8, stands 3 times"),
            "{text}"
        );
        assert!(
            text.contains("built as one-rock-0-0 from placement 20 of one"),
            "{text}"
        );
        assert!(text.contains(r"scen a\trees\oak_sm"), "{text}");
        assert!(text.contains("Ground 1 (TWO)"), "{text}");
    }
}
