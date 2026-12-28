use ab_glyph::{Font, FontRef, Glyph, ScaleFont, point};

pub(super) fn draw(rgba: &mut [u8], (width, height): (u32, u32), text: &str) {
    let Ok(font) = FontRef::try_from_slice(crate::theme::INTER_REGULAR) else { return };
    let scale = (width.min(height) as f32 * 0.052).max(16.0);
    let scaled = font.as_scaled(scale);

    let mut lines = vec![(Vec::new(), 0.0_f32)];
    let space = scaled.h_advance(font.glyph_id(' '));
    let wrap = width as f32 * 0.84;
    for word in text.split_whitespace() {
        let mut glyphs = Vec::new();
        let mut advance = 0.0;
        let mut previous = None;
        for ch in word.chars() {
            let id = font.glyph_id(ch);
            if let Some(prev) = previous {
                advance += scaled.kern(prev, id);
            }
            glyphs.push((id, advance));
            advance += scaled.h_advance(id);
            previous = Some(id);
        }

        let (line, length) = lines.last_mut().expect("started with one line");
        let word_start = if line.is_empty() { 0.0 } else { *length + space };
        if word_start > 0.0 && word_start + advance > wrap {
            lines.push((glyphs, advance));
        } else {
            line.extend(glyphs.into_iter().map(|(id, x)| (id, x + word_start)));
            *length = word_start + advance;
        }
    }

    let line_height = scale * 1.18;
    let bottom = height as f32 * 0.91;
    let top = bottom - line_height * lines.len() as f32;
    let mut outlines = Vec::new();
    for (row, (line, length)) in lines.into_iter().enumerate() {
        let left = (width as f32 - length) * 0.5;
        let base = top + row as f32 * line_height + scaled.ascent();
        outlines.extend(line.into_iter().filter_map(|(id, x)| {
            font.outline_glyph(Glyph { id, scale: scaled.scale(), position: point(left + x, base) })
        }));
    }

    let shadow = (scale / 16.0).ceil() as i32;
    let mut paint = |x: i32, y: i32, value: f32, alpha: f32| {
        if x >= 0 && y >= 0 && x < width as i32 && y < height as i32 {
            let at = (y as usize * width as usize + x as usize) * 4;
            for channel in &mut rgba[at..at + 3] {
                *channel = (f32::from(*channel) * (1.0 - alpha) + value * alpha).round() as u8;
            }
        }
    };
    for outline in &outlines {
        let bounds = outline.px_bounds();
        outline.draw(|x, y, alpha| {
            let x = bounds.min.x as i32 + x as i32;
            let y = bounds.min.y as i32 + y as i32;
            for (dx, dy) in [(-shadow, 0), (shadow, 0), (0, -shadow), (0, shadow)] {
                paint(x + dx, y + dy, 0.0, alpha * 0.9);
            }
        });
    }
    for outline in &outlines {
        let bounds = outline.px_bounds();
        outline.draw(|x, y, alpha| {
            paint(bounds.min.x as i32 + x as i32, bounds.min.y as i32 + y as i32, 255.0, alpha);
        });
    }
}
