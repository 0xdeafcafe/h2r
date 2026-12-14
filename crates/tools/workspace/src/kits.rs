//! The `kit` builder: a named code builder of ours (docs/apps/studio/studio-redesign.md,
//! "Contents"; "Each content path as a package").
//!
//! A `kit` item's `source` is its settings, `kits/<name>.kit.yaml`; the file's
//! name says which kit it is. The registry of kits is closed:
//!
//! | Kit | Adds | Where |
//! |---|---|---|
//! | `campaign-cards` | our campaigns' level pictures, as new `bitm` tags in mainmenu's level select (`campaign_cards`) | the file `maps\mainmenu.map` |
//! | `glyphs` | the bot mark's gear, the Mods list's marks, the HUD's arrows and rings and the superbounce medals in every font file (`game::bot_mark`), after the button icon sets when the boot has them, then the Halo 1 and Halo 3 weapons' pickup glyphs when the imports drew them (`h1_tags::weapons`, `h3_tags::weapons`) | the files `maps\fonts\*` |
//!
//! Neither changes a map the way a tag item does: a kit's input is the
//! user's own data (the cards found under the data root, the icon choice),
//! which a package does not hold. So [`apply`] only reads the item again,
//! and [`PackageRewrite`](crate::PackageRewrite) runs the kits of the packages
//! in the set on the files they are for, with the inputs its boot gave it
//! ([`KitInputs`](crate::KitInputs)): each kit's step is below. `changes_map`
//! is false for a kit item.
//!
//! | Kit | Step | Skipped when | Cached |
//! |---|---|---|---|
//! | `campaign-cards` | [`add_cards`] on mainmenu, before the set's items | mainmenu holds every card's `bitm` ([`cards_held`]) | in the rewrite's cache, under [`cards_key`], with the datum table in the receipt |
//! | `glyphs` | [`glyphs`] on each font file: the icon sets, then the gear and the marks, then the weapon glyphs | the font draws them all | no: a font is small |
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use ::game::bot_mark;
use campaign_cards::{Added, Card, Table};
use ::game::icons::Icons;
use content::package::{Item, Kind, Package};
use content_hash::{Hasher, Sha256};
use map::{FourCC, Map};
use serde::Deserialize;

use crate::build::{Cx, Failure};
use crate::builders::Job;

/// A kit the registry has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kit {
    CampaignCards,
    Glyphs,
}

/// The suffix of a kit's settings file.
pub const SETTINGS_SUFFIX: &str = ".kit.yaml";

impl Kit {
    pub const ALL: [Kit; 2] = [Kit::CampaignCards, Kit::Glyphs];

    pub fn name(self) -> &'static str {
        match self {
            Self::CampaignCards => "campaign-cards",
            Self::Glyphs => "glyphs",
        }
    }

    /// The kit a settings file's name says: `kits/glyphs.kit.yaml`.
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.name() == name)
    }
}

/// The kit `item` is: a `kit` item whose source is `<folder>/<name>.kit.yaml`.
pub fn kit_of(item: &Item) -> Result<Kit, String> {
    if item.kind != Kind::Kit {
        return Err("not a kit item".into());
    }
    let source = item.source.as_deref().ok_or_else(|| {
        format!("a kit item names its settings file: source = \"kits/<kit>{SETTINGS_SUFFIX}\"")
    })?;
    let file = source.rsplit('/').next().unwrap_or(source);
    let name = file
        .strip_suffix(SETTINGS_SUFFIX)
        .ok_or_else(|| format!("{source}: a kit's settings file ends in {SETTINGS_SUFFIX}"))?;
    Kit::named(name).ok_or_else(|| {
        let all: Vec<_> = Kit::ALL.iter().map(|k| k.name()).collect();
        format!("{name:?} is not a kit (the kits are {})", all.join(", "))
    })
}

/// Which kits the packages of a set carry.
pub fn kits_of(packages: &[&Package]) -> BTreeSet<Kit> {
    packages
        .iter()
        .flat_map(|p| &p.manifest.items)
        .filter_map(|i| kit_of(i).ok())
        .collect()
}

