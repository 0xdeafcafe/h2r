use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use font8x8::UnicodeFonts;
use image::{Rgba, RgbaImage, imageops};
use serde::Serialize;

use super::Record;

const GAP: u32 = 12;
const LABEL: u32 = 24;
const TILE: [u32; 2] = [360, 225];
const ROWS_PER_SHEET: usize = 6;
const PAPER: Rgba<u8> = Rgba([30, 30, 30, 255]);
const LETTERS: Rgba<u8> = Rgba([235, 235, 235, 255]);

#[derive(Serialize)]
pub(super) struct Sheet<'a> {
    area: &'a str,
    theme: &'a str,
    file: PathBuf,
    steps: Vec<&'a str>,
}

/// Draw one reference comparison per photograph, then lay the areas out in
/// manifest order. A bad or absent drawing cannot hide a valid capture.
pub(super) fn finish<'a>(
    out: &Path,
    drawings: Option<&Path>,
    records: &mut [Record<'a>],
) -> (Vec<Sheet<'a>>, Vec<String>) {
    if let Some(drawings) = drawings {
        for record in &mut *records {
            match drawing_for(drawings, record) {
                Some(drawing) => {
                    let result = compare(out, record, &drawing);
                    record.drawing = Some(drawing);
                    match result {
                        Ok(comparison) => record.comparison = comparison,
                        Err(err) => record.error("drawing", format_args!("{err:#}")),
                    }
                }
                None => record.notes.push(
                    serde_json::json!({"phase": "drawing", "message": "no matching drawing"}),
                ),
            }
        }
    }

    let mut groups = BTreeMap::<_, Vec<_>>::new();
    for record in &*records {
        groups
            .entry((record.area, record.theme))
            .or_default()
            .push(record);
    }
    let columns = if drawings.is_some() { 2 } else { 3 };
    let cell_width = if drawings.is_some() {
        TILE[0] * 2 + GAP
    } else {
        TILE[0]
    };
    let cell_height = TILE[1] + LABEL;
    let mut sheets = Vec::new();
    let mut errors = Vec::new();
    for ((area, theme), rows) in groups {
        for (page, rows) in rows.chunks(columns * ROWS_PER_SHEET).enumerate() {
            let path = PathBuf::from(format!("sheet-{area}-{theme}-{}.png", page + 1));
            let mut canvas = paper(
                columns as u32 * (cell_width + GAP) + GAP,
                rows.len().div_ceil(columns) as u32 * (cell_height + GAP) + LABEL + GAP,
            );
            text(
                &mut canvas,
                GAP,
                GAP,
                &format!("{area} / {theme} / {}", page + 1),
                2,
            );
            for (i, row) in rows.iter().enumerate() {
                let x = GAP + (i % columns) as u32 * (cell_width + GAP);
                let y = GAP + LABEL + (i / columns) as u32 * (cell_height + GAP);
                text(&mut canvas, x, y, row.id, 1);
                let y = y + LABEL;
                if let Some(file) = &row.file
                    && let Err(error) = fit(&mut canvas, &out.join(file), x, y, TILE)
                {
                    errors.push(format!("{} {}: {error:#}", row.id, row.theme));
                    text(&mut canvas, x + GAP, y + GAP, "Unreadable capture", 1);
                } else if row.file.is_none() {
                    text(&mut canvas, x + GAP, y + GAP, "Capture failed", 1);
                }
                if let Some(drawing) = &row.drawing
                    && let Err(error) = fit(&mut canvas, drawing, x + TILE[0] + GAP, y, TILE)
                {
                    errors.push(format!("{} {} drawing: {error:#}", row.id, row.theme));
                }
            }
            match canvas.save(out.join(&path)) {
                Ok(()) => sheets.push(Sheet {
                    area,
                    theme,
                    file: path,
                    steps: rows.iter().map(|row| row.id).collect(),
                }),
                Err(error) => errors.push(format!("{}: {error}", path.display())),
            }
        }
    }
    (sheets, errors)
}

fn drawing_for(dir: &Path, record: &Record<'_>) -> Option<PathBuf> {
    let folders = [dir.join(record.area), dir.to_path_buf()];
    // A drawing of this state wins over a general one for the page.
    for id in [record.drawing_stem, Some(record.id), record.page.as_deref()]
        .into_iter()
        .flatten()
    {
        let id = id.replace(':', "-");
        for name in [format!("{id}-{}", record.theme), id] {
            for folder in &folders {
                for extension in ["png", "jpg", "jpeg"] {
                    let path = folder.join(format!("{name}.{extension}"));
                    if path.is_file() {
                        return Some(path);
                    }
                }
            }
        }
    }
    None
}

fn compare(out: &Path, record: &Record<'_>, drawing: &Path) -> Result<Option<PathBuf>> {
    let Some(capture) = &record.file else {
        return Ok(None);
    };
    let [width, height] = [1000, 900];
    let mut canvas = paper(2 * width + 3 * GAP, height + LABEL + 2 * GAP);
    text(
        &mut canvas,
        GAP,
        GAP,
        &format!("{} / {}", record.id, record.theme),
        2,
    );
    text(&mut canvas, width + 2 * GAP, GAP, "Drawing", 2);
    fit(
        &mut canvas,
        &out.join(capture),
        GAP,
        LABEL + GAP,
        [width, height],
    )?;
    fit(
        &mut canvas,
        drawing,
        width + 2 * GAP,
        LABEL + GAP,
        [width, height],
    )?;
    let relative = record.target("-comparison");
    canvas.save(out.join(&relative))?;
    Ok(Some(relative))
}

fn paper(width: u32, height: u32) -> RgbaImage {
    RgbaImage::from_pixel(width, height, PAPER)
}

fn fit(
    canvas: &mut RgbaImage,
    path: &Path,
    x: u32,
    y: u32,
    [width, height]: [u32; 2],
) -> Result<()> {
    let picture = image::open(path)
        .with_context(|| format!("reading {}", path.display()))?
        .thumbnail(width, height)
        .into_rgba8();
    imageops::overlay(
        canvas,
        &picture,
        i64::from(x + (width - picture.width()) / 2),
        i64::from(y + (height - picture.height()) / 2),
    );
    Ok(())
}

fn text(canvas: &mut RgbaImage, x: u32, y: u32, caption: &str, scale: u32) {
    for (column, ch) in caption.chars().enumerate() {
        let Some(glyph) = font8x8::BASIC_FONTS.get(ch) else {
            continue;
        };
        for (row, bits) in glyph.into_iter().enumerate() {
            for bit in 0..8 {
                if bits & (1 << bit) != 0 {
                    for dy in 0..scale {
                        for dx in 0..scale {
                            let px = x + (column as u32 * 8 + bit) * scale + dx;
                            let py = y + row as u32 * scale + dy;
                            if px < canvas.width() && py < canvas.height() {
                                canvas.put_pixel(px, py, LETTERS);
                            }
                        }
                    }
                }
            }
        }
    }
}
