//! Package button aliases. Allocate once, in package and button order, so
//! every font and both text paths use the same code point for a picture.
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use content::controls::ButtonSet;
use font::icons::{Icon, PICTURE_UNITS, picture, picture_replacement};
use font::patch::Replacement;

use super::{Available, BUTTON_UNITS, IconChoice, KeyLabels, alias_bit, shown_unit};

pub(super) struct Package {
    sets: Arc<Vec<ButtonSet>>,
    rows: Vec<[u16; BUTTON_UNITS.len()]>,
    pictures: Vec<Picture>,
}

struct Picture {
    set: usize,
    button: usize,
    available: AtomicBool,
    // Many fonts share a cell height. Keep the small glyphs, not the
    // decoded source sheets, which can be a megabyte each.
    glyphs: Mutex<HashMap<u16, Option<Icon>>>,
}

fn draw(bytes: &[u8], height: u16) -> Option<Icon> {
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes)).read_info().ok()?;
    let info = reader.info();
    if info.width.max(info.height) > 512 || info.color_type != png::ColorType::Rgba
        || info.bit_depth != png::BitDepth::Eight
    {
        return None;
    }
    let mut rgba = vec![0; reader.output_buffer_size()?];
    let frame = reader.next_frame(&mut rgba).ok()?;
    picture(&rgba[..frame.buffer_size()], frame.width, frame.height, height)
}

impl Package {
    pub(super) fn new(sets: Arc<Vec<ButtonSet>>, keys: &KeyLabels) -> Self {
        let mut pictures = Vec::new();
        let mut units = HashMap::new();
        let mut slots = PICTURE_UNITS;
        let mut rows = Vec::with_capacity(sets.len());
        let mut excess = 0;
        for (i, set) in sets.iter().enumerate() {
            if set.device.is_empty() {
                rows.push(BUTTON_UNITS.map(|(unit, _)| unit));
                continue;
            }
            rows.push(std::array::from_fn(|b| {
                let retail = BUTTON_UNITS[b].0;
                if let Some(bytes) = &set.pictures[b] {
                    // A copy of the same tile can reuse its alias. Different
                    // controls may have different baselines, even in one font.
                    return *units.entry((b, bytes.as_slice())).or_insert_with(|| {
                        let Some(unit) = slots.next() else {
                            excess += 1;
                            return retail;
                        };
                        pictures.push(Picture {
                            set: i,
                            button: b,
                            available: AtomicBool::new(true),
                            glyphs: Mutex::default(),
                        });
                        unit
                    });
                }
                match set.copied[b].as_deref().and_then(|s| s.parse().ok()) {
                    Some(IconChoice::Set(source)) => shown_unit(source, retail, keys),
                    _ => retail,
                }
            }));
        }
        if excess != 0 {
            eprintln!(
                "There is room for {} button pictures. {excess} more use the Xbox pictures. Disable a set or reuse pictures.",
                PICTURE_UNITS.len()
            );
        }
        Self { sets, rows, pictures }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// None means no matching controller. A missing tile on a matching
    /// controller always means Xbox, even on a recognised PlayStation pad.
    pub(super) fn shown(&self, set: usize, button: usize, available: &Available) -> Option<u16> {
        let unit = *self.rows.get(set)?.get(button)?;
        let ready = if PICTURE_UNITS.contains(&unit) {
            self.pictures[usize::from(unit - PICTURE_UNITS.start)].available.load(Ordering::Relaxed)
        } else {
            alias_bit(unit).is_none_or(|bit| available.has(bit))
        };
        Some(if ready { unit } else { BUTTON_UNITS[button].0 })
    }

    pub(super) fn append(&self, font: &font::Font<'_>, out: &mut Vec<Replacement>) {
        for (unit, pic) in PICTURE_UNITS.zip(&self.pictures) {
            if !pic.available.load(Ordering::Relaxed) {
                continue;
            }
            let set = &self.sets[pic.set];
            let replacement = picture_replacement(font, pic.button, unit, |h| {
                let mut glyphs = pic.glyphs.lock().unwrap_or_else(|e| e.into_inner());
                glyphs.entry(h).or_insert_with(|| draw(set.pictures[pic.button].as_ref()?, h)).clone()
            });
            if let Some(r) = replacement {
                out.push(r);
            } else if pic.available.swap(false, Ordering::Relaxed) {
                eprintln!(
                    "A font cannot show {} {:?}. Using the Xbox picture. Check the picture and whether the font uses U+{unit:04X}.",
                    set.name, BUTTON_UNITS[pic.button].1
                );
            }
        }
    }

    pub(super) fn disable(&self) {
        for pic in &self.pictures {
            pic.available.store(false, Ordering::Relaxed);
        }
    }
}
