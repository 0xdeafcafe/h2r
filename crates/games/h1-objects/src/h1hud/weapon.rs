//! Build the weapon interface from the native nhdt definition.
use h1_contract::hud::{RETICLE_LEFT, RETICLE_RIGHT};
use map::{FourCC, build::Block};
use tags::defs::{self, Defs, Record, StructDef, Val};
use tags::weapon_hud as input;

use super::{
    Anchor, TextWidget, WeaponEntry, WeaponEntryKind, Widget, crosshair_type, weapon_word_c,
};
use crate::{Error, Result};

// The unit's two occupied hands set HUD +0x31 (0xcb49a, 0x139a0d),
// word A bit 5. Show on that alone: the gate ORs the four show words.
const DUAL: u8 = 0x20;
const PANEL_STEP: i16 = 48;
const WARNING_STEP: i16 = 24;
pub(crate) const PICTURE_BITMAP_PATH: &str = "ui\\hud\\h1_weapon_picture";

/// One transparent image for workspace composition, separate from the ammo sheet.
pub(crate) fn picture_bitmap() -> h1_assets::bitmaps::Result<crate::Converted> {
    use h1_map::bitmap::{Bitmap, IMAGE_LEN, Image, ImageKind, PixelFormat, Sequence};

    let (width, height) = (34, 12);
    let image = Image {
        width,
        height,
        depth: 1,
        kind: ImageKind::D2,
        format: PixelFormat::A8R8G8B8,
        flags: 0,
        registration: [0; 2],
        mip_count: 0,
        pixel_offset: 0,
        pixel_size: 0,
        raw: [0; IMAGE_LEN],
    };
    let bitmap = Bitmap {
        kind: 0,
        encoding: 4,
        usage: 0,
        flags: 0,
        detail_fade: 0.0,
        sharpen: 0.0,
        bump_height: 0.0,
        sprite_budget: [0; 2],
        color_plate: [0; 2],
        blur: 0.0,
        alpha_bias: 0.0,
        mipmap_count: 0,
        sprite_usage: 0,
        sprite_spacing: 0,
        sequences: vec![Sequence {
            name: "weapon_picture".into(),
            first_image: 0,
            image_count: 1,
            sprites: Vec::new(),
        }],
        images: vec![image],
    };
    let pixels = usize::from(width) * usize::from(height) * 4;
    h1_assets::bitmaps::convert::convert_with(&bitmap, |_| Ok(vec![0; pixels])).map(|(tag, _)| tag)
}

fn dual_state(mut state: [u8; 20], hand: u16) -> [u8; 20] {
    state[..8].fill(0);
    state[0] = DUAL;
    state[12] = ((weapon_word_c::PRIMARY | weapon_word_c::OFF_HAND | weapon_word_c::BACKPACK)
        & !hand) as u8;
    state
}

// Seated widgets show on ANY_PASS, dormant widgets have no show words.
// Neither gets a second panel. Range and elevation belong to the scope.
fn personal(state: &[u8; 20], selector: u8) -> bool {
    state[0] & super::ANY_PASS as u8 == 0
        && state[..8] != [0; 8]
        && !matches!(selector, input::RANGE | input::ELEVATION)
}

fn second_row(anchor: Anchor, y: i16, step: i16) -> i16 {
    if matches!(anchor, Anchor::BottomLeft | Anchor::BottomRight) {
        y.saturating_sub(step)
    } else {
        y.saturating_add(step)
    }
}

pub(crate) struct Interface {
    def: &'static StructDef,
    bitmaps: Vec<Record>,
    texts: Vec<Record>,
}

fn set(record: &mut Record, name: &str, value: Val) -> Result<()> {
    record
        .set(name, value)
        .map_err(|e| Error::Invalid(e.to_string()))
}

