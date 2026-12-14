//! Supply the foreground bot worker with the same rebuilt level as the game.
use std::path::Path;

use anyhow::{Context, Result, ensure};
use boot::level_boot::{self, Difficulty};
use bots::autonav::Source;
use h1_store::key::{split_map_name, split_qualified};

/// Qualified names belong to the store even when a build is missing.
/// Resolve bare names against both sources, just like game.load, so e.g.
/// Zanzibar cannot silently select the other game's collision.
fn store_map(disc: Option<&Path>, data: &Path, name: &str) -> Result<Option<String>> {
    let name = name.trim();
    let name = name.strip_suffix(".map").unwrap_or(name);
    if let Some((game, stem)) = split_qualified(name).or_else(|| split_map_name(name)) {
        let map = game.map_name(stem);
        let request = level_boot::store_request(data, &map, Difficulty::Normal)
            .with_context(|| format!("no imported level {name} in {}", data.display()))?;
        ensure!(
            request.name.eq_ignore_ascii_case(&map),
            "ambiguous imported level {name}"
        );
        return Ok(Some(request.name));
    }
    let Some(stored) = level_boot::store_request(data, name, Difficulty::Normal) else {
        return Ok(None);
    };
    let default;
    let disc = match disc {
        Some(disc) => disc,
        None => {
            default = crate::default_disc()?;
            &default
        }
    };
    let request = level_boot::resolve_in(disc, Some(data), name, Difficulty::Normal)?;
    ensure!(
        request.name == stored.name,
        "use {} to select the imported level {name}",
        stored.name
    );
    Ok(Some(request.name))
}

pub(super) fn source(
    disc: Option<&Path>,
    data: &Path,
    name: &str,
) -> Result<Option<Box<dyn Source>>> {
    let Some(map) = store_map(disc, data, name)? else {
        return Ok(None);
    };
    let (_, stem) = split_map_name(&map).context("unqualified store level")?;
    boot::store_status::nav_source(data, &map, stem).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imported_bot_nav_uses_the_store_index_and_rejects_an_ambiguous_disc_name() {
        let data = std::env::temp_dir().join(format!("bot-nav-store-{}", std::process::id()));
        let disc = data.join("disc");
        let maps = disc.join("maps");
        std::fs::create_dir_all(&maps).unwrap();
        let entries = content::store::tags_root(&data).join("halo3/levels");
        std::fs::create_dir_all(&entries).unwrap();
        for stem in ["guardian", "zanzibar"] {
            let entry = format!(
                r#"stem = "{stem}"
kind = "multiplayer"
source = "disc"
sandbox = "halo2"
scenario = 'scnr:halo3\levels\multi\{stem}\{stem}'
"#
            );
            std::fs::write(entries.join(format!("{stem}.toml")), entry).unwrap();
        }
        // An empty Xbox v8 index is enough for the shared level resolver.
        let mut map = [0u8; 0x820];
        map[..4].copy_from_slice(b"daeh");
        for (at, word) in [
            (4, 8u32),
            (8, 0x820),
            (0x10, 0x800),
            (0x14, 0x20),
            (0x140, 1),
            (0x800, 0x8000_0020),
            (0x808, 0x8000_0020),
            (0x80c, u32::MAX),
            (0x810, u32::MAX),
        ] {
            map[at..at + 4].copy_from_slice(&word.to_le_bytes());
        }
        map[0x120..0x12e].copy_from_slice(b"02.09.27.09809");
        map[0x1bc..0x1c0].copy_from_slice(b"test");
        map[0x7fc..0x800].copy_from_slice(b"toof");
        map[0x81c..].copy_from_slice(b"sgat");
        std::fs::write(maps.join("zanzibar.map"), map).unwrap();
        let find = |name| store_map(Some(&disc), &data, name);
        for name in ["halo3_guardian", "Halo3/Guardian", "guardian.map"] {
            assert_eq!(find(name).unwrap().as_deref(), Some("halo3_guardian"));
        }
        assert_eq!(
            find("halo3/zanzibar").unwrap().as_deref(),
            Some("halo3_zanzibar")
        );
        let ambiguous = find("zanzibar").unwrap_err().to_string();
        assert!(
            ambiguous.contains("halo2/zanzibar") && ambiguous.contains("halo3/zanzibar"),
            "{ambiguous}"
        );
        assert_eq!(find("lockout").unwrap(), None);
        assert!(find("halo3/lockout").is_err());
        std::fs::remove_dir_all(&data).unwrap();
    }
}
