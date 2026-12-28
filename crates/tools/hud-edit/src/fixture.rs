//! An invented map for tests: one HUD bitmap, a player HUD with three
//! bitmap widgets and a number, a weapon HUD, and the biped and weapon
//! that name them. Built with `map::build`; nothing comes from a disc.

use map::build::{Block, TagPayload, TagSet};
use map::flat_bitmap::{FlatBitmap, Sequence, Sprite};
use map::{CacheType, FourCC, TagId};

use crate::layout::{self, bitmap as bw, text as tw};

/// The panel bitmap: 64 by 16, opaque, its blue rising left to right.
pub const PANEL: (u16, u16) = (64, 16);

/// The fixture's widgets' names, in draw order.
pub const BITMAP_WIDGETS: [&str; 3] = ["panel", "meter", "stray"];
pub const TEXT_WIDGETS: [&str; 1] = ["count"];

fn panel() -> FlatBitmap {
    let mut pixels = vec![0u8; usize::from(PANEL.0) * usize::from(PANEL.1) * 4];
    for y in 0..PANEL.1 as usize {
        for x in 0..PANEL.0 as usize {
            // B, G, R, A.
            let i = (y * PANEL.0 as usize + x) * 4;
            pixels[i..i + 4].copy_from_slice(&[(x * 4) as u8, 160, 60, 255]);
        }
    }
    FlatBitmap {
        kind: 4,
        size: PANEL,
        sequences: vec![
            Sequence {
                name: "whole".into(),
                first_image: 0,
                image_count: 1,
                sprites: Vec::new(),
            },
            Sequence {
                name: "left half".into(),
                first_image: 0,
                image_count: 1,
                sprites: vec![Sprite {
                    image: 0,
                    bounds: [0.0, 0.5, 0.0, 1.0],
                    registration: [0.0, 0.0],
                }],
            },
        ],
        pixels,
    }
}

/// A bitmap widget: name, anchor, fullscreen offset (the split-screen
/// ones half of it), sequence, input 0, registration.
fn bitmap_widget(
    name: &str,
    anchor: u16,
    offset: (i16, i16),
    seq: i8,
    input: u8,
    reg: [f32; 2],
    bitmap: TagId,
    shader: TagId,
    state: [u8; 20],
) -> Block {
    let mut b = Block::zeroed(layout::BITMAP_SIZE);
    b.bytes[bw::INPUTS] = input;
    b.bytes[bw::STATE..bw::STATE_END].copy_from_slice(&state);
    b.put_u16(bw::ANCHOR, anchor);
    b.bytes[bw::SEQUENCES..bw::SEQUENCES + 3].fill(seq as u8);
    for (m, at) in bw::OFFSETS.iter().enumerate() {
        let d = if m == 0 { 1 } else { 2 };
        b.put_u16(*at, (offset.0 / d) as u16);
        b.put_u16(at + 2, (offset.1 / d) as u16);
    }
    for at in bw::REGISTRATIONS {
        b.put_f32(at, reg[0]);
        b.put_f32(at + 4, reg[1]);
    }
    b.string_id(bw::NAME as u32, name);
    b.tag_ref(bw::BITMAP as u32, bitmap);
    b.tag_ref(bw::SHADER as u32, shader);
    b
}