fn header(
    def: &StructDef,
    name: &str,
    inputs: [u8; 4],
    state: [u8; 20],
    screen: u8,
) -> Result<Record> {
    if screen > 2 {
        return Err(Error::Invalid(format!("weapon HUD screen type {screen}")));
    }
    let mut r = defs::default_record(def);
    set(&mut r, "name", Val::text(name))?;
    for (i, value) in inputs.into_iter().enumerate() {
        set(&mut r, &format!("input_{}", i + 1), Val::Int(value.into()))?;
    }
    for (i, field) in [
        "show_when_a",
        "show_when_b",
        "show_when_c",
        "show_when_d",
        "hide_when_a",
        "hide_when_b",
        "hide_when_c",
        "hide_when_d",
    ]
    .into_iter()
    .enumerate()
    {
        let word = u16::from_le_bytes([state[2 * i], state[2 * i + 1]]);
        let value = if i % 4 == 0 {
            Val::Flags(word.into())
        } else {
            Val::Int(word.into())
        };
        set(&mut r, field, value)?;
    }
    for (i, field) in ["threshold_battery", "threshold_loaded", "threshold_reserve"]
        .into_iter()
        .enumerate()
    {
        set(&mut r, field, Val::Int(state[16 + i].into()))?;
    }
    set(
        &mut r,
        "h1_screen",
        Val::Int((input::SCREEN + screen).into()),
    )?;
    Ok(r)
}

fn offset(record: &mut Record, mode: &str, (x, y): (i16, i16)) -> Result<()> {
    set(
        record,
        &format!("offset_{mode}"),
        Val::List(vec![Val::Int(x.into()), Val::Int(y.into())]),
    )
}

impl Interface {
    pub(crate) fn new() -> Self {
        Self {
            def: Defs::builtin()
                .group(FourCC(*b"nhdt"))
                .expect("nhdt definition"),
            bitmaps: Vec::new(),
            texts: Vec::new(),
        }
    }

    /// Reserve a picture below the ammo readout, even for an empty source
    /// interface. Use the same pass and second-row spacing as the ammo panel.
    pub(crate) fn picture(&mut self, bitmap: map::TagId, shader: map::TagId) -> Result<()> {
        let entry = WeaponEntry {
            wphi: h1_map::TagId::NONE,
            kind: WeaponEntryKind::Static(super::WeaponState::TotalAmmo),
            thresholds: [0; 4],
            flash: [0; 24],
            split_flags: 0,
            frame_period: 0,
            screen: 0,
            hidden: false,
            anchor: Anchor::TopRight,
            offset: (4, 30),
            scale: [1.0; 2],
            bitmap: None,
            sequence: 0,
            colour: u32::MAX,
        };
        let mut widget = super::weapon_widget(&entry, Some(bitmap), shader, shader)
            .map_err(|why| Error::Invalid(format!("weapon picture: {why:?}")))?;
        widget.name = super::WEAPON_PICTURE_WIDGET.into();
        self.bitmap(&entry, widget)
    }

    pub(crate) fn bitmap(&mut self, e: &WeaponEntry, mut w: Widget) -> Result<()> {
        if !personal(&w.state, w.inputs[0]) {
            return self.bitmap_row(e, &w);
        }
        let step = match e.kind {
            WeaponEntryKind::Crosshair(crosshair_type::AIM, flags)
                if flags & super::OVERLAY_WHEN_ZOOMED == 0 =>
            {
                // Keep the complete sprite when single wielding. In dual
                // mode the runtime crops each hand's selected frame. Its
                // inner edge stays on the same aim point at every scale.
                let state = w.state;
                w.state[8] |= DUAL;
                self.bitmap_row(e, &w)?;
                for (hand, special, x) in [
                    (weapon_word_c::PRIMARY, RETICLE_RIGHT, 0.0),
                    (weapon_word_c::OFF_HAND, RETICLE_LEFT, 1.0),
                ] {
                    w.state = dual_state(state, hand);
                    w.special = special;
                    w.registration[0] = x;
                    self.bitmap_row(e, &w)?;
                }
                return Ok(());
            }
            WeaponEntryKind::Crosshair(..)
            | WeaponEntryKind::Warning(crosshair_type::NO_GRENADES, ..) => {
                return self.bitmap_row(e, &w);
            }
            WeaponEntryKind::Warning(..) => WARNING_STEP,
            _ => PANEL_STEP,
        };
        self.bitmap_row(e, &w)?;
        w.state = dual_state(w.state, weapon_word_c::OFF_HAND);
        w.offset.1 = second_row(w.anchor, w.offset.1, step);
        self.bitmap_row(e, &w)
    }

