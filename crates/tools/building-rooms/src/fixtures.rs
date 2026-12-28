//! An invented level for the tests. Nothing here is from a disc.

use building_kit::geom::{Transform, Vec3, cross, normalize, sub};
use building_kit::structure::{Corner, Face, Material, Part, Structure};
use building_kit::{Library, ModuleId, Settings, Style, Target};

use crate::doc::{Building, Placed};

pub fn style() -> Style {
    Style::new("invented", "Invented", &["invented"], &[])
}

fn quad(out: &mut Structure, p: [Vec3; 4]) {
    let normal = normalize(cross(sub(p[1], p[0]), sub(p[2], p[0])));
    let corner = |p: Vec3| Corner {
        position: p,
        normal,
        uv: if normal[2].abs() > 0.5 { [p[0], p[1]] } else { [p[0] + p[1], p[2]] },
    };
    for t in [[p[0], p[1], p[2]], [p[0], p[2], p[3]]] {
        out.faces.push(Face {
            corners: t.map(corner),
            material: 0,
            part: Part::Room(0),
        });
    }
}

/// A closed room 8 by 6 and 4 high, seen from inside.
pub fn library() -> Library {
    let mut s = Structure {
        level: "invented".into(),
        materials: vec![Material::new("plain_stone", false)],
        ..Structure::default()
    };
    let ([x, y, z], o) = ([8.0, 6.0, 4.0], 0.0);
    quad(&mut s, [[o, o, o], [x, o, o], [x, y, o], [o, y, o]]);
    quad(&mut s, [[o, o, z], [o, y, z], [x, y, z], [x, o, z]]);
    quad(&mut s, [[x, o, o], [o, o, o], [o, o, z], [x, o, z]]);
    quad(&mut s, [[o, y, o], [x, y, o], [x, y, z], [o, y, z]]);
    quad(&mut s, [[o, o, o], [o, y, o], [o, y, z], [o, o, z]]);
    quad(&mut s, [[x, y, o], [x, o, o], [x, o, z], [x, y, z]]);
    Library::read(&style(), &[s], &Settings::default()).expect("the room is read")
}

/// A building of one room with the room's floor in it.
pub fn begun(library: &Library) -> Building {
    let mut b = Building::new("invented");
    b.rooms[0].middle = [4.0, 3.0];
    b.rooms[0].size = [9.0, 7.0, 5.0];
    let lowest = library.modules.iter().min_by(|a, b| {
        let top = |m: &building_kit::Module| m.placed.point(m.bounds[1])[2];
        top(a).total_cmp(&top(b))
    });
    let first = lowest.expect("the room has pieces");
    let (id, room) = (b.number(), Some(b.rooms[0].id));
    b.pieces.push(Placed {
        id,
        module: first.id.clone(),
        at: first.placed,
        room,
        grade: None,
        filled: false,
        twin: None,
    });
    b
}

/// What the level had at an edge, and where.
pub fn had(target: &Target) -> (ModuleId, Transform) {
    target.had.clone().expect("the level had a neighbour there")
}
