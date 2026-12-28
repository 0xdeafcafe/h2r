//! Orthographic silhouette checks and colour projection from an asset's sheet.

use asset_flow::{Sheet, View};
use image::{Rgba, RgbaImage};
use mesh_edit::math::{cross, dot, normalize, sub};

use crate::{Mesh, Triangle};

const RASTER_LIMIT: f64 = 512.0;
const MIN_ALPHA: u8 = 24;
const BACKGROUND_TOLERANCE: u8 = 20;
const BACKDROP: Rgba<u8> = Rgba([28, 33, 38, 255]);
const MATCH: Rgba<u8> = Rgba([114, 132, 141, 255]);
const MATCH_EDGE: Rgba<u8> = Rgba([185, 201, 208, 255]);
const EXCESS: Rgba<u8> = Rgba([236, 136, 76, 255]);
const MISSING: Rgba<u8> = Rgba([86, 188, 219, 255]);

/// The four isolated references, centred on their outlines at the sheet's scale.
#[derive(Clone, Debug)]
pub struct SheetViews {
    views: Vec<Reference>,
    units_per_pixel: f64,
    average: Rgba<u8>,
}

/// A silhouette comparison. The picture shows overlap in grey, excess mesh in
/// orange and missing mesh in blue. Directions refer to the displayed view.
#[derive(Clone, Debug)]
pub struct Difference {
    pub view: View,
    pub overlap: f32,
    pub too_big: String,
    pub too_small: String,
    pub picture: RgbaImage,
}

#[derive(Clone, Debug)]
struct Reference {
    view: View,
    colour: RgbaImage,
    centre: [f64; 2],
    extent: [f64; 2],
}

impl SheetViews {
    pub fn new(sheet: &Sheet, image: &RgbaImage) -> Result<Self, String> {
        if !sheet.scale.is_finite() || sheet.scale <= 0.0 {
            return Err("The sheet needs a positive scale in world units per pixel".into());
        }
        let crops = View::ALL
            .into_iter()
            .map(|view| {
                let &[x, y, w, h] = sheet
                    .views
                    .get(&view)
                    .ok_or_else(|| format!("The sheet is missing the {view:?} view"))?;
                if w == 0
                    || h == 0
                    || w > image.width().saturating_sub(x)
                    || h > image.height().saturating_sub(y)
                {
                    return Err(format!("The {view:?} view does not fit the sheet picture"));
                }
                Ok([x, y, w, h])
            })
            .collect::<Result<Vec<_>, String>>()?;

        let mut views = Vec::with_capacity(crops.len());
        let mut sum = [0u64; 3];
        let mut count = 0u64;
        for (view, [x, y, w, h]) in View::ALL.into_iter().zip(crops.iter().copied()) {
            let background = background(image, [x, y, w, h], &crops);
            let mut colour = RgbaImage::new(w, h);
            let mut min = [w, h];
            let mut max = [0, 0];
            for (u, v, pixel) in colour.enumerate_pixels_mut() {
                let source = *image.get_pixel(x + u, y + v);
                if source[3] < MIN_ALPHA || background.is_some_and(|bg| similar(source, bg)) {
                    continue;
                }
                *pixel = source;
                min = [min[0].min(u), min[1].min(v)];
                max = [max[0].max(u + 1), max[1].max(v + 1)];
                for channel in 0..3 {
                    sum[channel] += u64::from(source[channel]);
                }
                count += 1;
            }
            if max == [0, 0] {
                return Err(format!(
                    "The {view:?} view has no outline against its background"
                ));
            }
            views.push(Reference {
                view,
                colour,
                centre: std::array::from_fn(|i| (f64::from(min[i]) + f64::from(max[i])) * 0.5),
                extent: std::array::from_fn(|i| f64::from(max[i] - min[i])),
            });
        }
        Ok(Self {
            views,
            units_per_pixel: f64::from(sheet.scale),
            average: Rgba([
                (sum[0] / count) as u8,
                (sum[1] / count) as u8,
                (sum[2] / count) as u8,
                255,
            ]),
        })
    }
}

fn similar(a: Rgba<u8>, b: Rgba<u8>) -> bool {
    (0..3).all(|i| a[i].abs_diff(b[i]) <= BACKGROUND_TOLERANCE)
}

