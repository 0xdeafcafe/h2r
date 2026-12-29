//! What each kit does to the files it is for. The rewrite runs them
//! (`PackageRewrite`; docs/tools/workspace/tag-workspace.md, "Kits are build
//! steps"). The host supplies the high-resolution picture observer.
use std::collections::BTreeMap;
use std::sync::Arc;

use ::game::bot_mark;
use ::game::icons::Icons;
use campaign_cards::{Added, Card, Table};
use content_hash::{Hasher, Sha256};
use map::{FourCC, Map};

use super::Kit;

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
