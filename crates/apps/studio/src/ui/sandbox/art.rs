//! Alternatives to the generated silhouette. Pixels never enter package data.
use crate::{
    App,
    ui::{
        kit::{
            field::TextField,
            tips::{Bound, Tip},
            words,
        },
        shell::Cx,
    },
};
use image::{RgbaImage, imageops};
use std::{cell::RefCell, collections::BTreeMap, path::Path};

#[derive(Default)]
pub(super) struct Art {
    own: BTreeMap<String, RgbaImage>,
    authored: RefCell<BTreeMap<String, Result<RgbaImage, String>>>,
    file: String,
    problem: Option<String>,
}

pub(crate) fn choose(app: &mut App, weapon: &str, file: &Path) -> Result<(), String> {
    let mut reader = image::ImageReader::open(file).map_err(|_| "Choose a readable PNG")?;
    reader.set_format(image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    reader.limits(limits);
    let img = reader
        .decode()
        .map_err(|_| "Choose a PNG up to 4096 pixels on each side")?
        .to_rgba8();
    if img.pixels().all(|p| p[3] == 0) {
        return Err("Choose a picture with visible ink".into());
    }
    app.sandbox_design.art.own.insert(weapon.into(), img);
    app.sandbox_design.weapons.invalidate();
    Ok(())
}

pub(super) fn picker(cx: &mut Cx<'_, '_>) {
    let fit = super::weapons::fit(cx.app);
    if fit.source == "model" {
        return;
    }
    let d = &mut cx.app.sandbox_design;
    let Some(row) = d.weapons.selected.and_then(|i| d.weapons.rows.get(i)) else {
        return;
    };
    let path = row.path.clone();
    if fit.source == "own" {
        let field = TextField::new(
            "hud-own-file",
            Tip::new(
                "Local PNG",
                "Loads a picture for this weapon on this computer",
            )
            .key(Bound::Focused("Return")),
            "Path to a PNG",
            cx.ui.content_region_avail()[0],
        )
        .on_return();
        if field.show(cx.ui, &mut d.art.file) {
            let file = d.art.file.clone();
            let why = choose(cx.app, &path, Path::new(file.trim())).err();
            cx.app.sandbox_design.art.problem = why;
        }
        if let Some(why) = &cx.app.sandbox_design.art.problem {
            words::wrapped(cx.ui, why);
        }
    } else if let Err(why) = icon(cx.app, "game", &path, 34, 12) {
        words::wrapped(cx.ui, why.as_str());
    }
}

pub(super) fn icon(
    app: &App,
    source: &str,
    path: &str,
    w: usize,
    h: usize,
) -> Result<Vec<u8>, String> {
    let art = &app.sandbox_design.art;
    let fit = super::weapons::fit(app);
    let render = |img: &RgbaImage| fit_bitmap(img, [w as u32, h as u32], fit.size, fit.place);
    match source {
        "own" => art
            .own
            .get(path)
            .map(render)
            .ok_or_else(|| "Choose a local PNG".into()),
        "game" => {
            let mut saved = art.authored.borrow_mut();
            let source = saved.entry(path.into()).or_insert_with(|| {
                let (w, h, p) = workspace::hud_arsenal::authored(&app.tags_root(), path)?;
                RgbaImage::from_raw(w as u32, h as u32, p)
                    .ok_or_else(|| "Could not read the original picture".into())
            });
            source.as_ref().map(render).map_err(Clone::clone)
        }
        _ => Err("Unknown picture source".into()),
    }
}

fn fit_bitmap(img: &RgbaImage, [w, h]: [u32; 2], size: f32, place: [i32; 2]) -> Vec<u8> {
    let scale = (w as f32 / img.width() as f32).min(h as f32 / img.height() as f32)
        * size.clamp(1.0, 100.0)
        / 100.0;
    let x = ((img.width() as f32 * scale).round() as u32).clamp(1, w);
    let y = ((img.height() as f32 * scale).round() as u32).clamp(1, h);
    let picture = imageops::resize(img, x, y, imageops::FilterType::Lanczos3);
    let mut out = RgbaImage::new(w, h);
    let pos = |n: u32, shift: i32| (i64::from(n / 2) + i64::from(shift)).clamp(0, i64::from(n));
    imageops::replace(
        &mut out,
        &picture,
        pos(w - x, place[0]),
        pos(h - y, place[1]),
    );
    out.into_raw()
}

#[test]
fn own_picture_keeps_aspect_and_stays_inside() {
    let img = RgbaImage::from_pixel(4, 2, image::Rgba([1, 2, 3, 255]));
    let pixels = fit_bitmap(&img, [8, 8], 50.0, [100, 100]);
    assert_eq!(pixels.chunks_exact(4).filter(|p| p[3] != 0).count(), 8);
    assert_eq!(pixels.last(), Some(&255));
}