fn background(image: &RgbaImage, [x, y, w, h]: [u32; 4], crops: &[[u32; 4]]) -> Option<Rgba<u8>> {
    // Use the sheet immediately outside the tight crop. Its own corners can
    // all belong to the subject, as with a box drawn square-on.
    let mut ring = Vec::new();
    let mut sample = |u, v| {
        if !crops
            .iter()
            .any(|&[a, b, cw, ch]| u >= a && u < a + cw && v >= b && v < b + ch)
        {
            ring.push(*image.get_pixel(u, v));
        }
    };
    for u in x..x + w {
        if y > 0 {
            sample(u, y - 1);
        }
        if y + h < image.height() {
            sample(u, y + h);
        }
    }
    for v in y..y + h {
        if x > 0 {
            sample(x - 1, v);
        }
        if x + w < image.width() {
            sample(x + w, v);
        }
    }
    if ring.iter().filter(|p| p[3] < MIN_ALPHA).count() * 2 > ring.len() {
        return None;
    }
    if !ring.is_empty() {
        let mut middle = [255; 4];
        let mid = ring.len() / 2;
        for channel in 0..3 {
            let (_, value, _) = ring.select_nth_unstable_by_key(mid, |p| p[channel]);
            middle[channel] = value[channel];
        }
        let candidate = Rgba(middle);
        if ring.iter().filter(|&&p| similar(p, candidate)).count() * 2 > ring.len() {
            return Some(candidate);
        }
    }

    let corners = [
        *image.get_pixel(x, y),
        *image.get_pixel(x + w - 1, y),
        *image.get_pixel(x, y + h - 1),
        *image.get_pixel(x + w - 1, y + h - 1),
    ];
    if corners.iter().filter(|p| p[3] < MIN_ALPHA).count() >= 2 {
        return None;
    }
    corners.into_iter().find(|&candidate| {
        candidate[3] >= MIN_ALPHA
            && corners
                .iter()
                .filter(|&&p| p[3] >= MIN_ALPHA && similar(p, candidate))
                .count()
                >= 3
    })
}

fn triangles(mesh: &Mesh) -> impl Iterator<Item = &Triangle> {
    mesh.parts.iter().flat_map(|part| &part.triangles)
}

impl Reference {
    /// Image X increases right, image Y increases down, depth increases
    /// towards the viewer. The left and top views put the nose at image left.
    fn project(&self, [x, y, z]: [f64; 3], units_per_pixel: f64) -> [f64; 3] {
        let [u, v, depth] = match self.view {
            View::Left => [-x, -z, y],
            View::Front => [y, -z, x],
            View::Top => [-x, y, z],
            View::Back => [-y, -z, -x],
        };
        [
            self.centre[0] + u / units_per_pixel,
            self.centre[1] + v / units_per_pixel,
            depth,
        ]
    }

    fn towards(&self) -> [f32; 3] {
        match self.view {
            View::Left => [0.0, 1.0, 0.0],
            View::Front => [1.0, 0.0, 0.0],
            View::Top => [0.0, 0.0, 1.0],
            View::Back => [-1.0, 0.0, 0.0],
        }
    }

    fn size(&self) -> [f64; 2] {
        [
            f64::from(self.colour.width()),
            f64::from(self.colour.height()),
        ]
    }

    fn region(&self, [x, y]: [f64; 2]) -> usize {
        let band = |coordinate: f64, i: usize| {
            let relative = (coordinate - self.centre[i]) / self.extent[i];
            usize::from(relative >= -1.0 / 6.0) + usize::from(relative >= 1.0 / 6.0)
        };
        band(y, 1) * 3 + band(x, 0)
    }
}

#[derive(Clone, Copy)]
struct Frame {
    /// The raster's upper left corner, in the reference image's coordinates.
    origin: [f64; 2],
    step: f64,
    size: [u32; 2],
}

impl Frame {
    fn fit(min: [f64; 2], max: [f64; 2]) -> Self {
        let span: [f64; 2] = std::array::from_fn(|i| max[i] - min[i]);
        let step = (span[0].max(span[1]) / RASTER_LIMIT).max(1.0);
        Self {
            origin: min,
            step,
            size: span.map(|length| ((length / step).ceil() as u32).clamp(1, RASTER_LIMIT as u32)),
        }
    }