    fn bitmap_row(&mut self, e: &WeaponEntry, w: &Widget) -> Result<()> {
        let def = self
            .def
            .child("bitmap_widgets")
            .expect("nhdt bitmap widgets");
        let mut r = header(def, &w.name, w.inputs, w.state, e.screen)?;
        set(&mut r, "anchor", Val::Enum(w.anchor as u32))?;
        set(&mut r, "flags", Val::Flags(w.flags.into()))?;
        set(&mut r, "shader", Val::tag(FourCC(*b"shad"), w.shader))?;
        set(&mut r, "bitmap", Val::tag(FourCC(*b"bitm"), w.bitmap))?;
        let crosshair = matches!(
            e.kind,
            WeaponEntryKind::Crosshair(..) | WeaponEntryKind::Warning(..)
        );
        let half_size = crosshair && e.split_flags & 2 == 0;
        set(&mut r, "h1_half_size", Val::Int(i64::from(half_size)))?;
        set(&mut r, "h1_frame_period", Val::Int(e.frame_period.into()))?;
        // A digit's place or a dual reticle's half.
        set(&mut r, "special", Val::Int(w.special.into()))?;
        for mode in ["full", "half", "quarter"] {
            set(
                &mut r,
                &format!("sequence_{mode}"),
                Val::Int(w.sequence.into()),
            )?;
            offset(&mut r, mode, w.offset)?;
            set(
                &mut r,
                &format!("registration_{mode}"),
                Val::List(w.registration.map(Val::Float).into()),
            )?;
        }
        let warning = matches!(e.kind, WeaponEntryKind::Warning(..));
        if !super::unscaled(e.scale) || crosshair {
            let mut effect = defs::default_record(def.child("effects").expect("bitmap effects"));
            if !super::unscaled(e.scale) {
                // 0x22be12..0x22beaa scales each basis vector separately.
                set(&mut effect, "scale_flags", Val::Flags(1))?;
                for (field, scale) in ["horizontal_scale_function", "vertical_scale_function"].into_iter().zip(e.scale) {
                    set(
                        &mut effect,
                        field,
                        Val::Data(crate::particles::constant_data(scale, None)),
                    )?;
                }
            }
            if warning {
                let mut profile = Vec::with_capacity(input::WARNING_BYTES);
                for threshold in e.thresholds {
                    profile.extend(threshold.to_le_bytes());
                }
                profile.extend(e.flash);
                set(&mut effect, "rotation_function", Val::Data(profile))?;
            }
            if let WeaponEntryKind::Crosshair(kind, flags) = e.kind {
                let mut profile = vec![kind as u8, flags as u8];
                profile.extend(e.flash);
                set(&mut effect, "horizontal_offset_function", Val::Data(profile))?;
            }
            set(&mut r, "effects", Val::Block(vec![effect]))?;
        }
        self.bitmaps.push(r);
        Ok(())
    }

    pub(crate) fn text(&mut self, e: &WeaponEntry, mut w: TextWidget) -> Result<()> {
        self.text_row(e, &w)?;
        if personal(&w.state, w.inputs[0]) {
            w.state = dual_state(w.state, weapon_word_c::OFF_HAND);
            w.offset.1 = second_row(w.anchor, w.offset.1, PANEL_STEP);
            self.text_row(e, &w)?;
        }
        Ok(())
    }

    fn text_row(&mut self, e: &WeaponEntry, w: &TextWidget) -> Result<()> {
        let def = self.def.child("text_widgets").expect("nhdt text widgets");
        let mut r = header(def, &w.name, w.inputs, w.state, e.screen)?;
        set(&mut r, "anchor", Val::Enum(w.anchor as u32))?;
        set(&mut r, "flags", Val::Flags(w.flags.into()))?;
        set(&mut r, "shader", Val::tag(FourCC(*b"shad"), w.shader))?;
        set(&mut r, "text", Val::text(w.string))?;
        set(&mut r, "justification", Val::Enum(w.justification.into()))?;
        for mode in ["full", "half", "quarter"] {
            set(
                &mut r,
                &format!("font_{mode}"),
                Val::Int(super::TEXT_FONT.into()),
            )?;
            offset(&mut r, mode, w.offset)?;
        }
        self.texts.push(r);
        Ok(())
    }

    pub(crate) fn build(self) -> Result<Block> {
        let mut r = defs::default_record(self.def);
        let mut parent = FourCC(*b"nhdt").as_u32().to_le_bytes().to_vec();
        parent.extend(u32::MAX.to_le_bytes());
        set(&mut r, "parent_hud", Val::Bytes(parent))?;
        set(&mut r, "bitmap_widgets", Val::Block(self.bitmaps))?;
        set(&mut r, "text_widgets", Val::Block(self.texts))?;
        defs::to_built(self.def, &r, &mut |_| None).map_err(|e| Error::Invalid(e.to_string()))
    }
}
