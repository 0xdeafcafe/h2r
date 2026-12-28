//! Square fills from ImGui's own widgets, which bypass the kit painter.

use super::{BoxPaint, Colour, FRAME, Rect, intersection, owner, rect};
use crate::theme::Paint;
use dear_imgui_rs::sys;

struct Quad {
    rect: Rect,
    fill: Colour,
    fill_end: Option<Colour>,
    gradient: Option<&'static str>,
}

fn quad(vertices: &[sys::ImDrawVert]) -> Option<Quad> {
    let &[tl, tr, br, bl] = vertices else {
        return None;
    };
    if tr.uv != tl.uv
        || br.uv != tl.uv
        || bl.uv != tl.uv
        || tl.pos.x != bl.pos.x
        || tr.pos.x != br.pos.x
        || tl.pos.y != tr.pos.y
        || bl.pos.y != br.pos.y
    {
        return None;
    }
    let (end, gradient) = if tl.col == tr.col && br.col == bl.col {
        (br.col, "down")
    } else if tl.col == bl.col && tr.col == br.col {
        (tr.col, "across")
    } else {
        return None;
    };
    let fill = tl.col.to_le_bytes();
    let fill_end = end.to_le_bytes();
    if fill[3] == 0 && fill_end[3] == 0 {
        return None;
    }
    Some(Quad {
        rect: [tl.pos.x, tl.pos.y, br.pos.x, br.pos.y],
        fill,
        fill_end: (end != tl.col).then_some(fill_end),
        gradient: (end != tl.col).then_some(gradient),
    })
}

/// Read the merged lists before the context starts its next frame. Texture
/// quads and glyphs have areas in their UVs. ImGui's square fills sample a
/// single white atlas texel, including both ends of a colour gradient.
pub(crate) fn rendered_boxes(ctx: &dear_imgui_rs::Context) {
    FRAME.with_borrow_mut(|frame| {
        let Some(frame) = frame else { return };
        // SAFETY: the capture still owns this context, and Render has
        // finished. These lists remain live until its next NewFrame.
        unsafe {
            assert_eq!(sys::igGetCurrentContext(), ctx.as_raw());
            let Some(data) = sys::igGetDrawData().as_ref() else {
                return;
            };
            let atlas = (*sys::igGetIO_Nil()).Fonts;
            let atlases = &(*atlas).TexList;
            let bounds = rect([0.0; 2], frame.size);
            for i in 0..data.CmdLists.Size {
                let raw_list = *data.CmdLists.Data.add(i as usize);
                let list = &*raw_list;
                if list.IdxBuffer.Size == 0 || list.VtxBuffer.Size == 0 {
                    continue;
                }
                let group = owner(&Paint(raw_list));
                let indices =
                    std::slice::from_raw_parts(list.IdxBuffer.Data, list.IdxBuffer.Size as usize);
                let vertices =
                    std::slice::from_raw_parts(list.VtxBuffer.Data, list.VtxBuffer.Size as usize);
                for j in 0..list.CmdBuffer.Size {
                    let cmd = &*list.CmdBuffer.Data.add(j as usize);
                    let atlas_texture = cmd.TexRef._TexData;
                    if atlas_texture.is_null()
                        || cmd.UserCallback.is_some()
                        || !(0..atlases.Size)
                            .any(|k| *atlases.Data.add(k as usize) == atlas_texture)
                    {
                        continue;
                    }
                    let clip = cmd.ClipRect;
                    let Some(clip) = intersection(bounds, [clip.x, clip.y, clip.z, clip.w]) else {
                        continue;
                    };
                    let start = cmd.IdxOffset as usize;
                    let mut indices = &indices[start..start + cmd.ElemCount as usize];
                    let vertices = &vertices[cmd.VtxOffset as usize..];
                    while let [a, b, c, d, e, f, ..] = indices {
                        let at = *a as usize;
                        if a != d
                            || c != e
                            || *b as usize != at + 1
                            || *c as usize != at + 2
                            || *f as usize != at + 3
                        {
                            indices = &indices[3..];
                            continue;
                        }
                        indices = &indices[6..];
                        let Some(quad) = quad(&vertices[at..at + 4]) else {
                            continue;
                        };
                        let Some(rect) = intersection(quad.rect, clip) else {
                            continue;
                        };
                        if frame.boxes.iter().any(|b| recorded(b, &group, rect, &quad)) {
                            continue;
                        }
                        frame.boxes.push(BoxPaint {
                            rect,
                            role: "box",
                            group: group.clone(),
                            fill: Some(quad.fill),
                            line: None,
                            fill_end: quad.fill_end,
                            gradient: quad.gradient,
                        });
                    }
                }
            }
        }
    });
}

fn recorded(paint: &BoxPaint, group: &str, rect: Rect, quad: &Quad) -> bool {
    paint.group == group
        && ((paint.rect == rect && paint.fill == Some(quad.fill) && paint.fill_end == quad.fill_end)
        // The kit reports the four thin strips as one outline.
        || (paint.line == Some(quad.fill) && quad.fill_end.is_none()
            && (rect[2] - rect[0] <= 1.0 || rect[3] - rect[1] <= 1.0)
            && paint.rect[0] <= rect[0] && paint.rect[1] <= rect[1]
            && paint.rect[2] >= rect[2] && paint.rect[3] >= rect[3]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paint_probe_distinguishes_a_solid_atlas_fill_from_glyphs() {
        let mut vertices =
            [(1.0, 5.0), (9.0, 5.0), (9.0, 19.0), (1.0, 19.0)].map(|(x, y)| sys::ImDrawVert {
                pos: sys::ImVec2_c { x, y },
                uv: sys::ImVec2_c { x: 0.1, y: 0.1 },
                col: 0xff443322,
            });
        vertices[2].col = 0xff998877;
        vertices[3].col = 0xff998877;
        let found = quad(&vertices).unwrap();
        assert_eq!(found.rect, [1.0, 5.0, 9.0, 19.0]);
        assert_eq!(found.fill, [0x22, 0x33, 0x44, 0xff]);
        assert_eq!(found.fill_end, Some([0x77, 0x88, 0x99, 0xff]));
        assert_eq!(found.gradient, Some("down"));
        vertices[1].uv.x = 0.2;
        assert!(quad(&vertices).is_none());
    }
}