    fn screen(self, [x, y]: [f64; 2]) -> [f64; 2] {
        [
            (x - self.origin[0]) / self.step,
            (y - self.origin[1]) / self.step,
        ]
    }

    fn source(self, x: u32, y: u32) -> [f64; 2] {
        [
            self.origin[0] + (f64::from(x) + 0.5) * self.step,
            self.origin[1] + (f64::from(y) + 0.5) * self.step,
        ]
    }
}

fn edge(a: [f64; 2], b: [f64; 2], p: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
}

fn raster([a, b, c]: [[f64; 2]; 3], [w, h]: [u32; 2], mut pixel: impl FnMut(u32, u32, [f64; 3])) {
    let area = edge(a, b, c);
    if !area.is_finite() || area.abs() < 1e-12 {
        return;
    }
    let min: [f64; 2] = std::array::from_fn(|i| a[i].min(b[i]).min(c[i]));
    let max: [f64; 2] = std::array::from_fn(|i| a[i].max(b[i]).max(c[i]));
    for y in min[1].floor() as u32..(max[1].ceil() as u32).min(h) {
        for x in min[0].floor() as u32..(max[0].ceil() as u32).min(w) {
            let p = [f64::from(x) + 0.5, f64::from(y) + 0.5];
            let weights = [
                edge(b, c, p) / area,
                edge(c, a, p) / area,
                edge(a, b, p) / area,
            ];
            if weights.iter().all(|&weight| weight >= -1e-9) {
                pixel(x, y, weights);
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Surface {
    depth: f64,
    /// The projected plane's depth change per raster pixel along each axis.
    slope: [f64; 2],
}

struct Depth {
    frame: Frame,
    pixels: Vec<Surface>,
}

impl Depth {
    fn draw(mesh: &Mesh, reference: &Reference, scale: f64, frame: Frame) -> Self {
        let [w, h] = frame.size;
        let mut pixels = vec![
            Surface {
                depth: f64::NEG_INFINITY,
                slope: [0.0; 2]
            };
            (w * h) as usize
        ];
        for triangle in triangles(mesh) {
            let projected = triangle
                .vertices
                .map(|v| reference.project(v.position.map(f64::from), scale));
            let [a, b, c] = projected.map(|[x, y, _]| frame.screen([x, y]));
            let [z0, z1, z2] = projected.map(|p| p[2]);
            let area = edge(a, b, c);
            if !area.is_finite() || area.abs() < 1e-12 {
                continue;
            }
            let slope = [
                ((z1 - z0) * (c[1] - a[1]) - (z2 - z0) * (b[1] - a[1])) / area,
                ((b[0] - a[0]) * (z2 - z0) - (c[0] - a[0]) * (z1 - z0)) / area,
            ];
            raster([a, b, c], frame.size, |x, y, [l, m, n]| {
                let depth = l * z0 + m * z1 + n * z2;
                let sample = &mut pixels[(y * w + x) as usize];
                if depth > sample.depth {
                    *sample = Surface { depth, slope };
                }
            });
        }
        Self { frame, pixels }
    }

    fn get(&self, x: i64, y: i64) -> Option<Surface> {
        let [w, h] = self.frame.size.map(i64::from);
        if x < 0 || y < 0 || x >= w || y >= h {
            return None;
        }
        let sample = self.pixels[(y * w + x) as usize];
        sample.depth.is_finite().then_some(sample)
    }

    fn edge(&self, x: i64, y: i64, here: Surface, scale: f64) -> bool {
        let threshold = 1.5 * self.frame.step * scale;
        [(1, 0, 0), (-1, 0, 0), (0, 1, 1), (0, -1, 1)]
            .into_iter()
            .any(|(dx, dy, axis)| {
                self.get(x + dx, y + dy).is_none_or(|next| {
                    let slope = here.slope[axis].abs().max(next.slope[axis].abs());
                    (here.depth - next.depth).abs() > slope + threshold
                })
            })
    }

    fn visible(&self, sample: [f64; 2], position: [f64; 3], tolerance: f64) -> bool {
        let [u, v] = self.frame.screen(sample).map(|p| p.floor() as i64);
        self.get(u, v).is_some_and(|surface| {
            // Compare at the exact projected position on the plane. A steep
            // surface can have substantially different depth at the pixel centre.
            let expected = surface.depth
                + surface.slope[0] * (position[0] - (u as f64 + 0.5))
                + surface.slope[1] * (position[1] - (v as f64 + 0.5));
            (position[2] - expected).abs() <= tolerance
        })
    }
}

/// Measure silhouette intersection over union, at the sheet's scale in all views.
pub fn compare(mesh: &Mesh, sheet: &SheetViews) -> Vec<Difference> {
    sheet
        .views
        .iter()
        .map(|reference| difference(mesh, reference, sheet.units_per_pixel))
        .collect()
}

fn difference(mesh: &Mesh, reference: &Reference, scale: f64) -> Difference {
    let mut min = [0.0f64; 2];
    let mut max = reference.size();
    for vertex in triangles(mesh).flat_map(|triangle| triangle.vertices) {
        let p = reference.project(vertex.position.map(f64::from), scale);
        for i in 0..2 {
            if p[i].is_finite() {
                min[i] = min[i].min(p[i].floor());
                max[i] = max[i].max(p[i].ceil());
            }
        }
    }
    // Extend around the mesh as well as the reference so excess outside the
    // crop counts against the score and can be seen in the difference picture.
    let frame = Frame::fit(min.map(|v| v - 1.0), max.map(|v| v + 1.0));
    let depth = Depth::draw(mesh, reference, scale, frame);
    let mut intersection = 0u32;
    let mut union = 0u32;
    let mut excess = [0u32; 9];
    let mut missing = [0u32; 9];
    let picture = RgbaImage::from_fn(frame.size[0], frame.size[1], |x, y| {
        let point = frame.source(x, y);
        let drawn = point[0] >= 0.0
            && point[1] >= 0.0
            && reference
                .colour
                .get_pixel_checked(point[0] as u32, point[1] as u32)
                .is_some_and(|p| p[3] >= MIN_ALPHA);
        let (u, v) = (i64::from(x), i64::from(y));
        let sample = depth.get(u, v);
        union += u32::from(drawn || sample.is_some());
        match (drawn, sample) {
            (true, Some(here)) => {
                intersection += 1;
                if depth.edge(u, v, here, scale) {
                    MATCH_EDGE
                } else {
                    MATCH
                }
            }
            (false, Some(_)) => {
                excess[reference.region(point)] += 1;
                EXCESS
            }
            (true, None) => {
                missing[reference.region(point)] += 1;
                MISSING
            }
            (false, None) => BACKDROP,
        }
    });
    Difference {
        view: reference.view,
        overlap: intersection as f32 / union.max(1) as f32,
        too_big: directions(excess),
        too_small: directions(missing),
        picture,
    }
}

fn directions(counts: [u32; 9]) -> String {
    const LABELS: [&str; 9] = [
        "upper left",
        "top",
        "upper right",
        "left",
        "centre",
        "right",
        "lower left",
        "bottom",
        "lower right",
    ];
    let mut regions: [usize; 9] = std::array::from_fn(|i| i);
    regions.sort_by_key(|&i| std::cmp::Reverse(counts[i]));
    let peak = counts[regions[0]];
    if peak == 0 {
        return "none".into();
    }
    let main: Vec<_> = regions
        .into_iter()
        .take_while(|&i| counts[i] * 2 >= peak)
        .map(|i| LABELS[i])
        .collect();
    if main.len() >= 7 {
        "across the view".into()
    } else {
        main.join(", ")
    }
}

/// Bake the sheet's colour into the mesh UVs. UV (0, 0) is at the upper left.
/// Faces with no visible sample use the sheet's mean foreground colour.
pub fn paint(mesh: &Mesh, sheet: &SheetViews, size: u32) -> RgbaImage {
    let mut atlas = RgbaImage::new(size, size);
    if size == 0 {
        return atlas;
    }
    let scale = sheet.units_per_pixel;
    let views: Vec<_> = sheet
        .views
        .iter()
        .map(|reference| {
            let frame = Frame::fit([0.0; 2], reference.size());
            (reference, Depth::draw(mesh, reference, scale, frame))
        })
        .collect();

    for triangle in triangles(mesh) {
        let vertices = triangle.vertices;
        let [a, b, c] = vertices.map(|v| v.position);
        let face = normalize(cross(sub(b, a), sub(c, a)));
        let candidates: Vec<_> = views
            .iter()
            .filter(|(reference, _)| dot(face, reference.towards()) > 0.0)
            .collect();
        raster(
            vertices.map(|v| v.uv.map(|uv| f64::from(uv) * f64::from(size))),
            [size; 2],
            |x, y, weights| {
                let position = std::array::from_fn(|i| {
                    (0..3)
                        .map(|j| weights[j] * f64::from(vertices[j].position[i]))
                        .sum()
                });
                let mut normal = normalize(std::array::from_fn(|i| {
                    (0..3)
                        .map(|j| weights[j] as f32 * vertices[j].normal[i])
                        .sum()
                }));
                if normal == [0.0; 3] {
                    normal = face;
                }
                let mut total = 0.0;
                let mut result = [0.0; 3];
                for (reference, depth) in candidates.iter().copied() {
                    let angle = f64::from(dot(normal, reference.towards()).max(0.0)).powi(4);
                    if angle == 0.0 {
                        continue;
                    }
                    let [u, v, z] = reference.project(position, scale);
                    let [w, h] = reference.size();
                    if !(0.0..=w).contains(&u) || !(0.0..=h).contains(&v) {
                        continue;
                    }
                    let [px, py] = depth.frame.screen([u, v]);
                    let tolerance = 0.05 * depth.frame.step * scale;
                    for (u, v, filter) in taps([u, v]) {
                        let (Ok(u), Ok(v)) = (u32::try_from(u), u32::try_from(v)) else {
                            continue;
                        };
                        let Some(pixel) = reference.colour.get_pixel_checked(u, v) else {
                            continue;
                        };
                        let sample = [f64::from(u) + 0.5, f64::from(v) + 0.5];
                        if pixel[3] == 0 || !depth.visible(sample, [px, py, z], tolerance) {
                            continue;
                        }
                        let amount = angle * filter * f64::from(pixel[3]) / 255.0;
                        total += amount;
                        for channel in 0..3 {
                            result[channel] += f64::from(pixel[channel]) * amount;
                        }
                    }
                }
                let colour = if total > 0.0 {
                    let [r, g, b] = result.map(|value| (value / total).round() as u8);
                    Rgba([r, g, b, 255])
                } else {
                    sheet.average
                };
                atlas.put_pixel(x, y, colour);
            },
        );
    }
    pad(&mut atlas, size.div_ceil(128).clamp(2, 8));
    atlas
}

/// Bilinear taps on a raster whose pixel centres lie at half-integer coordinates.
fn taps([x, y]: [f64; 2]) -> [(i64, i64, f64); 4] {
    let (x, y) = (x - 0.5, y - 0.5);
    let (u, v) = (x.floor() as i64, y.floor() as i64);
    let (dx, dy) = (x - u as f64, y - v as f64);
    [
        (u, v, (1.0 - dx) * (1.0 - dy)),
        (u + 1, v, dx * (1.0 - dy)),
        (u, v + 1, (1.0 - dx) * dy),
        (u + 1, v + 1, dx * dy),
    ]
}

fn pad(atlas: &mut RgbaImage, pixels: u32) {
    // Grow equal rings around all islands. A closer island claims a texel
    // first, and painted texels are never overwritten by their neighbours.
    let mut ring = Vec::new();
    for _ in 0..pixels {
        for (x, y, pixel) in atlas.enumerate_pixels() {
            if pixel[3] != 0 {
                continue;
            }
            let neighbours = [
                (x.wrapping_sub(1), y),
                (x, y.wrapping_sub(1)),
                (x + 1, y),
                (x, y + 1),
            ];
            if let Some(colour) = neighbours
                .into_iter()
                .filter_map(|(u, v)| atlas.get_pixel_checked(u, v))
                .find(|p| p[3] != 0)
            {
                ring.push((x, y, *colour));
            }
        }
        if ring.is_empty() {
            break;
        }
        for (x, y, pixel) in ring.drain(..) {
            atlas.put_pixel(x, y, pixel);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Part, Vertex};

    const SIDE: u32 = 20;
    const BG: Rgba<u8> = Rgba([245, 245, 245, 255]);
    const RED: Rgba<u8> = Rgba([200, 30, 30, 255]);
    const GREEN: Rgba<u8> = Rgba([30, 200, 30, 255]);

    fn fixture(background: Rgba<u8>) -> (Sheet, RgbaImage) {
        let mut image = RgbaImage::from_pixel(4 * (SIDE + 4), SIDE + 4, background);
        let views = View::ALL
            .into_iter()
            .enumerate()
            .map(|(i, view)| {
                let x = i as u32 * (SIDE + 4) + 2;
                let colour = if view == View::Top { GREEN } else { RED };
                for v in 2..2 + SIDE {
                    for u in x..x + SIDE {
                        image.put_pixel(u, v, colour);
                    }
                }
                (view, [x, 2, SIDE, SIDE])
            })
            .collect();
        (
            Sheet {
                picture: "shapes.png".into(),
                scale: 1.0 / SIDE as f32,
                views,
            },
            image,
        )
    }

    fn cube() -> Mesh {
        crate::build("parts:\n  - name: block\n    role: body\n    shapes:\n      - {type: box, size: [1,1,1], material: paint}\n").unwrap()
    }

    #[test]
    fn matching_cube_uses_the_same_scale_in_each_view() {
        let (sheet, image) = fixture(BG);
        let views = SheetViews::new(&sheet, &image).unwrap();
        let differences = compare(&cube(), &views);
        assert_eq!(differences.len(), View::ALL.len());
        for (difference, view) in differences.iter().zip(View::ALL) {
            assert_eq!(difference.view, view);
            assert_eq!(difference.overlap, 1.0, "{view:?}");
            assert_eq!(difference.too_big, "none");
            assert_eq!(difference.too_small, "none");
            assert!(difference.picture.pixels().any(|&p| p == MATCH_EDGE));
            assert!(difference.picture.pixels().any(|&p| p == MATCH));
        }
    }

    #[test]
    fn excess_outside_the_crop_counts_in_the_overlap_and_picture() {
        let (sheet, image) = fixture(BG);
        let views = SheetViews::new(&sheet, &image).unwrap();
        let mut mesh = cube();
        for vertex in mesh
            .parts
            .iter_mut()
            .flat_map(|part| &mut part.triangles)
            .flat_map(|t| &mut t.vertices)
        {
            vertex.position = vertex.position.map(|p| p * 2.0);
        }
        for difference in compare(&mesh, &views) {
            assert_eq!(difference.overlap, 0.25);
            assert!(difference.too_big.contains("left"));
            assert_eq!(difference.too_small, "none");
            assert_eq!(
                difference
                    .picture
                    .pixels()
                    .filter(|&&p| p == EXCESS)
                    .count(),
                1200
            );
        }
    }

    #[test]
    fn transparent_background_and_missing_regions_are_directional() {
        let (sheet, image) = fixture(Rgba([255, 0, 0, 0]));
        let views = SheetViews::new(&sheet, &image).unwrap();
        let mut mesh = cube();
        for vertex in mesh
            .parts
            .iter_mut()
            .flat_map(|part| &mut part.triangles)
            .flat_map(|t| &mut t.vertices)
        {
            vertex.position[2] -= 0.25;
        }
        let differences = compare(&mesh, &views);
        let left = &differences[0];
        assert_eq!(left.overlap, 0.6);
        assert!(left.too_big.contains("bottom"));
        assert!(left.too_small.contains("top"));
        assert!(left.picture.pixels().any(|&p| p == MISSING));
        assert_eq!(differences[2].overlap, 1.0);
    }

    #[test]
    fn entirely_missing_mesh_reports_the_whole_view() {
        let (sheet, image) = fixture(BG);
        let views = SheetViews::new(&sheet, &image).unwrap();
        for difference in compare(&Mesh { parts: vec![] }, &views) {
            assert_eq!(difference.overlap, 0.0);
            assert_eq!(difference.too_small, "across the view");
        }
    }

    #[test]
    fn sheet_refuses_invalid_scale_and_crop() {
        let (mut sheet, image) = fixture(BG);
        sheet.scale = f32::NAN;
        assert!(
            SheetViews::new(&sheet, &image)
                .unwrap_err()
                .contains("scale")
        );
        sheet.scale = 1.0 / SIDE as f32;
        sheet.views.insert(View::Front, [u32::MAX, 0, SIDE, SIDE]);
        assert!(
            SheetViews::new(&sheet, &image)
                .unwrap_err()
                .contains("Front")
        );
        sheet.views.remove(&View::Front);
        assert!(
            SheetViews::new(&sheet, &image)
                .unwrap_err()
                .contains("missing")
        );
    }

    fn quad(positions: [[f32; 3]; 4], uv: [f32; 2], normal: [f32; 3]) -> [Triangle; 2] {
        let [u, v] = uv;
        let uv = [[u, v], [u + 0.25, v], [u + 0.25, v + 0.25], [u, v + 0.25]];
        [[0, 1, 2], [0, 2, 3]].map(|indices| Triangle {
            vertices: indices.map(|i| Vertex {
                position: positions[i],
                normal,
                uv: uv[i],
                ..Vertex::default()
            }),
            material: "paint".into(),
        })
    }

    fn planes(triangles: Vec<Triangle>) -> Mesh {
        Mesh {
            parts: vec![Part {
                info: asset_flow::Part {
                    name: "planes".into(),
                    role: asset_flow::Role::Body,
                    pivot: [0.0; 3],
                },
                triangles,
            }],
        }
    }

    #[test]
    fn paint_uses_visible_surfaces_and_grows_padding_around_each_island() {
        let (sheet, image) = fixture(BG);
        let views = SheetViews::new(&sheet, &image).unwrap();
        let square = |z| {
            [
                [-0.5, -0.5, z],
                [0.5, -0.5, z],
                [0.5, 0.5, z],
                [-0.5, 0.5, z],
            ]
        };
        let mesh = planes(
            quad(square(0.1), [0.125; 2], [0.0, 0.0, 1.0])
                .into_iter()
                .chain(quad(square(-0.1), [0.625; 2], [0.0, 0.0, 1.0]))
                .collect(),
        );
        let atlas = paint(&mesh, &views, 32);
        assert_eq!(*atlas.get_pixel(8, 8), GREEN);
        assert_eq!(*atlas.get_pixel(24, 24), views.average);
        assert_eq!(*atlas.get_pixel(3, 8), GREEN);
        assert_eq!(atlas.get_pixel(0, 0)[3], 0);
    }

    #[test]
    fn paint_blends_equal_angles_across_a_split_quad() {
        let (sheet, image) = fixture(BG);
        let views = SheetViews::new(&sheet, &image).unwrap();
        let normal = normalize([1.0, 0.0, 1.0]);
        let mesh = planes(
            quad(
                [
                    [-0.5, -0.5, 0.5],
                    [0.5, -0.5, -0.5],
                    [0.5, 0.5, -0.5],
                    [-0.5, 0.5, 0.5],
                ],
                [0.125; 2],
                normal,
            )
            .into(),
        );
        let atlas = paint(&mesh, &views, 32);
        for (x, y) in [(7, 8), (8, 8), (8, 7)] {
            assert_eq!(*atlas.get_pixel(x, y), Rgba([115, 115, 30, 255]));
        }
    }

    #[test]
    fn colour_filtering_respects_an_interior_depth_edge() {
        let (sheet, mut image) = fixture(BG);
        let [x, y, w, h] = sheet.views[&View::Top];
        let blue = Rgba([30, 30, 200, 255]);
        for v in y..y + h {
            for u in x + 9..x + w {
                image.put_pixel(u, v, blue);
            }
        }
        let views = SheetViews::new(&sheet, &image).unwrap();
        let square = |left, z| {
            [
                [left, -0.5, z],
                [0.5, -0.5, z],
                [0.5, 0.5, z],
                [left, 0.5, z],
            ]
        };
        let up = [0.0, 0.0, 1.0];
        let mesh = planes(
            quad(square(0.07, 0.1), [0.125; 2], up)
                .into_iter()
                .chain(quad(square(-0.5, -0.1), [0.625; 2], up))
                .collect(),
        );
        let differences = compare(&mesh, &views);
        let top = &differences[2];
        assert_eq!(top.overlap, 1.0);
        assert_eq!(*top.picture.get_pixel(10, 11), MATCH_EDGE);
        assert_eq!(*top.picture.get_pixel(14, 11), MATCH);
        let atlas = paint(&mesh, &views, 32);
        assert_eq!(*atlas.get_pixel(24, 24), blue);
        assert_eq!(*atlas.get_pixel(25, 24), views.average);
    }
}
