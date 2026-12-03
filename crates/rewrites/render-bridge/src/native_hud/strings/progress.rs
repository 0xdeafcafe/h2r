//! The blocking cache-copy callback at 0x2233a0. It puts a localized
//! loading label and an integer percentage in the ordinary string draw.

use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};

use super::{Entry, StringCall};

const LANGUAGE: u32 = 0x0047_ff38;
const VIEWPORT: u32 = 0x0048_5a92;

// A rectangle and the NUL-terminated 32-bit units 0x1fa50 passes to
// 0x1f070. The camera is already copied into the view context.
const SCRATCH: u32 = 8 + 64 * 4;

async fn language(cx: &Cx) -> Result<u32, EntryError> {
    let cached = cx.read(|m| m.u32(LANGUAGE))?;
    if cached != u32::MAX {
        return Ok(cached);
    }
    // XGetLanguage (0x33039a) reads XC_LANGUAGE through the kernel.
    let value = cx.entry().esp.wrapping_sub(8);
    let status = cx
        .call(
            GuestCall::new(runtime::kernel::function_token(24))
                .reserve(8)
                .args([7, value + 4, value, 4, 0]),
        )
        .await?
        .eax as i32;
    let setting = if status >= 0 {
        cx.read(|m| m.u32(value))?
    } else {
        0
    };
    // 0x11ca80 maps the dashboard setting into the game's language index.
    let index = match setting {
        2..=8 => setting - 1,
        _ => 0,
    };
    cx.write(|m| m.set_u32(LANGUAGE, index))?;
    Ok(index)
}

fn label(mem: &dyn GuestMemory, language: u32) -> Result<String, MemFault> {
    // The switch at 0x22333f selects a MOV EAX,imm32; its immediate
    // points to the UTF-16 label in this XBE.
    let arm = if (1..=7).contains(&language) {
        mem.u32(0x0022_3378 + 4 * (language - 1))?
    } else {
        0x0022_3370
    };
    mem.utf16(mem.u32(arm + 1)?, 62)
}

pub(super) fn prepare(
    mem: &mut dyn GuestMemory,
    language: u32,
    progress: u32,
    scratch: u32,
) -> Result<Option<StringCall>, MemFault> {
    let mut text = label(mem, language)?;
    let value = mem.f32(progress)? * mem.f32(0x0044_5420)?;
    // CVTTSS2SI returns the integer indefinite for NaN or overflow.
    let percent = if (-2147483648.0..2147483648.0).contains(&value) {
        value as i32
    } else {
        i32::MIN
    };
    let format = mem.utf16(0x0045_74fc, 62)?;
    let mut chars = format.chars();
    while let Some(c) = chars.next() {
        match c {
            '%' => match chars.next() {
                Some('d') => text.push_str(&percent.to_string()),
                Some('%') => text.push('%'),
                _ => return Ok(None),
            },
            c => text.push(c),
        }
    }
    let alpha = mem.f32(mem.u32(0x0046_86cc)?)?.clamp(0.0, 1.0);
    let shadow_alpha = mem.u32(mem.u32(0x0046_86d4)?)?;
    // 0x13ec70 scales white to the XBE's UI white limit.
    let white = mem.u32(0x0045_df00)?;
    mem.set_f32(super::COLOUR, alpha)?;
    mem.set_u32(super::SHADOW, shadow_alpha)?;
    for (i, at) in [0x0045_e514, 0x0045_e510, 0x0045_e50c]
        .into_iter()
        .enumerate()
    {
        let offset = 4 * (i as u32 + 1);
        let shadow = mem.u32(at)?;
        mem.set_u32(super::COLOUR + offset, white)?;
        mem.set_u32(super::SHADOW + offset, shadow)?;
    }
    mem.set_u8(super::SHADOW_ON, 1)?;
    mem.set_u32(super::FONT, 3)?;
    mem.set_u32(super::WRAP, 0)?;
    mem.set_u32(super::LIMIT, u32::MAX)?;
    mem.set_u32(super::JUSTIFY, 2)?;
    mem.set_u16(super::TABS, 0)?;

    let mut rect = [0; 8];
    mem.read(VIEWPORT, &mut rect)?;
    let top = u16::from_le_bytes([rect[0], rect[1]]).wrapping_add(200);
    rect[..2].copy_from_slice(&top.to_le_bytes());
    mem.write(scratch, &rect)?;
    let units = scratch + 8;
    for (i, u) in text.encode_utf16().take(62).chain([0]).enumerate() {
        mem.set_u32(units + 4 * i as u32, u.into())?;
    }
    Ok(Some(StringCall {
        site: 0x0022_34d1,
        clip: 0,
        rect: scratch,
        end: 0,
        leading: 0,
        units,
        scale: 1.0,
        extra: [0; 2],
        keep: 0,
        caller: 0,
    }))
}

pub(crate) async fn draw(cx: &Cx, arg: u32) -> Result<(), EntryError> {
    let language = language(cx).await?;
    cx.write(|m| {
        let call = match prepare(m, language, arg, cx.entry().esp.wrapping_sub(SCRATCH)) {
            Ok(Some(call)) => call,
            Ok(None) => {
                crate::gap::once("cache progress: unsupported percentage format");
                return;
            }
            Err(fault) => {
                crate::gap::once(format_args!(
                    "cache progress: unreadable string draw at {:#x}",
                    fault.addr
                ));
                return;
            }
        };
        let fonts = super::super::host().and_then(|h| h.ui_text(m));
        match super::enter_call(m, |_| Some(call), fonts.as_deref()) {
            Ok(Entry::Draw(run)) => super::super::own_string(m, &run),
            Ok(Entry::Off | Entry::Nothing) => {}
            Err(why) => {
                crate::gap::once(format_args!("cache progress: {why}"));
            }
        }
    });
    Ok(())
}
