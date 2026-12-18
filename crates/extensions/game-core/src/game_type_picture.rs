//! Select Game pane pictures and the pregame lobby's icon: `0x250a43`
//! ported to Rust (docs/extensions/game/ui-builder-settings-dialog.md, "The game
//! type picture").
//!
//! **Retail's.** The lobby's panel update (`0x2501c0`, at `0x2502b3`) and
//! `0x251e8c` call it with EAX a game variant and ECX the bitmap widget of
//! `mp_games2.bitm` (or null). It reads the record's engine index (`+0x44`),
//! picks an image of `mp_games2`, stores it through `0x2b0a14` and sets the
//! widget's visible byte (`+0x6e`). EAX and EDX are scratch; both callers
//! reload what they need after it.
//!
//! Script records take the picture of their filed type
//! (`community_variants::filed_type`). Each community row has its own
//! pane picture ([`pane_image`]) and icon (`ui_kit::dialog::icon::for_mode`).
//! `list_class::set_image` retains the widget's image if the bitmap tag
//! lacks the requested index.

use ::rules::types::Type;
use guest_layout::entry::{Cx, EntryError, EntryFuture, Ret};
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points;
use hooks::{BuildError, Builder};
use variants::record::{ENGINE_AT, GameType, GameVariant, RECORD_SIZE};

use crate::community_variants::Row;
use crate::ui_kit::dialog::icon;

/// A widget's visible byte (as `crate::lobby_options` has it).
const WIDGET_VISIBLE: u32 = 0x6e;

/// Retail's image for an engine index: the table `0x250a43` branches over.
pub fn retail_image(engine: i32) -> u16 {
    match GameType::from_engine(engine) {
        GameType::Ctf => icon::FLAG,
        GameType::Slayer => icon::SPARTAN,
        GameType::Oddball => icon::SKULL,
        GameType::King => icon::CROWN,
        GameType::Juggernaut => icon::HELMET,
        GameType::Territories => icon::SQUARES,
        GameType::Assault => icon::BOMB,
        GameType::Script | GameType::Other(_) => icon::QUESTION,
    }
}

/// The large picture in both Select Game pickers. A missing image leaves
/// the original pane's picture in place.
pub(crate) fn pane_image(row: Row) -> Option<u16> {
    let id = match row {
        Row::PartyGames => "picture-party-games-2",
        Row::Firefight => "picture-firefight-2",
        Row::Siege => "picture-siege-2",
        Row::Incursion => "picture-incursion",
    };
    u16::try_from(crate::ui_art::MP_GAMES.image(id)?).ok()
}

/// The `icon::for_mode` key of one of our game types.
pub fn mode_key(ty: Type) -> Option<&'static str> {
    Row::of_type(ty).map(|_| ty.name())
}

/// The image for the displayed game type. Script records use the script's
/// game type instead of the engine index reserved for running scripts.
pub fn image_for(record: &GameVariant) -> u16 {
    let game_type =
        crate::community_variants::filed_type(&record.name(), record.ext_block(), record.game_type());
    if let Some(image) = game_type.and_then(mode_key).and_then(icon::for_mode) {
        return image;
    }
    let engine = if record.game_type() == GameType::Script {
        game_type.map_or(GameType::Slayer.engine(), |ty| i32::from(ty.engine()))
    } else {
        record.game_type().engine()
    };
    retail_image(engine)
}

/// The port: `variant` the guest record, `widget` the picture (null: none).
pub fn show(m: &mut dyn GuestMemory, variant: u32, widget: u32) -> Result<(), MemFault> {
    if widget == 0 {
        return Ok(());
    }
    let mut raw = [0u8; RECORD_SIZE];
    m.read(variant, &mut raw)?;
    let image = match GameVariant::from_bytes(&raw) {
        Ok(record) => image_for(&record),
        // Not a record: retail's table over the raw engine index.
        Err(_) => retail_image(m.u32(variant.wrapping_add(ENGINE_AT as u32))? as i32),
    };
    crate::list_class::set_image(m, widget, image)?;
    m.set_u8(widget.wrapping_add(WIDGET_VISIBLE), 1)
}

/// Installs the port over `0x250a43`.
pub fn build(b: &mut Builder) -> Result<(), BuildError> {
    b.raw().before(&points::GAME_TYPE_PICTURE, "the game type picture", |c| {
        let (variant, widget) = (c.cpu.eax, c.cpu.ecx);
        c.answer_async(move |cx| -> EntryFuture {
            Box::pin(async move { run(cx, variant, widget) })
        })
    });
    Ok(())
}

