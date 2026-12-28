//! The axis-aligned part of the first widget effect (0x22bcaf). Both
//! the canvas and preview overlay use the same translation and scale.
//! Function bytes may be shared with another tag in the map.

use std::io::{Read, Seek};

use anyhow::{Result, bail, ensure};
use map::Map;
use tags::bytes::u32_at;
use tags::effects::function::{Function, MAX_UNKNOWN_LEN};

use crate::layout::{bitmap, text};
use crate::model::{Widget, WidgetKind, string};
use crate::state::HudState;

/// Apply an effect to the anchor point and return the bitmap scale. Keep
/// the original placement and report the reason if we cannot evaluate it.
pub(crate) fn apply<R: Read + Seek>(
    map: &mut Map<R>,
    w: &Widget,
    state: &HudState,
    point: &mut [f32; 2],
    notes: &mut Vec<String>,
) -> [f32; 2] {
    if w.effects() == 0 {
        return [1.0; 2];
    }
    match transform(map, w, state) {
        Ok((shift, scale)) => {
            point[0] += shift[0];
            point[1] += shift[1];
            scale
        }
        Err(e) => {
            notes.push(format!("Widget effect unavailable in preview ({e})"));
            [1.0; 2]
        }
    }
}

fn transform<R: Read + Seek>(
    map: &mut Map<R>,
    w: &Widget,
    state: &HudState,
) -> Result<([f32; 2], [f32; 2])> {
    let at = match w.key.kind {
        WidgetKind::Bitmap => bitmap::EFFECTS,
        WidgetKind::Text => text::EFFECTS,
    };
    let file = map.file_offset(u32_at(&w.bytes, at + 4), 0x68)?;
    let effect = map.read_file_range(file, 0x68)?;
    let flags = effect[0];
    ensure!(flags & 2 == 0, "rotated basis");
    let mut curve = |name: usize, field: usize| -> Result<f32> {
        let size = u32_at(&effect, field);
        ensure!(
            size as usize <= MAX_UNKNOWN_LEN,
            "invalid curve size {size}"
        );
        let file = map.file_offset(u32_at(&effect, field + 4), size)?;
        let f = Function::parse(&map.read_file_range(file, u64::from(size))?)?;
        let id = u32_at(&effect, name);
        // 0x22ace7 uses 1.0 for an unnamed input. Named widget inputs
        // select the corresponding byte in this widget, not a global slot.
        let input = if id == 0 {
            1.0
        } else {
            let name = string(map, id);
            match name.as_deref() {
                Some("hud_input1") => state.values(w.inputs())[0],
                Some("hud_input2") => state.values(w.inputs())[1],
                Some("hud_input3") => state.values(w.inputs())[2],
                Some("hud_input4") => state.values(w.inputs())[3],
                _ => bail!("unsupported input {id:#x}"),
            }
        };
        let v = f.evaluate(input, 1.0);
        let [lo, hi] = f.range;
        let value = if f.is_raw_output() { v } else { lo + (hi - lo) * v };
        ensure!(value.is_finite(), "invalid curve result");
        Ok(value)
    };
    let shift = if flags & 4 != 0 {
        [curve(0x40, 0x4c)?, curve(0x54, 0x60)?]
    } else {
        [0.0; 2]
    };
    let scale = if flags & 1 != 0 {
        ensure!(w.key.kind == WidgetKind::Bitmap, "scaled text");
        let scale = [curve(4, 0x10)?, curve(0x18, 0x24)?];
        ensure!(scale.iter().all(|v| *v >= 0.0), "reflected basis");
        scale
    } else {
        [1.0; 2]
    };
    Ok((shift, scale))
}

/// The low thresholds a converted Halo 1 warning carries where its effect
/// has no rotation (`tags::weapon_hud`): reserve, loaded, heat, battery.
pub(crate) fn warning_lows<R: Read + Seek>(map: &mut Map<R>, w: &Widget) -> Result<[i16; 4]> {
    ensure!(w.effects() != 0, "it has no thresholds");
    let file = map.file_offset(u32_at(&w.bytes, bitmap::EFFECTS + 4), 0x68)?;
    let effect = map.read_file_range(file, 0x68)?;
    let size = u32_at(&effect, 0x38);
    ensure!(size as usize == tags::weapon_hud::WARNING_BYTES, "its thresholds are {size} bytes");
    let file = map.file_offset(u32_at(&effect, 0x3c), size)?;
    let bytes = map.read_file_range(file, u64::from(size))?;
    Ok(std::array::from_fn(|n| i16::from_le_bytes([bytes[n * 2], bytes[n * 2 + 1]])))
}
