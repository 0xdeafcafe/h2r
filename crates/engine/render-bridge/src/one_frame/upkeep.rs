//! Guest-visible frame state shared by the native views.

use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};

const BORROWED: u32 = 0x0047_989c;
const SECONDARY: u32 = 0x0047_98a0;
const SECONDARY_BLOCK: u32 = 0x0047_988c;
const BORROWED_ACTIVE: u32 = 0x0051_0c48;
const DIRECTORY_VTABLE: u32 = 0x0045_76a4;
pub(super) const CACHE_RELEASE: u32 = 0x0012_d520;
pub(super) const VIEW_MODE: u32 = 0x004b_a030;

fn advance(m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    let next = m.u32(super::FRAME_COUNTER)?.wrapping_add(1);
    m.set_u32(super::FRAME_COUNTER, next)
}

pub(super) async fn menu_begin(cx: &Cx, mode: u32) -> Result<(), EntryError> {
    cx.write(|m| {
        advance(m)?;
        if mode == 1 {
            m.set_u32(VIEW_MODE, mode)?;
        }
        Ok::<_, MemFault>(())
    })?;
    crate::display::begin_frame(cx, [mode, 0, 0, 0, 0, 0]).await?;
    Ok(())
}

/// End-of-frame texture selection (0x13cd0 and its commit 0x1cf50).
pub(super) fn finish(m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    use crate::native_targets::{STAGE_COMMITTED, STAGE_REQUESTED};

    m.write(STAGE_REQUESTED, &[0; 16])?;
    m.set_u32(0x0046_7004, u32::MAX)?;
    m.write(STAGE_COMMITTED, &[0; 16])
}

// Both temporary Havok directories use the non-deleting destructor at
// 0x1470f0 with argument zero. The cache owns the secondary one's block.
fn destroy(m: &mut dyn GuestMemory, object: u32) -> Result<(), MemFault> {
    if m.u32(object)? != DIRECTORY_VTABLE {
        panic!("one_frame: unknown Havok directory destructor");
    }
    m.set_u32(object, 0x0045_3760)
}

pub(super) async fn suspend_pool(cx: &Cx) -> Result<bool, EntryError> {
    let borrowed = cx.read(|m| m.u32(BORROWED))?;
    if borrowed == 0 {
        return Ok(false);
    }
    let release = cx.write(|m| {
        destroy(m, borrowed)?;
        m.set_u32(BORROWED, 0)?;
        m.set_u8(BORROWED_ACTIVE, 0)?;
        let secondary = m.u32(SECONDARY)?;
        if secondary == 0 {
            return Ok::<_, MemFault>(None);
        }
        destroy(m, secondary)?;
        m.set_u32(SECONDARY, 0)?;
        Ok(Some(m.u32(SECONDARY_BLOCK)?))
    })?;
    if let Some(block) = release {
        cx.call(GuestCall::new(CACHE_RELEASE).esi(block)).await?;
        cx.write(|m| m.set_u32(SECONDARY_BLOCK, 0))?;
    }
    Ok(true)
}

/// Reconstruct the borrowed directory exactly as 0x146b80 does.
pub(super) fn resume_pool(m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    let base = m.u32(0x0051_0c44)?;
    let padding = base.wrapping_neg() & 15;
    let object = m.u32(0x0047_9888)?.wrapping_add(0x105410);
    m.set_u8(BORROWED_ACTIVE, 1)?;
    if object != 0 {
        let words = [DIRECTORY_VTABLE, 1, 0, 0, 0, u32::MAX, base.wrapping_add(padding),
            (0x452e8 - padding) & 0x0fff_fffc, 0];
        for (i, word) in words.into_iter().enumerate() {
            m.set_u32(object.wrapping_add(4 * i as u32), word)?;
        }
    }
    m.set_u32(BORROWED, object)
}

pub(super) async fn game_begin(cx: &Cx, call: &engine::view_records::RenderViewsCall) -> Result<(), EntryError> {
    let words = cx.write(|m| {
        advance(m)?;
        m.set_u32(0x004b_a04c, call.args[0])?;
        m.set_u32(0x004b_a048, call.args[1])?;
        for at in [0x0048_7b18, 0x004a_eb1c, 0x004a_eb28] {
            m.set_u32(at, 0)?;
        }
        m.write(0x004c_56c0, &[0; 64])?;
        m.set_u32(VIEW_MODE, call.ecx)?;
        let value = m.u32(0x0045_dd78)?;
        m.set_u32(0x004a_eb4c, value)?;
        Ok::<_, MemFault>([call.ecx, 0, m.u32(0x004b_a040)?, m.u32(0x004b_a044)?, 0, 0])
    })?;
    crate::display::begin_frame(cx, words).await?;
    cx.write(|m| m.set_u32(0x0054_d598, u32::MAX))?;
    Ok(())
}
