//! What the disc's own weather is, read from this machine's tag tree.
use tags::repo::{Body, Node, TagRepo, TagSource, Value};

fn f(b: &[u8], at: usize) -> f32 {
    f32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

fn child<'a>(nodes: &'a [Node], of: &Node, at: u32) -> Option<&'a Node> {
    of.fields.iter().find_map(|(o, v)| match v {
        Value::Block(n) if *o == at => nodes.get(*n as usize),
        _ => None,
    })
}

fn the_discs_weather() {
    let root = content::store::default_data_root().join("tags");
    let mut repo = TagRepo::open(root).unwrap();
    for key in repo.keys() {
        if key.group.0 != *b"weat" {
            continue;
        }
        let Some(tag) = repo.read(&key).unwrap() else { continue };
        let Body::Tree(tree) = &tag.body else { println!("{key}: alias"); continue };
        println!("== {key} raws {:?}", tree.raws.iter().map(|r| r.len).collect::<Vec<_>>());
        for (i, n) in tree.nodes.iter().enumerate() {
            println!("node {i} count {} size {:#x}", n.count, n.size);
            for (at, v) in &n.fields {
                println!("   +{at:#x} {v:?}");
            }
            for w in 0..n.bytes.len() / 4 {
                let v = f(&n.bytes, w * 4);
                let u = u32::from_le_bytes(n.bytes[w * 4..w * 4 + 4].try_into().unwrap());
                if u != 0 {
                    print!(" {:#x}:{}", w * 4, if v.abs() > 1e-6 && v.abs() < 1e7 { format!("{v:.4}") } else { format!("{u:#x}") });
                }
            }
            println!();
        }
    }
}

fn the_discs_dry_places() {
    let root = content::store::default_data_root().join("tags");
    let mut repo = TagRepo::open(root).unwrap();
    for key in repo.keys() {
        if key.group.0 != *b"sbsp" {
            continue;
        }
        let Ok(Some(tag)) = repo.read(&key) else { continue };
        let Body::Tree(tree) = &tag.body else { continue };
        let root = &tree.nodes[0];
        let Some(palette) = child(&tree.nodes, root, 0x84) else { continue };
        if palette.count == 0 {
            continue;
        }
        let named: Vec<String> = palette.fields.iter().map(|(at, v)| format!("{at:#x} {v:?}")).collect();
        let clusters = child(&tree.nodes, root, 0x9c).unwrap();
        let wet: Vec<i16> = clusters.bytes.chunks_exact(0xb0).map(|c| i16::from_le_bytes([c[0x76], c[0x77]])).collect();
        println!("== {key}\n palette {} {named:?}\n {:?}\n clusters {wet:?}", palette.count, &palette.bytes[..0x88.min(palette.bytes.len())]);
        if let Some(poly) = child(&tree.nodes, root, 0x8c) {
            let planes: Vec<u32> = (0..poly.count).map(|i| child(&tree.nodes, poly, i * 0x18 + 0x10).map_or(0, |n| n.count)).collect();
            println!(" polyhedra {} planes {planes:?}", poly.count);
            for (i, p) in poly.bytes.chunks_exact(0x18).take(2).enumerate() {
                println!("  sphere {:?}", [0, 4, 8, 12].map(|a| f(p, a)));
                if let Some(n) = child(&tree.nodes, poly, i as u32 * 0x18 + 0x10) {
                    for q in n.bytes.chunks_exact(0x10) {
                        println!("   {:?}", [0, 4, 8, 12].map(|a| f(q, a)));
                    }
                }
            }
        }
    }
}

fn main() {
    the_discs_weather();
    the_discs_dry_places();
}