/// The frag grenade widgets' state flags (retail, V; docs/games/h1-runtime/hud.md).
pub const FRAG_STATE: [u8; 20] = [0x04, 0, 0, 0, 0, 0, 0, 0, 0x2a, 0x06, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
/// Shown on word A `0x1000` (the retail shield meter's show word).
pub const ALWAYS: [u8; 20] = [0x00, 0x10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

fn nhdt(bitmaps: Vec<Block>, texts: Vec<Block>) -> Block {
    let mut root = Block::zeroed(layout::ROOT_SIZE);
    for (at, list, size) in [
        (layout::ROOT_BITMAPS, bitmaps, layout::BITMAP_SIZE),
        (layout::ROOT_TEXTS, texts, layout::TEXT_SIZE),
    ] {
        if list.is_empty() {
            continue;
        }
        let n = list.len() as u32;
        let mut block = Block::zeroed(0);
        for w in list {
            let base = block.bytes.len() as u32;
            assert_eq!(w.bytes.len(), size);
            block.bytes.extend_from_slice(&w.bytes);
            for mut f in w.fixups {
                f.offset += base;
                block.fixups.push(f);
            }
        }
        root.block(at as u32, n, block);
    }
    root
}

/// The map's bytes and the datums: (map, player HUD, weapon HUD, bitmap).
pub fn build() -> (Vec<u8>, TagId, TagId, TagId) {
    let mut set = TagSet::new(CacheType::Multiplayer, "hudtest", "invented\\hudtest");
    for g in [b"bitm", b"shad", b"nhdt", b"weap", b"bipd"] {
        set.add_group(FourCC(*g), None, None);
    }
    let bitmap = panel()
        .convert()
        .unwrap()
        .install(&mut set, "invented\\hud\\panel")
        .unwrap();
    let shader = |set: &mut TagSet, name: &str| {
        set.add_tag(FourCC(*b"shad"), name, TagPayload::Built(Block::zeroed(0x10)))
            .unwrap()
    };
    let meter = shader(&mut set, "invented\\hud\\shaders\\ammo_meter");
    let plain = shader(&mut set, "invented\\hud\\shaders\\plain");
    let text_flash = shader(&mut set, "invented\\hud\\shaders\\text_flash");
    // Bottom left: the panel (48..112, 404..420), the meter over its left
    // half one row up, and a stray copy that half covers the panel.
    let player = nhdt(
        vec![
            bitmap_widget("panel", 2, (0, -40), 0, 0, [0.0, 0.0], bitmap, plain, ALWAYS),
            bitmap_widget("meter", 2, (0, -56), 1, 17, [0.0, 0.0], bitmap, meter, ALWAYS),
            bitmap_widget("stray", 2, (40, -48), 0, 0, [0.0, 0.0], bitmap, plain, ALWAYS),
        ],
        vec![{
            // Top left at (20, 10), ending there: the frag count.
            let mut t = Block::zeroed(layout::TEXT_SIZE);
            t.bytes[tw::INPUTS] = 20;
            t.bytes[tw::STATE..tw::STATE_END].copy_from_slice(&FRAG_STATE);
            t.put_u16(tw::ANCHOR, 1).put_u16(tw::FLAGS, 1).put_u16(tw::JUSTIFICATION, 2);
            for at in tw::OFFSETS {
                t.put_u16(at, 20).put_u16(at + 2, 10);
            }
            t.string_id(tw::NAME as u32, "count");
            t.string_id(tw::STRING as u32, "hud_input1");
            t.tag_ref(tw::SHADER as u32, text_flash);
            t
        }],
    );
    let player = set
        .add_tag(FourCC(*b"nhdt"), "invented\\hud\\player", TagPayload::Built(player))
        .unwrap();
    let weapon = nhdt(
        vec![bitmap_widget("ammo", 0, (-64, 0), 0, 0x36, [0.0, 0.0], bitmap, meter, ALWAYS)],
        Vec::new(),
    );
    let weapon_hud = set
        .add_tag(FourCC(*b"nhdt"), "invented\\hud\\blaster", TagPayload::Built(weapon))
        .unwrap();
    let mut weap = Block::zeroed(0x300);
    weap.tag_ref(crate::model::WEAPON_HUD as u32, weapon_hud);
    set.add_tag(FourCC(*b"weap"), "invented\\weapons\\blaster", TagPayload::Built(weap))
        .unwrap();
    let mut bipd = Block::zeroed(0x1b0);
    let mut iface = Block::zeroed(8);
    iface.tag_ref(0, player);
    bipd.block(crate::model::UNIT_HUD_INTERFACES as u32, 1, iface);
    set.add_tag(FourCC(*b"bipd"), "invented\\bipeds\\chief", TagPayload::Built(bipd))
        .unwrap();
    let (bytes, _) = set.build().unwrap();
    (bytes, player, weapon_hud, bitmap)
}

/// The scoreboard's layout pattern, expressed with an invented image and
/// curves. The translation changes with input 2. The image stays half size.
#[test]
fn widget_effects_move_rows_and_scale_their_opaque_cover() {
    use crate::model;
    use crate::render::{self, Art};
    use crate::state::HudState;
    use scenario_edit::MapSource;

    let mut set = TagSet::new(CacheType::Multiplayer, "effects", "invented\\effects");
    for g in [b"bitm", b"shad", b"nhdt"] {
        set.add_group(FourCC(*g), None, None);
    }
    let bitmap = panel().convert().unwrap().install(&mut set, "panel").unwrap();
    let shader = set.add_tag(FourCC(*b"shad"), "plain", TagPayload::Built(Block::zeroed(16))).unwrap();
    let mut image = bitmap_widget("image", 1, (0, 0), 0, 0, [0.0; 2], bitmap, shader, ALWAYS);
    let mut text = Block::zeroed(layout::TEXT_SIZE);
    text.put_u16(tw::ANCHOR, 1).string_id(tw::STRING as u32, "scoreboard_playerscore");
    text.tag_ref(tw::SHADER as u32, shader);

    for (widget, at, flags) in [(&mut image, bw::EFFECTS, 5), (&mut text, tw::EFFECTS, 4)] {
        widget.bytes[bw::INPUTS + 1] = 66;
        let mut effect = Block::zeroed(0x68);
        effect.put_u32(0, flags).string_id(0x54, "hud_input2");
        let mut shift = Block::zeroed(20);
        shift.put_f32(8, 18.0);
        effect.data(0x4c, Block::zeroed(20)).data(0x60, shift);
        if flags & 1 != 0 {
            for field in [0x10, 0x24] {
                let mut scale = Block::zeroed(28);
                scale.put_u32(0, 1).put_f32(4, 0.5);
                effect.data(field, scale);
            }
        }
        widget.block(at as u32, 1, effect);
    }
    let root = nhdt(vec![image], vec![text]);
    let id = set.add_tag(FourCC(*b"nhdt"), "rows", TagPayload::Built(root)).unwrap();
    let source = MapSource { bytes: Some(set.build().unwrap().0.into()), ..MapSource::file("effects.map") };
    let mut map = source.open().unwrap();
    let mut hud = model::read(&mut map, id).unwrap();
    let mut art = Art::new(scenario_edit::scene::resource_files(&source));
    let mut state = HudState::default();
    for (input, y) in [(0.0, 36), (1.0, 54)] {
        state.inputs.insert(66, input);
        let p = render::draw(&mut map, &mut art, None, &[&hud], &state);
        let image = &p.placed[0];
        assert_eq!(image.rect.unwrap().pixels(), [48, y, 80, y + 8], "{:?}", image.notes);
        assert_eq!(image.cover.as_ref().unwrap().count(), 32 * 8);
        assert_eq!(p.placed[1].point, Some([48.0, y as f32]));
        assert_eq!(p.placed[1].text.as_deref(), Some("12"));
    }
    // Invalid addresses leave a visible diagnostic and the unmodified art.
    hud.widgets[0].bytes[bw::EFFECTS + 4..bw::EFFECTS + 8].fill(0xff);
    let p = render::draw(&mut map, &mut art, None, &[&hud], &state);
    assert_eq!(p.placed[0].rect.unwrap().pixels(), [48, 36, 112, 52]);
    assert!(p.placed[0].notes.iter().any(|s| s.contains("effect unavailable")));
}

/// A converted HUD's widgets: a count drawn in a sheet's own digits, one
/// widget a place, and a warning that waits for a low magazine.
#[test]
fn a_converted_hud_counts_in_its_own_digits_and_warns_when_low() {
    use crate::model;
    use crate::render::{self, Art};
    use crate::state::HudState;
    use scenario_edit::MapSource;
    use tags::{hud_digit, weapon_hud};

    let mut set = TagSet::new(CacheType::Multiplayer, "digits", "invented\\digits");
    for g in [b"bitm", b"shad", b"nhdt"] {
        set.add_group(FourCC(*g), None, None);
    }
    // Ten digits of 4 by 16, each starting at a blue of 16 times its own.
    let mut sheet = panel();
    let digit = |d: u16| Sprite {
        image: 0,
        bounds: [f32::from(d) / 16.0, f32::from(d + 1) / 16.0, 0.0, 1.0],
        registration: [0.0, 0.0],
    };
    sheet.sequences = vec![Sequence { name: "digits".into(), first_image: 0, image_count: 1, sprites: (0..10).map(digit).collect() }];
    let bitmap = sheet.convert().unwrap().install(&mut set, "digits").unwrap();
    let shader = set.add_tag(FourCC(*b"shad"), "plain", TagPayload::Built(Block::zeroed(16))).unwrap();
    let place = |x: i16, special: u16| {
        let mut w = bitmap_widget("count", 1, (x, 0), 0, 20, [0.0; 2], bitmap, shader, ALWAYS);
        w.put_u16(bw::SPECIAL, special);
        w
    };
    let mut warning = bitmap_widget("reload", 1, (100, 0), 0, weapon_hud::WARNING, [0.0; 2], bitmap, shader, ALWAYS);
    warning.bytes[bw::INPUTS + 1] = 3;
    let mut limits = Block::zeroed(weapon_hud::WARNING_BYTES);
    limits.put_u16(2, 5);
    let mut effect = Block::zeroed(0x68);
    effect.data(0x38, limits);
    warning.block(bw::EFFECTS as u32, 1, effect);
    let widgets = vec![
        place(8, hud_digit::special(0, false)),
        place(4, hud_digit::special(1, false)),
        place(0, hud_digit::special(2, false)),
        place(40, hud_digit::centred(0, 3)),
        warning,
    ];
    let root = nhdt(widgets, Vec::new());
    let id = set.add_tag(FourCC(*b"nhdt"), "converted", TagPayload::Built(root)).unwrap();
    let source = MapSource { bytes: Some(set.build().unwrap().0.into()), ..MapSource::file("digits.map") };
    let mut map = source.open().unwrap();
    let hud = model::read(&mut map, id).unwrap();
    let mut art = Art::new(scenario_edit::scene::resource_files(&source));
    let mut state = HudState { frags: 12, ..HudState::playing() };
    let p = render::draw(&mut map, &mut art, None, &[&hud], &state);
    let blue = |n: usize| {
        let [x, y, ..] = p.placed[n].rect.unwrap().pixels();
        p.canvas.rgba[((y as u32 * p.canvas.width + x as u32) * 4 + 2) as usize]
    };
    assert_eq!([blue(0), blue(1)], [2 * 16, 16], "12: its ones, then its tens");
    assert_eq!(p.placed.iter().map(|w| w.drawn).collect::<Vec<_>>(), [true, true, false, true, false]);
    let left = |n: usize| p.placed[n].rect.unwrap().x0;
    assert_eq!(left(3) - left(2), 42.0, "two digits, centred: half a cell right of its point");
    state.rounds_loaded = 5;
    let p = render::draw(&mut map, &mut art, None, &[&hud], &state);
    assert!(p.placed[4].drawn, "{:?}", p.placed[4].notes);
}
