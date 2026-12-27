//! The pages an AI can read about Studio (docs/apps/studio/agent-api/studio-tools.md,
//! "Pages"): the guide as the owner reads it, the formats of the game's
//! files, and the skills. They are the program's and not the library's, so
//! an edit of a page builds this program alone.

use std::borrow::Cow;

use studio::app::guide::{self, Shelf};
use studio_proto::library::Page;

macro_rules! pages {
    ($name:ident, $id:literal, $folder:literal: $($page:literal),+ $(,)?) => {
        const $name: &[Page] = &[$(Page {
            id: concat!($id, "/", $page),
            text: include_str!(concat!("../../../../", $folder, "/", $page, ".md")),
        }),+];
    };
}

pages! { FORMATS, "formats", "docs/formats":
    "content/map-pack-playing",
    "content/map-pack",
    "content/maps-new-maps",
    "content/maps-saving",
    "content/maps-sharing",
    "content/maps",
    "firefight/firefight",
    "font/fonts",
    "game-markers/gametype-marker-forms",
    "game-markers/gametype-markers-drawing",
    "game-markers/gametype-markers",
    "hostfs/hostfs",
    "hs/haloscript",
    "hs/hs-builtins",
    "hs/hs_vm",
    "key-curves/key-curves",
    "map/cache-targets",
    "map/map-builder",
    "map/map-format-records",
    "map/map-format",
    "map/title-updates",
    "map/vista-import",
    "map/vista-mcc-container",
    "mopp/mopp",
    "movies/movies",
    "pathfind/play-space-metrics",
    "rules/game-types-without-carriers",
    "rules/halo3-game-types",
    "rules/rules-editors",
    "rules/rules-engine-carrying",
    "rules/rules-engine-host",
    "rules/rules-engine-ir-api",
    "rules/rules-engine-language",
    "rules/rules-engine-modes",
    "rules/rules-engine-ports",
    "rules/rules-engine-security",
    "rules/rules-engine-workbench",
    "rules/rules-engine",
    "rules/rules-events",
    "rules/rules-language-types-tooling",
    "rules/rules-language-types",
    "rules/rules-presets",
    "rules/rules-start-gate",
    "rules/rules-world-api-limits",
    "rules/rules-world-api-reference",
    "rules/rules-world-api",
    "rules/rules-world-limits",
    "rules/rules-world-modes",
    "settings/settings-menu-screens",
    "settings/settings-menu",
    "shader-program/shader-program",
    "shaders/shaders-fog",
    "shaders/shaders-pixel",
    "shaders/shaders-shadow-maps",
    "shaders/shaders-testing",
    "shaders/shaders",
    "tags/animation",
    "tags/collision",
    "tags/decorator-cache",
    "tags/effects",
    "tags/lighting",
    "tags/localization",
    "tags/low-detail-region",
    "tags/objects",
    "tags/pathfinding",
    "tags/shader-instances",
    "tags/sound",
    "tags/source-formats",
    "tags/structure-bsp",
    "tags/tag-definitions",
    "tags/tag-repo",
    "tags/tag-schema",
    "tags/ui-classes",
    "tags/ui-validation",
    "tags/ui",
    "tags/vista-mcc-bitmaps",
    "tags/vista-mcc-geometry",
    "tags/vista-mcc-layouts",
    "variants/community-gametypes",
    "variants/rules-variants-lineup",
    "variants/rules-variants",
    "variants/variants",
    "xenos-ucode/xenos-ucode",
    "xma/xma",
    "zstd-any/zstd-any",
}

/// A skill's page is named by its folder.
macro_rules! skills {
    ($($id:literal = $file:literal),+ $(,)?) => {
        const SKILLS: &[Page] = &[$(Page {
            id: concat!("skills/", $id),
            text: include_str!(concat!("../../../../.claude/skills/", $file)),
        }),+];
    };
}

skills! {
    "h2-studio-agent" = "h2-studio-agent/SKILL.md",
    "h2-studio-content" = "h2-studio-content/SKILL.md",
    "h2-blockout" = "h2-blockout/SKILL.md",
    "h2-concepts-look" = "h2-concepts-look/SKILL.md",
    "h2-art-bible" = "h2-art-bible/SKILL.md",
    "h2-agent-api" = "h2-agent-api/SKILL.md",
    "h2-rules" = "h2-rules/SKILL.md",
    "h2-rules/language" = "h2-rules/references/language.md",
    "h2-rules/recipes" = "h2-rules/references/recipes.md",
}

/// The guide's pages that have a text of their own.
fn guide_pages() -> impl Iterator<Item = Page> {
    let shelves = [Shelf::Alone, Shelf::Editors, Shelf::Keeping];
    shelves.into_iter().flat_map(guide::pages).filter_map(|id| match guide::whole(id)? {
        // A page is kept for as long as the program runs, once.
        Cow::Borrowed(text) => Some(Page { id: format!("guide/{id}").leak(), text }),
        Cow::Owned(_) => None,
    })
}

/// Hands the pages to the tools and the MCP server.
pub fn install() {
    studio_proto::library::install(guide_pages().chain(FORMATS.iter().copied()).chain(SKILLS.iter().copied()));
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    /// Every `.md` under `dir` but the dated notes, as the list names it.
    fn files(dir: &Path, under: &str, all: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_stem().unwrap().to_str().unwrap().to_owned();
            if path.is_dir() {
                if name != "notes" {
                    files(&path, &format!("{under}{name}/"), all);
                }
            } else if path.extension().is_some_and(|e| e == "md") {
                all.push(format!("{under}{name}"));
            }
        }
    }

    #[test]
    fn every_format_is_in_the_library() {
        let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/formats");
        if !docs.is_dir() {
            return; // A build away from the checkout has the list alone.
        }
        let mut all = Vec::new();
        files(&docs, "formats/", &mut all);
        all.sort();
        let mut listed: Vec<String> = FORMATS.iter().map(|page| page.id.to_owned()).collect();
        listed.sort();
        assert_eq!(listed, all, "src/library.rs lists the pages of docs/formats");
    }

    #[test]
    fn every_page_has_an_id_of_its_own_and_a_title() {
        install();
        let pages = studio_proto::library::pages();
        assert!(pages.iter().any(|page| page.id == "guide/sound"));
        for (i, page) in pages.iter().enumerate() {
            assert!(!page.title().is_empty(), "{}", page.id);
            assert!(!pages[..i].iter().any(|other| other.id == page.id), "{} twice", page.id);
        }
    }
}
