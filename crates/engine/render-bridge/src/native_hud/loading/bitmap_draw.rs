//! The three bitmap fan writers called by the loading scene pass.
//! Each fan uses the positions and texture registers in submission order.

use super::{
    Art, BANDS, Draw, INV_SRC_ALPHA, ONE, Overlay, OverlayError, PSDEF_WORDS, Ring, push,
    rect_corners, ring_words, sprite_rects, strip_words, window_uv,
};

/// One image of the sprite helper at 0x2a8d0. With null rectangles it centres
/// the image and adds the signed Y offset (the logo passes -14).
pub(super) fn sprite(
    list: &mut Overlay,
    art: &Art,
    src: Option<[f32; 4]>,
    dest: Option<[f32; 4]>,
    offset: i32,
    words: [u32; PSDEF_WORDS],
    blend: (u32, u32),
) -> Result<(), OverlayError> {
    let size = art.size(0);
    let (src, dest) = sprite_rects(size, src, dest, offset);
    push(
        list,
        Draw {
            words,
            stages: [Some(art.texture(0)), None, None, None],
            corners: rect_corners(dest),
            uv: [
                window_uv(src, size),
                [[0.0; 2]; 4],
                [[0.0; 2]; 4],
                [[0.0; 2]; 4],
            ],
            blend,
            wrap: true,
        },
    )
}

/// The two blocks starting at 0x29fa8 and 0x2a0db use the same rotation.
/// Three components stay on the FPU through the final store. The other
/// components round at each scalar SSE instruction.
pub fn rotated_uv(angle: f32, k: f32) -> [[f32; 2]; 4] {
    let angle = f64::from(angle);
    let s = angle.sin() as f32;
    let c = angle.cos() as f32;
    let sse = |v: f32| (v * k + 1.0) * 0.5;
    let fpu = |v: f64| ((v * f64::from(k) + 1.0) * 0.5) as f32;
    [
        [sse(-c + s), sse(-c - s)],
        [sse(c + s), fpu(f64::from(s) - f64::from(c))],
        [
            fpu(f64::from(c) - f64::from(s)),
            fpu(f64::from(s) + f64::from(c)),
        ],
        [sse(-c - s), sse(c - s)],
    ]
}

pub(super) fn ring_item(list: &mut Overlay, art: &Art, ring: &Ring) -> Result<(), OverlayError> {
    let Some(&[width, height]) = art.images.first() else {
        crate::gap::once("loading: spinner bitmap has no image dimensions");
        return Ok(());
    };
    // 0x144f0 wraps each requested image index before binding.
    let second = (1 % art.images.len()) as u16;
    let m = ring.scale;
    let half_width = m * width * 0.5;
    let half_height = m * height * 0.5;
    let rect = [
        320.0 - half_width,
        half_width + 320.0,
        240.0 - half_height,
        half_height + 240.0,
    ];
    // The caller passes the same scale for both stages. The helper takes
    // the reciprocal of the larger scale, then multiplies each by it.
    let k = if m > 0.0 {
        (1.0 / m) * m
    } else if m == 0.0 {
        1.0
    } else {
        m
    };
    push(
        list,
        Draw {
            words: ring_words(ring),
            stages: [Some(art.texture(0)), Some(art.texture(second)), None, None],
            corners: rect_corners(rect),
            uv: [
                rotated_uv(ring.angle0, k),
                rotated_uv(ring.angle1, k),
                [[0.0; 2]; 4],
                [[0.0; 2]; 4],
            ],
            blend: (ONE, INV_SRC_ALPHA),
            wrap: false,
        },
    )
}

/// The ticker at 0x2a775 scrolls once per game-clock tick. The unit of
/// horizontal speed is texture widths per second.
pub fn strip(n: usize, art: &Art, now: f32) -> Option<([[f32; 2]; 4], [[f32; 2]; 4])> {
    strip_in(&BANDS, n, art, now)
}

/// [`strip`] over a band table of the package's.
pub fn strip_in(table: &[(i32, f32)], n: usize, art: &Art, now: f32) -> Option<([[f32; 2]; 4], [[f32; 2]; 4])> {
    let (offset, speed) = *table.get(n)?;
    let [w, h] = art.size(n);
    let half = h * 0.5;
    let y = 240.0 - (offset as f32 - half);
    let u0 = 0.0 - speed * now;
    let u1 = 640.0 / w + u0;
    Some((
        rect_corners([0.0, 640.0, y - half, half + y]),
        [[u0, 0.0], [u1, 0.0], [u1, 1.0], [u0, 1.0]],
    ))
}

pub(super) fn bands(
    list: &mut Overlay,
    art: &Art,
    now: f32,
    alpha: f32,
    table: &[(i32, f32)],
) -> Result<(), OverlayError> {
    if art.images.is_empty() {
        crate::gap::once("loading: ticker bitmap has no image");
        return Ok(());
    }
    for n in 0..table.len() {
        let Some((corners, uv)) = strip_in(table, n, art, now) else {
            continue;
        };
        // The size lookup at 0x2a61d uses n, but the texture lookup at
        // 0x2a67c wraps the same n by the number of images.
        let image = (n % art.images.len()) as u16;
        push(
            list,
            Draw {
                words: strip_words(alpha),
                stages: [Some(art.texture(image)), None, None, None],
                corners,
                uv: [uv, [[0.0; 2]; 4], [[0.0; 2]; 4], [[0.0; 2]; 4]],
                blend: (ONE, INV_SRC_ALPHA),
                wrap: true,
            },
        )?;
    }
    Ok(())
}