/// Neither kit has a setting yet; a file holds comments, or an empty map.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {}

fn read(job: &Job<'_>) -> Result<Kit, Failure> {
    let kit = kit_of(job.item)?;
    if job.item.tag.is_some() {
        return Err("a kit item adds no tag: drop `tag`".into());
    }
    let text = std::str::from_utf8(job.source).map_err(|e| format!("not text: {e}"))?;
    serde_yaml_ng::from_str::<Option<Settings>>(text).map_err(|e| Failure {
        line: e.location().map(|l| l.line()),
        why: format!("{} settings: {e}", kit.name()),
    })?;
    Ok(kit)
}

pub fn check(job: &Job<'_>) -> Result<(), Failure> {
    read(job).map(drop)
}

/// Changes nothing in the map: the game runs the kit on its files
/// ([`crate::PackageRewrite`]). The item is read again so a build stops on
/// a kit that is not ours or a setting it does not have.
pub fn apply(_cx: &mut Cx<'_>, job: &Job<'_>) -> Result<(), Failure> {
    read(job).map(drop)
}

// ---- the kits' steps ----
//
// What each kit does to the files it is for. The rewrite runs them
// (`PackageRewrite`; docs/tools/workspace/tag-workspace.md, "Kits are build
// steps"). The host supplies the high-resolution picture observer.

/// The host can keep larger copies for the menu overlay using the final
/// bitmap IDs. The same callback runs for new, cached and prebuilt maps.
pub type RegisterLarge = fn(&[u8], &[Card], &BTreeMap<String, u32>) -> anyhow::Result<usize>;

/// `campaign-cards`' input: the level pictures, with the table the level
/// lists read the cards' datums from (`game::campaigns::extend`).
pub struct Cards {
    pub cards: Vec<Card>,
    pub table: Table,
    register_large: RegisterLarge,
}

impl Cards {
    /// `None` without cards: mainmenu is served as it is.
    pub fn new(cards: Vec<Card>, table: Table, register_large: RegisterLarge) -> Option<Self> {
        (!cards.is_empty()).then_some(Self { cards, table, register_large })
    }

    /// Hand the level lists the cards' datums.
    pub(crate) fn fill(&self, table: BTreeMap<String, u32>) {
        *self.table.lock().unwrap_or_else(|e| e.into_inner()) = table;
    }

    /// Keep each card at four times its 220x207 for the menu overlay,
    /// under its datum in `table` (`game::campaign_cards::register_large`): the
    /// level select draws the picture at window resolution
    /// (docs/games/h1-runtime/campaign-picker.md). `mainmenu` is the
    /// disc's, whose template frames the cards.
    pub(crate) fn register_large(&self, mainmenu: &[u8], table: &BTreeMap<String, u32>) {
        match (self.register_large)(mainmenu, &self.cards, table) {
            Ok(n) => eprintln!("campaigns: {n} level pictures at 4x for the menu"),
            Err(e) => eprintln!("campaigns: the level pictures draw at 220x207: {e:#}"),
        }
    }
}

/// The key mainmenu with the cards is cached under, in the rewrite's cache
/// beside the packages' maps: the kit, the cards' code
/// (`build.rs`), the disc's mainmenu (`base`, its
/// SHA-256) and every card, in order.
pub fn cards_key(base: &Sha256, cards: &[Card]) -> Sha256 {
    let mut h = Hasher::default();
    h.update(Kit::CampaignCards.name().as_bytes());
    h.update(env!("CAMPAIGN_CARDS_SOURCE_HASH").as_bytes());
    let field = |h: &mut Hasher, bytes: &[u8]| {
        h.update(&(bytes.len() as u64).to_le_bytes());
        h.update(bytes);
    };
    field(&mut h, &base.0);
    for card in cards {
        field(&mut h, card.map.as_bytes());
        field(&mut h, card.name.as_bytes());
        h.update(&card.width.to_le_bytes());
        h.update(&card.height.to_le_bytes());
        field(&mut h, &card.rgba);
    }
    h.finish()
}

