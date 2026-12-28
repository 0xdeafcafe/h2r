//! The Try it grid as a one-bay map. The block-out supplies both the faces and
//! their collision. Only the player dimensions come from the caller's map.

use blockout_build::{Brush, Form, Starter};
use content_kit::stage::brushed::{Brushed, Material, Picture};
use content_kit::stage::layout::{Dome, Light};
use content_kit::stage::texture::{Image, Rgba};
use content_kit::stage::{Layout, Player, sky};
use forge_shapes::Shape;

use crate::spot::BOARDS;
use crate::{Colours, Kind, SPOT, grid};

/// How far to each side of the start's line the targets stand. A shot is
/// taken from the start; a vehicle, up to a tank, drives between them.
fn aside(driven: bool) -> f32 {
    if driven { 3.0 } else { 1.5 }
}

/// `driven` leaves a vehicle a lane between the targets.
pub(crate) fn build(player: Player, driven: bool, colours: Colours) -> Result<(Layout, Brushed), String> {
    let template = starter_map::Template::named("range").map_err(|e| e.to_string())?;
    let mut layout = template.lit_layout(player).map_err(|e| e.to_string())?;
    let bay = &mut layout.bays[0];
    bay.origin = SPOT.at;
    bay.subject.point = SPOT.at;
    bay.spawn.point = SPOT.stand(Kind::Fire);
    bay.spawn.facing = SPOT.yaw().to_radians();
    // edit_scenario also makes a starting location of every camera.
    bay.cameras.clear();
    bay.light = Light::Flat;
    layout.floor.size = 128.0;
    layout.floor.label_every = grid::MAJOR.step;
    layout.dome = Some(dome(colours));
    layout.check().map_err(|e| e.to_string())?;

    let mut doc = template.structure.ok_or("The range template has no structure")?;
    doc.materials.clear();
    doc.brushes = brushes(layout.bays[0].spawn.point[0], aside(driven));
    let starter = Starter::builtin().map_err(|e| e.to_string())?;
    let built = blockout_build::build(&doc, &starter).map_err(|e| e.to_string())?;
    if !built.report.problems.is_empty() {
        return Err(format!("Grid collision failed its check: {}", built.report.problems.join(", ")));
    }

    let mut brushed = built.brushed;
    brushed.materials = vec![picture("preview_grid", tile(colours)), picture("target", target(colours))];
    // The builder projects dev UVs along the dominant axis in world space.
    // Keep that projection across joins, with one tile per heavy line.
    let scale = starter.repeat("dev") as f32 / grid::MAJOR.step;
    for (i, face) in brushed.mesh.faces.iter_mut().enumerate() {
        let brush = &doc.brushes[built.owners[i].brush];
        if brush.kind.as_deref() == Some("target") && face.normal[0].abs() > 0.99 {
            brushed.material[i] = 1;
            let [_, [lo, hi], [bottom, top]] = brush.bounds();
            for (uv, &[_, y, z]) in face.uvs.iter_mut().zip(&face.points) {
                *uv = [(y - lo) / (hi - lo), (top - z) / (top - bottom)];
            }
        } else {
            for uv in &mut face.uvs {
                *uv = uv.map(|v| v * scale);
            }
        }
    }
    brushed.check().map_err(|e| e.to_string())?;
    Ok((layout, brushed))
}

fn brush(id: &str, shape: Shape, at: [f32; 3], size: [u16; 3]) -> Brush {
    Brush {
        id: id.into(),
        kind: None,
        shape,
        size,
        param: 0,
        at,
        yaw: 0.0,
        form: Form::Structure,
        faces: Default::default(),
        group: None,
    }
}

