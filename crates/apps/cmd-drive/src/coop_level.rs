//! The game and level an `h2 coop test` run plays
//! (docs/live/coop/live-coop-test.md 12.7). Halo 2's retail campaign is the
//! default and needs no pick. An imported campaign (Halo 1, Halo 3) is
//! resolved from the same list the game's campaign picker shows: the
//! manifests under `<data>/campaigns` (`game::campaigns::installed`), in
//! the picker's order (`game::campaigns::Picker::new`), so the driver
//! ([`crate::coop_drive`]) knows which row to press.

use std::path::Path;

use anyhow::{Result, bail};
use content::campaign_list::{CampaignManifest, HALO2_ORDER, MANIFEST_FILE};

/// The game a run plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Title {
    #[default]
    Halo2,
    Halo1,
    Halo3,
}

impl Title {
    /// `halo1`, `halo2` or `halo3`: the campaign key and `--game`'s value.
    pub fn key(self) -> &'static str {
        match self {
            Title::Halo1 => "halo1",
            Title::Halo2 => "halo2",
            Title::Halo3 => "halo3",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        [Title::Halo1, Title::Halo2, Title::Halo3]
            .into_iter()
            .find(|t| t.key() == s)
    }
}

/// An imported campaign's level, and where the menus put it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub title: Title,
    /// The level's map name (`a30`).
    pub map: String,
    /// The level's name in the list (`Halo`).
    pub name: String,
    /// The campaign's row in the game picker.
    pub campaign_row: u32,
    /// The level's place in the campaign's level list (play order).
    pub level_index: u32,
}

impl Target {
    /// `halo1 a30 (Halo)`, as the verdict names the run.
    pub fn label(&self) -> String {
        format!("{} {} ({})", self.title.key(), self.map, self.name)
    }
}

/// The keys of the picker's rows in order: campaigns whose `order` is
/// below [`HALO2_ORDER`], then `halo2`, then the rest; each group by
/// `order` (none is 0), then key.
pub fn picker_keys(manifests: &[CampaignManifest]) -> Vec<String> {
    let mut sorted: Vec<&CampaignManifest> = manifests.iter().collect();
    sorted.sort_by(|a, b| {
        (a.campaign.order.unwrap_or(0), &a.campaign.key)
            .cmp(&(b.campaign.order.unwrap_or(0), &b.campaign.key))
    });
    let above = |m: &&CampaignManifest| m.campaign.order.is_some_and(|o| o < HALO2_ORDER);
    let mut keys: Vec<String> = sorted.iter().copied().filter(above).map(|m| m.campaign.key.clone()).collect();
    keys.push(Title::Halo2.key().into());
    keys.extend(sorted.iter().copied().filter(|m| !above(m)).map(|m| m.campaign.key.clone()));
    keys
}

/// The campaigns installed under `<data>/campaigns`, as the game lists
/// them. `with_builtin_halo1` adds Halo 1's built-in manifest when none is
/// installed yet (`--extras` installs Halo 1 when the game starts).
pub fn installed(data: &Path, with_builtin_halo1: bool) -> Vec<CampaignManifest> {
    let mut out = Vec::new();
    let mut dirs: Vec<_> = std::fs::read_dir(data.join("campaigns"))
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    for dir in dirs {
        let Ok(text) = std::fs::read_to_string(dir.join(MANIFEST_FILE)) else {
            continue;
        };
        let Ok(mut m) = CampaignManifest::parse(&text) else {
            continue;
        };
        if dir.file_name().and_then(|n| n.to_str()) != Some(m.campaign.key.as_str()) {
            continue;
        }
        if let Some(b) = CampaignManifest::builtin(&m.campaign.key) {
            m.fill_from(&b);
        }
        out.push(m);
    }
    if with_builtin_halo1
        && !out.iter().any(|m| m.campaign.key == Title::Halo1.key())
        && let Some(b) = CampaignManifest::builtin(Title::Halo1.key())
    {
        out.push(b);
    }
    out
}

/// What `--game` and `--level` name among `manifests`. `None` is Halo 2's
/// retail campaign, which the lobby opens on by itself. Without `--level`
/// an imported campaign plays its first level.
pub fn resolve(
    title: Title,
    level: Option<&str>,
    manifests: &[CampaignManifest],
) -> Result<Option<Target>> {
    if title == Title::Halo2 {
        if let Some(l) = level {
            bail!(
                "--level {l}: Halo 2's lobby opens on its first level; --level picks a level of an imported campaign (--game halo1 or halo3)"
            );
        }
        return Ok(None);
    }
    let key = title.key();
    let Some(m) = manifests.iter().find(|m| m.campaign.key == key) else {
        let have: Vec<&str> = manifests.iter().map(|m| m.campaign.key.as_str()).collect();
        bail!(
            "--game {key}: no `{key}` campaign installed in the host's data (installed: {}); import it into <root>/alpha/data{}",
            if have.is_empty() { "none".into() } else { have.join(", ") },
            if title == Title::Halo1 { " or pass --extras" } else { "" },
        );
    };
    let index = match level {
        None => 0,
        Some(l) => m
            .levels
            .iter()
            .position(|v| v.map.eq_ignore_ascii_case(l) || v.name.eq_ignore_ascii_case(l))
            .ok_or_else(|| {
                let maps: Vec<&str> = m.levels.iter().map(|v| v.map.as_str()).collect();
                anyhow::anyhow!("--level {l}: not a {key} level (levels: {})", maps.join(", "))
            })?,
    };
    let Some(level) = m.levels.get(index) else {
        bail!("--game {key}: the campaign lists no levels");
    };
    let row = picker_keys(manifests)
        .iter()
        .position(|k| k == key)
        .expect("the campaign is in the picker's list");
    Ok(Some(Target {
        title,
        map: level.map.clone(),
        name: level.name.clone(),
        campaign_row: row as u32,
        level_index: index as u32,
    }))
}

#[cfg(test)]
mod tests;
