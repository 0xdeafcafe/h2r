//! The words on screen, for a key's label to keep off. They are read from
//! what the frame has drawn, so a word counts whoever drew it.

use dear_imgui_rs::sys;

use super::Part;

/// The corners of every letter the frame's windows have drawn so far, and
/// of every picture that is a letter of a font.
pub(super) fn letters() -> Vec<Part> {
    let mut out = Vec::new();
    // SAFETY: reads the UI thread's context after every window of the frame
    // has ended and before it is rendered: the windows and their draw lists
    // are live, and each command's indices lie in its list.
    unsafe {
        let ctx = sys::igGetCurrentContext();
        if ctx.is_null() {
            return out;
        }
        let windows = &(*ctx).Windows;
        for i in 0..windows.Size.max(0) as usize {
            let Some(w) = (*windows.Data.add(i)).as_ref() else { continue };
            let Some(list) = w.DrawList.as_ref().filter(|_| w.Active && !w.Hidden) else { continue };
            if list.IdxBuffer.Size > 0 && list.VtxBuffer.Size > 0 {
                of(list, &mut out);
            }
        }
    }
    out
}

/// # Safety
/// `list` is a live draw list with corners and indices in it.
unsafe fn of(list: &sys::ImDrawList, out: &mut Vec<Part>) {
    // SAFETY: the caller's.
    let (indices, corners) = unsafe {
        (
            std::slice::from_raw_parts(list.IdxBuffer.Data, list.IdxBuffer.Size as usize),
            std::slice::from_raw_parts(list.VtxBuffer.Data, list.VtxBuffer.Size as usize),
        )
    };
    for j in 0..list.CmdBuffer.Size.max(0) as usize {
        // SAFETY: as above.
        let cmd = unsafe { &*list.CmdBuffer.Data.add(j) };
        // A font's letters are in ImGui's own picture. One from a file or
        // the disc has only an id.
        if cmd.TexRef._TexData.is_null() || cmd.UserCallback.is_some() {
            continue;
        }
        let from = cmd.IdxOffset as usize;
        let mut indices = indices.get(from..from + cmd.ElemCount as usize).unwrap_or_default();
        let corners = corners.get(cmd.VtxOffset as usize..).unwrap_or_default();
        let clip = ([cmd.ClipRect.x, cmd.ClipRect.y], [cmd.ClipRect.z, cmd.ClipRect.w]);
        while let [a, b, c, d, e, f, ..] = indices {
            let at = *a as usize;
            let square = a == d && c == e && *b as usize == at + 1 && *c as usize == at + 2 && *f as usize == at + 3;
            indices = &indices[(if square { 6 } else { 3 })..];
            if square && let Some(four) = corners.get(at..at + 4) {
                out.extend(letter(four).and_then(|part| within(part, clip)));
            }
        }
    }
}

/// The corners of a square with a piece of the picture on it. A plain fill
/// has one point of it.
fn letter(four: &[sys::ImDrawVert]) -> Option<Part> {
    let [a, _, b, _] = four else { return None };
    let drawn = a.uv.x != b.uv.x && a.uv.y != b.uv.y && a.col >> 24 != 0;
    drawn.then_some(([a.pos.x, a.pos.y], [b.pos.x, b.pos.y]))
}

fn within((a, b): Part, (min, max): Part) -> Option<Part> {
    let part = ([a[0].max(min[0]), a[1].max(min[1])], [b[0].min(max[0]), b[1].min(max[1])]);
    (part.0[0] < part.1[0] && part.0[1] < part.1[1]).then_some(part)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn four(uv: f32) -> [sys::ImDrawVert; 4] {
        [(1.0, 5.0, 0.0, 0.0), (9.0, 5.0, uv, 0.0), (9.0, 19.0, uv, uv), (1.0, 19.0, 0.0, uv)].map(|(x, y, u, v)| sys::ImDrawVert {
            pos: sys::ImVec2_c { x, y },
            uv: sys::ImVec2_c { x: u, y: v },
            col: 0xffff_ffff,
        })
    }

    #[test]
    fn a_letter_is_told_from_a_fill() {
        assert_eq!(letter(&four(0.1)), Some(([1.0, 5.0], [9.0, 19.0])));
        assert_eq!(letter(&four(0.0)), None);
    }

    #[test]
    fn a_letter_scrolled_out_of_its_pane_is_not_there() {
        let part = ([1.0, 5.0], [9.0, 19.0]);
        assert_eq!(within(part, ([0.0, 10.0], [100.0, 100.0])), Some(([1.0, 10.0], [9.0, 19.0])));
        assert_eq!(within(part, ([0.0, 20.0], [100.0, 100.0])), None);
    }
}