fn brushes(start: f32, aside: f32) -> Vec<Brush> {
    // Spot's ramp rises 3.464 over 6. Brush dimensions are hundredths,
    // so trim a 4.33 rise over 7.5 at x = 20 before laying the floor.
    let mut trim = brush("trim-ramp", Shape::Block, [20.0, 3.0, -1.0], [200, 800, 600]);
    trim.form = Form::Cut;
    let mut out = vec![brush("ramp", Shape::Ramp, [14.0, 4.0, 0.0], [750, 600, 433]), trim];

    // 80 by 60, each plate within the 20.48 unit limit. Keep the start
    // and the centres of both driving lanes off the longitudinal joins.
    for x in [-16, 4, 24, 44] {
        for y in [-30, -10, 10] {
            out.push(brush(&format!("floor-{x}-{y}"), Shape::FloorPlate, [x as f32, y as f32, -1.0], [2000, 2000, 100]));
        }
    }
    out.push(brush("slope", Shape::Ramp, [6.25, -12.0, 0.0], [1875, 800, 500]));
    out.push(brush("deck", Shape::Block, [25.0, -12.0, 0.0], [900, 800, 500]));
    out.push(brush("wall", Shape::Wall, [46.0, -8.0, 0.0], [50, 1600, 500]));

    // A separate lane outside the ramp, rising and falling on each bump.
    for (i, height) in [10, 16, 24].into_iter().enumerate() {
        let x = 4.0 + 4.0 * i as f32;
        let size = [80, 500, height];
        out.push(brush(&format!("up-{i}"), Shape::Ramp, [x, 13.0, 0.0], size));
        let mut down = brush(&format!("down-{i}"), Shape::Ramp, [x + 0.8, 13.0, 0.0], size);
        down.yaw = 180.0;
        out.push(down);
    }
    for (i, far) in BOARDS.into_iter().enumerate() {
        let y = if i % 2 == 0 { -aside } else { aside } - 0.5;
        let mut board = brush(&format!("board-{i}"), Shape::Block, [start + f32::from(far), y, 0.0], [10, 100, 120]);
        board.kind = Some("target".into());
        out.push(board);
    }
    out
}

fn picture(name: &str, image: Image) -> Material {
    Material::Picture(Picture { name: name.into(), image, cut_out: false })
}

fn colour(palette: Colours, strength: f32) -> [f32; 3] {
    std::array::from_fn(|i| palette.wall[i] + palette.floor[i] * strength)
}

fn rgba(palette: Colours, strength: f32) -> Rgba {
    let [r, g, b] = colour(palette, strength).map(|c| (c * 255.0).round() as u8);
    [r, g, b, 255]
}

/// The shader's grid at full strength. In the map the footprint is a
/// texel and the game's texture filtering thins the lines with distance.
fn tile(colours: Colours) -> Image {
    const SIDE: u32 = 512;
    let mut image = Image::new(SIDE, SIDE, rgba(colours, grid::FLOOR));
    let coverage = |lines: grid::Lines| -> [f32; SIDE as usize] {
        let step = lines.step / grid::MAJOR.step * SIDE as f32;
        std::array::from_fn(|i| {
            let at = (i as f32 + 0.5) / step;
            let distance = (at - at.round()).abs() * step;
            let t = ((distance - 0.5) / lines.width).clamp(0.0, 1.0);
            lines.strength * (1.0 - t * t * (3.0 - 2.0 * t))
        })
    };
    let fine = coverage(grid::FINE);
    let major = coverage(grid::MAJOR);
    for y in 0..SIDE as usize {
        for x in 0..SIDE as usize {
            let ink = fine[x].max(fine[y]) + major[x].max(major[y]);
            image.set(x as u32, y as u32, rgba(colours, grid::FLOOR + ink));
        }
    }
    image
}

/// Concentric marks in the grid's two line colours, one per board.
fn target(colours: Colours) -> Image {
    let mut image = Image::new(128, 128, rgba(colours, grid::FLOOR + grid::FINE.strength));
    let ink = rgba(colours, grid::FLOOR + grid::FINE.strength + grid::MAJOR.strength);
    for y in 0..image.height {
        for x in 0..image.width {
            let radius = (x as f32 - 63.5).hypot((y as f32 - 63.5) * 1.2);
            if radius < 10.0 || (24.0..30.0).contains(&radius) || (46.0..52.0).contains(&radius) {
                image.set(x, y, ink);
            }
        }
    }
    image
}

