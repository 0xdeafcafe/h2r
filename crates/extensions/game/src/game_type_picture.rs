//! The game type picture on the pregame lobby's panel: `0x250a43`
//! ported to Rust (docs/game/ui-builder-settings-dialog.md, "The game
//! type picture").
//!
//! **Retail's.** The lobby's panel update (`0x2501c0`, at `0x2502b3`) and
//! `0x251e8c` call it with EAX a game variant and ECX the bitmap widget of
//! `mp_games2.bitm` (or null). It reads the record's engine index (`+0x44`),
//! picks an image of `mp_games2`, stores it through `0x2b0a14` and sets the
//! widget's visible byte (`+0x6e`). EAX and EDX are scratch; both callers
//! reload what they need after it. A script variant plays on Slayer's
//! template, so retail shows Slayer's Spartan for every script.
//!
//! **Ours.** The port picks the same image for every record, except a
//! record whose script files under one of our own game types
//! (`community_variants::filed_type`: Siege, Firefight, Party Games): it
//! gets that mode's icon (`ui_kit::dialog::icon::for_mode`). An index the
//! user's `mainmenu.map` does not have leaves the image as the widget made
//! it (`list_class::set_image` refuses it).

use ::rules::types::Type;
use guest_layout::entry::{Cx, EntryError, EntryFuture, Ret};
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points;
use hooks::{BuildError, Builder};
use variants::record::{ENGINE_AT, GameType, GameVariant, RECORD_SIZE};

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

/// The `icon::for_mode` key of one of our game types.
pub fn mode_key(ty: Type) -> Option<&'static str> {
    match ty {
        Type::Siege => Some("siege"),
        Type::Firefight => Some("firefight"),
        Type::Party => Some("party"),
        _ => None,
    }
}

/// The image for `record`: its mode's own icon when it has one, else
/// retail's by its engine index.
pub fn image_for(record: &GameVariant) -> u16 {
    crate::community_variants::filed_type(&record.name(), record.ext_block(), record.game_type())
        .and_then(mode_key)
        .and_then(icon::for_mode)
        .unwrap_or_else(|| retail_image(record.game_type().engine()))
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
    fn our_types_have_keys_and_icons() {
        assert_eq!(mode_key(Type::Slayer), None);
        for ty in [Type::Siege, Type::Firefight, Type::Party] {
            let key = mode_key(ty).unwrap();
            assert!(icon::for_mode(key).is_some(), "{key}");
        }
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