fn run(cx: Cx, variant: u32, widget: u32) -> Result<Ret, EntryError> {
    cx.write(|m| show(m, variant, widget))?;
    Ok(Ret::new(0, 0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::list_class::{BITMAP_IMAGES, WIDGET_BLOCK, WIDGET_IMAGE};
    use guest_layout::testing::FakeGuest;
    use variants::ext::{Ext, Mode, Script};

    const WIDGET: u32 = 0x0010_0000;
    const BLOCK: u32 = 0x0010_1000;
    const ENTRIES: u32 = 0x0010_2000;
    const TAG: u32 = 0x0010_3000;
    const VARIANT: u32 = 0x0020_0000;

    /// A picture widget on an `mp_games2` of `images` images, and room for
    /// a record.
    fn guest(images: u32) -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(WIDGET, 0x1000)
            .map(BLOCK, 0x1000)
            .map(ENTRIES, 0x1000)
            .map(TAG, 0x1000)
            .map(VARIANT, 0x1000)
            .map(points::TAG_ENTRIES.base & !0xfff, 0x1000);
        g.put_u32(WIDGET + WIDGET_BLOCK, BLOCK)
            .put_u32(BLOCK + 0x1c, 0xe5b5_0003)
            .put_u32(points::TAG_ENTRIES.base, ENTRIES)
            .put_u32(ENTRIES + 3 * 0x10 + 8, TAG)
            .put_u32(TAG + BITMAP_IMAGES, images);
        g
    }

    fn put(g: &mut FakeGuest, record: &GameVariant) {
        g.put(VARIANT, record.bytes());
    }

    fn firefight() -> GameVariant {
        let mut record = GameVariant::blank(GameType::Slayer);
        let ext = Ext {
            script: Script { mode: Mode::Firefight, ..Script::default() },
            ..Ext::default()
        };
        record.set_ext(&ext).unwrap();
        record
    }

    #[test]
    fn retail_table_is_the_guests() {
        let by_engine: Vec<u16> = [1, 2, 3, 4, 7, 8, 9, 0, 5, 99].map(retail_image).to_vec();
        assert_eq!(by_engine, [6, 0, 3, 1, 4, 8, 7, 10, 10, 10]);
    }

    #[test]
    fn select_game_rows_have_their_own_pane_pictures_and_lobby_icons() {
        for (row, picture, small) in [
            (Row::PartyGames, 12, 21),
            (Row::Firefight, 13, 11),
            (Row::Siege, 14, 19),
            (Row::Incursion, 15, 22),
        ] {
            let ty = row.game_type();
            assert_eq!(pane_image(row), Some(picture), "{row:?}");
            assert_eq!(mode_key(ty), Some(ty.name()));
            assert_eq!(icon::for_mode(ty.name()), Some(small), "{row:?}");
            let entry = crate::community_variants::listed()
                .iter()
                .flatten()
                .find(|e| e.game_type == ty)
                .unwrap();
            assert_eq!(image_for(&entry.record), small, "{row:?}");
        }
    }

    #[test]
    fn select_game_keeps_the_original_picture_when_the_bitmap_lacks_the_slot() {
        let mut g = guest(12);
        g.put_u16(WIDGET + WIDGET_IMAGE, 3);
        for row in Row::ALL {
            assert!(!crate::list_class::set_image(&mut g, WIDGET, pane_image(row).unwrap()).unwrap());
            assert_eq!(g.u16(WIDGET + WIDGET_IMAGE).unwrap(), 3);
        }
    }

    #[test]
    fn select_game_scripts_without_their_own_picture_keep_the_retail_icon() {
        assert_eq!(mode_key(Type::Juggernaut), None);
        let entry = crate::community_variants::listed_named("Clint Eastwood").unwrap();
        assert_eq!(image_for(&entry.record), icon::HELMET);
    }

    #[test]
    fn a_retail_record_shows_its_types_icon() {
        let mut g = guest(32);
        put(&mut g, &GameVariant::blank(GameType::Assault));
        show(&mut g, VARIANT, WIDGET).unwrap();
        assert_eq!(g.u16(WIDGET + WIDGET_IMAGE).unwrap(), icon::BOMB);
        assert_eq!(g.u8(WIDGET + WIDGET_VISIBLE).unwrap(), 1);
    }

    #[test]
    fn each_panel_update_replaces_the_previous_game_type_icon() {
        let mut g = guest(32);
        for (ty, image) in [
            (GameType::Assault, icon::BOMB),
            (GameType::Slayer, icon::SPARTAN),
            (GameType::Assault, icon::BOMB),
        ] {
            put(&mut g, &GameVariant::blank(ty));
            show(&mut g, VARIANT, WIDGET).unwrap();
            assert_eq!(g.u16(WIDGET + WIDGET_IMAGE).unwrap(), image);
            assert_eq!(g.u8(WIDGET + WIDGET_VISIBLE).unwrap(), 1);
        }
    }

    #[test]
    fn a_firefight_script_on_slayers_template_shows_firefights_icon() {
        let record = firefight();
        let want = icon::for_mode("firefight").unwrap();
        assert_eq!(image_for(&record), want);
        assert_ne!(want, icon::SPARTAN);
        let mut g = guest(32);
        put(&mut g, &record);
        show(&mut g, VARIANT, WIDGET).unwrap();
        assert_eq!(g.u16(WIDGET + WIDGET_IMAGE).unwrap(), want);
    }

    #[test]
    fn a_script_carrier_uses_the_slayer_template_icon() {
        assert_eq!(image_for(&GameVariant::blank(GameType::Script)), icon::SPARTAN);
    }

    #[test]
    fn an_icon_the_map_lacks_leaves_the_widgets_image() {
        let mut g = guest(11);
        put(&mut g, &firefight());
        show(&mut g, VARIANT, WIDGET).unwrap();
        assert_eq!(g.u16(WIDGET + WIDGET_IMAGE).unwrap(), 0, "the widget's own");
        assert_eq!(g.u8(WIDGET + WIDGET_VISIBLE).unwrap(), 1, "still shown");
    }

    #[test]
    fn no_widget_is_nothing() {
        let mut g = guest(32);
        show(&mut g, VARIANT, 0).unwrap();
    }
}
