//! Replace only the silhouette in the native weapon artwork. A private
//! copy per map lives under the kit's nhdt datum, which cannot also name
//! a bitmap. An actual sword in the same frame retains the original key.
use super::{NativeMap, Overlay, OverlayAssets, OverlayImage, OverlayTexture, TagId};

const PANEL: &str = r"ui\hud\bitmaps\new_hud\backgrounds\plasma_sword_bkd";
const PACK: &str = r"ui\hud\bitmaps\new_hud\backpack_weapons";
const MASK: &str = include_str!("../../../../../content/pogo/hud-mask.txt");

pub(super) fn apply(map: &NativeMap, assets: &mut OverlayAssets, part: &mut Overlay, source: u32) {
    for item in &mut part.items {
        for texture in std::iter::once(&mut item.material.texture)
            .chain(item.shader_stages.iter_mut().flatten())
        {
            let OverlayTexture::Bitmap { tag, image } = *texture else {
                continue;
            };
            let Some(name) = map.tag(TagId(tag)).ok().and_then(|t| t.name.as_deref()) else {
                continue;
            };
            let Some(layout) = layout(name, image) else {
                continue;
            };
            let key = (
                source,
                if matches!(layout, Layout::Tinted) {
                    tag as u16
                } else {
                    image
                },
            );
            if !assets.images.contains_key(&key) {
                let Some(icon) = assets
                    .images
                    .get(&(tag, image))
                    .and_then(|art| replace(art, layout))
                else {
                    continue;
                };
                assets.images.insert(key, icon);
            }
            *texture = OverlayTexture::Bitmap {
                tag: source,
                image: key.1,
            };
        }
    }
}

#[derive(Clone, Copy)]
enum Layout {
    // The embedded symbol's rectangle, in native bitmap texels.
    Panel { height: usize, left: usize },
    Pack,
    // The converter bakes individual weapon silhouettes in the HUD tint.
    Tinted,
}

fn layout(name: &str, image: u16) -> Option<Layout> {
    match (name, image) {
        // Each sequence has two images, one per user state. The
        // finite empty widget selects sequence 2, i.e. images 4 and 5.
        (PANEL, 0 | 1 | 4 | 5) => Some(Layout::Panel {
            height: 32,
            left: 47,
        }),
        (PANEL, 2 | 3) => Some(Layout::Panel {
            height: 19,
            left: 29,
        }),
        (PACK, 12) => Some(Layout::Pack),
        (_, 0)
            if name
                .rsplit('\\')
                .next()?
                .starts_with("weapon_scematics_tint") =>
        {
            Some(Layout::Tinted)
        }
        _ => None,
    }
}

impl Layout {
    fn rect(self, w: usize, h: usize) -> Option<[usize; 4]> {
        let (size, rect) = match self {
            Self::Panel { height, left } => ([103, height], [left, 2, 51, 15]),
            Self::Pack => ([31, 15], [0, 0, 31, 15]),
            Self::Tinted => return Some([0, 0, w, h]),
        };
        let scale = w / size[0];
        (scale != 0 && size.map(|n| n * scale) == [w, h]).then(|| rect.map(|n| n * scale))
    }
}