fn dome(colours: Colours) -> Dome {
    let mut image = Image::new(512, 256, rgba(colours, 0.0));
    for y in 0..image.height {
        let (_, elevation) = sky::angles(0.0, (y as f32 + 0.5) / image.height as f32);
        let ray_z = elevation.to_radians().sin();
        let row = rgba(colours, grid::GLOW * (-ray_z.abs() * grid::FALLOFF).exp());
        for x in 0..image.width {
            image.set(x, y, row);
        }
    }
    Dome { picture: image.into(), sky: None, haze: colour(colours, grid::GLOW), fog: None, beyond: None }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LIFT, Part};

    const PLAYER: Player = Player { height: 0.7, radius: 0.2 };
    const COLOURS: Colours = Colours { floor: [0.3, 0.7, 1.0], wall: [0.02, 0.05, 0.1] };

    #[test]
    fn one_start_facing_down_the_grid() {
        let (layout, course) = build(PLAYER, false, COLOURS).unwrap();
        assert_eq!(layout.player, PLAYER);
        assert_eq!(layout.bays.len(), 1);
        let bay = &layout.bays[0];
        assert_eq!(bay.origin, [0.0; 3]);
        assert_eq!(bay.spawn.point, [-8.0, 0.0, LIFT]);
        assert_eq!(bay.spawn.facing, 0.0);
        assert!(bay.cameras.is_empty());
        assert!(course.collision.leaf_at(bay.spawn.point).is_some());
        assert!(course.collision.leaf_at([-8.0, 0.0, -0.02]).is_none());

        let sky = &layout.dome.as_ref().unwrap().picture;
        assert_eq!(sky.width, 2 * sky.height);
        assert_eq!(sky.get(0, 0), rgba(COLOURS, 0.0));
        assert!(sky.get(0, sky.height / 2)[2] > sky.get(0, 0)[2]);
        let [Material::Picture(grid), Material::Picture(_)] = course.materials.as_slice() else {
            panic!("the grid and boards need only their own pictures");
        };
        let blue = |x| grid.image.get(x, 25)[2];
        assert!(blue(0) > blue(51) && blue(51) > blue(25));
        assert_eq!(blue(0), blue(grid.image.width - 1));
        assert_eq!(course.material.iter().filter(|&&m| m == 1).count(), BOARDS.len() * 2);
    }

    /// A tank is wider than the two units between the targets a weapon is
    /// fired at.
    #[test]
    fn a_vehicle_has_a_lane_between_the_targets() {
        let (_, course) = build(PLAYER, true, COLOURS).unwrap();
        for far in BOARDS {
            let x = -8.0 + f32::from(far) + 0.05;
            for y in [-2.4, -1.5, 0.0, 1.5, 2.4] {
                assert!(course.collision.leaf_at([x, y, 0.6]).is_some(), "blocked at {x}, {y}");
            }
        }
        assert!(course.collision.leaf_at([-2.95, -3.0, 0.6]).is_none(), "the nearest target stands beside it");
    }

    #[test]
    fn the_driving_surfaces_and_boards_are_solid() {
        let (_, course) = build(PLAYER, false, COLOURS).unwrap();
        let open = |p| course.collision.leaf_at(p).is_some();
        let surface = |x, y, z: f32| {
            assert!(open([x, y, z + 0.02]), "blocked above {x}, {y}, {z}");
            assert!(!open([x, y, z - 0.02]), "no support at {x}, {y}, {z}");
        };
        for part in Part::ALL {
            let pose = SPOT.pose(part).unwrap();
            assert!(open(pose.pos), "{part:?}");
            let [x, y, z] = std::array::from_fn(|i| pose.pos[i] - LIFT * pose.up[i]);
            surface(x, y, z);
        }
        surface(0.0, 0.0, 0.0);
        surface(17.0, 7.0, 1.732);
        assert!(course.mesh.faces.iter().flat_map(|f| &f.points).any(|&[x, y, z]| {
            x == 20.0 && y == 4.0 && (z - 3.464).abs() < 1e-5
        }));
        surface(20.1, 7.0, 0.0);
        surface(33.9, -8.0, 5.0);
        surface(34.1, -8.0, 0.0);
        surface(8.4, 15.0, 0.08);
        surface(9.2, 15.0, 0.08);
        surface(46.25, 0.0, 5.0);
        for (i, far) in BOARDS.into_iter().enumerate() {
            let x = -8.0 + f32::from(far);
            let y = if i % 2 == 0 { -1.5 } else { 1.5 };
            assert!(open([x - 0.05, y, 0.6]));
            assert!(!open([x + 0.05, y, 0.6]));
            assert!(open([x + 0.15, y, 0.6]));
            surface(x + 0.05, y, 1.2);
        }
    }
}
