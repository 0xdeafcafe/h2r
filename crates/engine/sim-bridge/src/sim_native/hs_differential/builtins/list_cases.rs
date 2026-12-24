//! The two evaluators that build an object list from what they find. Every
//! case lays out the whole of what it reads, so the cases hold in any order.
use super::{BODIES, BODY_SIZE, Case, WORLD, World, word};

/// The game engine the list is taken from, placed so that the fields read
/// (`+0xc14` on) fall in free room at the top of the world region.
const ENGINE: u32 = WORLD + 0xff00 - 0xc14;
const GAME_ENGINE: u32 = 0x004e_9ae8;
const ENGINE_MODES: u32 = 0x0055_e4d0;

type Pokes = Vec<(u32, Vec<u8>)>;

pub(super) fn cases(w: &World, game: (u32, u16, u8, u16), cases: &mut Vec<Case>) {
    let objects = w.objects;
    let mut case = |evaluate: u32, arguments: &[u32], pokes: Pokes| {
        cases.push(Case {
            evaluate,
            arguments: arguments.to_vec(),
            game,
            pokes,
        })
    };

    // game_engine_get_game_object_list: a mode with no entry, and counts.
    for (entry, count) in [(0u32, 3u32), (1, 0), (1, 1), (1, 3), (1, u32::MAX)] {
        let mut pokes = vec![
            word(GAME_ENGINE, ENGINE),
            word(ENGINE + 0xc14, 2),
            word(ENGINE_MODES + 8, entry),
            word(ENGINE + 0xc18, count),
        ];
        for (i, object) in objects.into_iter().enumerate() {
            pokes.push(word(ENGINE + 0xc1c + i as u32 * 0x10, object));
        }
        case(0x002a_29b0, &[], pokes);
    }

    // object_list_children_by_definition: each shape of the tree under
    // object 0, objects 1 and 2 matching in turn.
    let none = u32::MAX;
    // The (sibling, child) links of objects 0, 1 and 2.
    for links in [
        [(none, none), (none, none), (none, none)],
        [(none, objects[1]), (none, none), (none, none)],
        [(none, objects[1]), (objects[2], none), (none, none)],
        [(none, objects[1]), (none, objects[2]), (none, none)],
    ] {
        let mut pokes = Vec::new();
        for (i, (sibling, child)) in links.into_iter().enumerate() {
            let body = BODIES + i as u32 * BODY_SIZE;
            pokes.extend([
                word(body, [10, 11, 12][i]),
                word(body + 0xc, sibling),
                word(body + 0x10, child),
            ]);
        }
        for definition in [none, 11, 12, 13] {
            case(0x002a_b980, &[objects[0], definition], pokes.clone());
        }
    }
    case(0x002a_b980, &[none, 11], Vec::new());
}