fn replace(art: &OverlayImage, layout: Layout) -> Option<OverlayImage> {
    let (w, h) = (art.width as usize, art.height as usize);
    if w == 0 || h == 0 || art.rgba.len() != w.checked_mul(h)?.checked_mul(4)? {
        return None;
    }
    let [x, y, width, height] = layout.rect(w, h)?;
    // Baked monochrome sprites can be black outside the silhouette.
    let tint = art.rgba.chunks_exact(4).max_by_key(|p| p[3])?;
    let mask: Vec<_> = MASK.lines().map(str::as_bytes).collect();
    // The empty panel has a dimmer symbol and background. Measure both
    // endpoints in the original icon rectangle for the selected image.
    let mut blue = 0;
    let mut lo = 255;
    let mut hi = 0;
    for row in y..y + height {
        let start = (row * w + x) * 4;
        for p in art.rgba[start..start + 4 * width].chunks_exact(4) {
            blue = blue.max(u32::from(p[2]));
            lo = lo.min(u32::from(p[3]));
            hi = hi.max(u32::from(p[3]));
        }
    }
    let mut pixels = art.rgba.to_vec();
    for row in 0..height {
        for col in 0..width {
            // Box filter the kit's four-bit glyph. Leave the red/green
            // shader inputs, including the gradient, exactly as authored.
            let mut sum = 0;
            for j in 0..4 {
                let v = (row * 8 + j * 2 + 1) * mask.len() / (height * 8);
                for i in 0..4 {
                    let u = (col * 8 + i * 2 + 1) * mask[v].len() / (width * 8);
                    sum += (mask[v][u] as char).to_digit(16)? * 17;
                }
            }
            let coverage = (sum + 8) / 16;
            let at = ((y + row) * w + x + col) * 4;
            if matches!(layout, Layout::Tinted) {
                pixels[at..at + 3].copy_from_slice(&tint[..3]);
                pixels[at + 3] = (coverage * u32::from(tint[3]) / 255) as u8;
                continue;
            }
            pixels[at + 2] = (coverage * blue / 255) as u8;
            pixels[at + 3] = (lo + coverage * (hi - lo) / 255) as u8;
        }
    }
    Some(OverlayImage {
        rgba: pixels.into(),
        ..art.clone()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pogo_empty_panel_keeps_its_dim_background() {
        let mut rgba = [9, 77, 0, 133].repeat(103 * 32);
        let at = 4 * (103 * 5 + 63);
        rgba[at..at + 4].copy_from_slice(&[9, 77, 127, 178]);
        let art = OverlayImage {
            width: 103,
            height: 32,
            rgba: rgba.into(),
        };
        let icon = replace(&art, layout(PANEL, 4).unwrap()).unwrap();
        assert!(
            icon.rgba
                .chunks_exact(4)
                .all(|p| p[2] <= 127 && (133..=178).contains(&p[3]))
        );
        assert!(icon.rgba.chunks_exact(4).any(|p| p[2] > 64));
        // The handlebar reaches into the first texel. Check uncovered
        // pixels throughout the symbol, independent of the grip outline.
        let background = (2..17)
            .flat_map(|y| (47..98).map(move |x| 4 * (103 * y + x)))
            .filter(|&i| icon.rgba[i + 2] == 0)
            .map(|i| icon.rgba[i + 3])
            .collect::<Vec<_>>();
        assert!(!background.is_empty());
        assert!(background.iter().all(|&alpha| alpha == 133));
    }

    #[test]
    fn a_baked_schematic_keeps_its_native_tint() {
        let layout = layout(r"ui\chud\bitmaps\weapon_scematics_tint12_s5da9ff", 0).unwrap();
        let art = OverlayImage {
            width: 64,
            height: 24,
            rgba: [93, 169, 255, 233].repeat(64 * 24).into(),
        };
        let icon = replace(&art, layout).unwrap();
        assert!(icon.rgba.chunks_exact(4).all(|p| p[..3] == [93, 169, 255]));
        assert!(icon.rgba.chunks_exact(4).any(|p| p[3] == 0));
        assert!(icon.rgba.chunks_exact(4).any(|p| p[3] > 128));
    }

    #[test]
    fn both_user_states_of_each_panel_and_only_the_sword_pack_slot_are_edited() {
        assert!(layout(PACK, 11).is_none());
        assert!(layout(PANEL, 6).is_none());
        assert!(layout("other", 0).is_none());
        for (path, image, w, h) in [
            (PANEL, 0, 103, 32),
            (PANEL, 1, 103, 32),
            (PANEL, 2, 103, 19),
            (PANEL, 3, 103, 19),
            (PANEL, 4, 103, 32),
            (PANEL, 5, 103, 32),
            (PACK, 12, 31, 15),
        ] {
            let layout = layout(path, image).unwrap();
            for scale in [1, 4] {
                let art = OverlayImage {
                    width: (w * scale) as u32,
                    height: (h * scale) as u32,
                    rgba: [9, 77, 255, 255].repeat(w * h * scale * scale).into(),
                };
                let pogo = replace(&art, layout).unwrap();
                let [x, y, width, height] = layout.rect(w * scale, h * scale).unwrap();
                let mut blank = 0;
                let mut visible = 0;
                for (i, p) in pogo.rgba.chunks_exact(4).enumerate() {
                    assert_eq!(&p[..2], &[9, 77]);
                    if (x..x + width).contains(&(i % (w * scale)))
                        && (y..y + height).contains(&(i / (w * scale)))
                    {
                        blank += usize::from(p[2] == 0);
                        visible += usize::from(p[2] > 128);
                    } else {
                        assert_eq!(p, [9, 77, 255, 255]);
                    }
                }
                assert!(blank > visible && visible > 10);
                assert!(art.rgba.chunks_exact(4).all(|p| p[2] == 255));
            }
        }
    }
}
