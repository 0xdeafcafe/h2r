use super::*;

const DONOR: TagId = TagId(0xe100_0001);

fn bones(n: usize) -> Vec<Node> {
    (0..n)
        .map(|i| Node {
            name: format!("bone_{i}"),
            next_sibling: -1,
            first_child: if i + 1 < n { i as i16 + 1 } else { -1 },
            parent: i as i16 - 1,
            translation: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            distance_from_parent: 0.0,
        })
        .collect()
}

fn word(b: &Block, at: usize) -> i16 {
    i16::from_le_bytes([b.bytes[at], b.bytes[at + 1]])
}

#[test]
fn a_model_with_no_graph_gets_one_with_its_bones_and_no_clips() {
    let made = graph(&bones(3), None).unwrap();
    assert_eq!(made.bytes.len(), SIZE);
    let (n, rows) = list(&made, NODES.0).unwrap();
    assert_eq!((n, word(rows, 0x20 + 8), word(rows, 0x40 + 6)), (3, 0, -1));
    assert_eq!(made.fixups.len(), 1);
    assert!(graph(&[], None).is_err());
}

#[test]
fn added_bones_inherit_the_donors_clips() {
    let mut donor = graph(&bones(33), None).unwrap();
    let mut rows = Block::zeroed(2 * SUSPENSION.1);
    rows.put_u16(ROW_GRAPH, u16::MAX).put_u16(6, 7).put_u16(SUSPENSION.1 + ROW_GRAPH, 0);
    donor.block(SUSPENSION.0, 2, rows);
    let mut further = Block::zeroed(INHERITANCE.1);
    further.tag_ref(0, TagId(0xe200_0002));
    donor.block(INHERITANCE.0, 1, further);

    let made = graph(&bones(35), Some((DONOR, &donor))).unwrap();
    assert_eq!(count(&made, NODES.0), 35);
    let (n, inherited) = list(&made, INHERITANCE.0).unwrap();
    assert_eq!((n, inherited.tag_at(0), inherited.tag_at(0x20)), (2, Some(DONOR), Some(TagId(0xe200_0002))));
    let (n, map) = list(inherited, BONE_MAP).unwrap();
    assert_eq!((n, word(map, 0), word(map, 64)), (33, 0, 32));
    let (n, reached) = list(inherited, BONE_MASK).unwrap();
    assert_eq!((n, &reached.bytes[..]), (2, &[0xff, 0xff, 0xff, 0xff, 1, 0, 0, 0][..]));
    // The donor's own clip is in the first graph inherited, and the one it
    // inherits in the second.
    let (n, rows) = list(&made, SUSPENSION.0).unwrap();
    assert_eq!((n, word(rows, ROW_GRAPH), word(rows, 6), word(rows, SUSPENSION.1 + ROW_GRAPH)), (2, 0, 7, 1));
}

#[test]
fn a_model_that_leaves_bones_out_is_refused() {
    let donor = graph(&bones(4), None).unwrap();
    let why = graph(&bones(3), Some((DONOR, &donor))).unwrap_err().to_string();
    assert!(why.contains("has 4 bones and the model 3"), "{why}");
    assert!(Motion { id: DONOR, graph: Some(&donor) }.fits(4));
    assert!(!Motion { id: DONOR, graph: Some(&donor) }.fits(5));
    assert!(Motion { id: DONOR, graph: None }.fits(5));
}