/// [`cards_key`] for a mainmenu whose multiplayer list also grows to
/// `slots` slots (0 for no growth, which is [`cards_key`] itself): a map
/// built for another length is another key.
pub fn mainmenu_key(base: &Sha256, cards: &[Card], slots: usize) -> Sha256 {
    let key = cards_key(base, cards);
    if slots == 0 {
        return key;
    }
    let mut h = Hasher::default();
    h.update(b"map-list");
    h.update(&key.0);
    h.update(&(slots as u64).to_le_bytes());
    h.finish()
}

/// Whether `mainmenu`'s multiplayer list has `slots` slots or more (any
/// list holds the 0 asked for).
pub(crate) fn list_held(mainmenu: &[u8], slots: usize) -> bool {
    slots == 0 || campaign_cards::map_list::slot_count(mainmenu).is_some_and(|n| n >= slots)
}

/// The datums of the cards `mainmenu` holds already, by level map name:
/// `Some` when every card's tag is a `bitm` in it, so the map is served as
/// it is.
pub(crate) fn cards_held(mainmenu: &[u8], cards: &[Card]) -> Option<BTreeMap<String, u32>> {
    let map = Map::from_reader(std::io::Cursor::new(mainmenu)).ok()?;
    cards
        .iter()
        .map(|c| {
            map.tags()
                .iter()
                .find(|t| {
                    t.group == FourCC(*b"bitm")
                        && t.name
                            .as_deref()
                            .is_some_and(|n| n.eq_ignore_ascii_case(&c.name))
                })
                .map(|t| (c.map.clone(), t.id.0))
        })
        .collect()
}

/// `mainmenu` with the cards in it and its multiplayer list grown to
/// `slots` ([`campaign_cards::rewrite_mainmenu`]), or `None`, named on
/// stderr, when they cannot go in.
pub(crate) fn add_cards(mainmenu: &[u8], cards: &[Card], slots: usize) -> Option<Added> {
    let started = timeline::host_clock::Instant::now();
    match campaign_cards::rewrite_mainmenu(mainmenu, cards, slots) {
        Ok(added) => {
            if added.slots != 0 {
                eprintln!("map list: {} slots in mainmenu", added.slots);
            }
            eprintln!(
                "campaigns: {} level pictures added to mainmenu{} ({} ms)",
                added.table.len(),
                if added.framed {
                    ", framed as retail's"
                } else {
                    ", unframed (the template has no frame)"
                },
                started.elapsed().as_millis()
            );
            Some(added)
        }
        Err(e) => {
            eprintln!("campaigns: mainmenu left as it is, no level pictures or map list slots: {e:#}");
            None
        }
    }
}

/// `glyphs` on the font file `path`: the button icon sets when the boot
/// has them ([`Icons::patch_font`]), then the gear and the other marks
/// ([`bot_mark::patch`]), then each game's weapon pickup glyphs when
/// its import drew them (`h2 import halo1`, `h2 import halo3`) ([`font::patch::Patcher::patch`]). `None`
/// when the font has them all already.
pub(crate) fn glyphs(
    path: &str,
    original: &[u8],
    icons: Option<&Icons>,
    weapons: &[Arc<dyn font::patch::Patcher>],
) -> Option<Vec<u8>> {
    let mut out = None;
    if let Some(icons) = icons {
        out = icons.patch_font(original);
        if out.is_none() {
            ::game::log::note(&format!("icons: {path} left as it is"));
        }
    }
    let bytes = out.as_deref().unwrap_or(original);
    match bot_mark::patch(path, bytes) {
        Some(gear) => out = Some(gear),
        None => ::game::log::note(&format!(
            "bot mark: {path} left as it is (a bot's mark draws as a box there)"
        )),
    }
    for set in weapons {
        let bytes = out.as_deref().unwrap_or(original);
        match set.patch(bytes) {
            Some(with) => out = Some(with),
            None => ::game::log::note(&format!("weapon glyphs: {path} left as it is")),
        }
    }
    out
}
