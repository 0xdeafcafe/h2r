//! [`closure`]: references, and a structure BSP's `wgeo` companion.
use super::*;

/// Tags by key, each naming the keys it is given.
struct Mem(Vec<(TagKey, Vec<TagKey>)>);

impl TagSource for Mem {
    fn keys(&self) -> Vec<TagKey> {
        self.0.iter().map(|(k, _)| k.clone()).collect()
    }

    fn read(&mut self, key: &TagKey) -> Result<Option<LooseTag>> {
        Ok(self.0.iter().find(|(k, _)| k == key).map(|(k, refs)| LooseTag {
            key: k.clone(),
            body: Body::Tree(Tree {
                nodes: vec![Node {
                    bytes: vec![0; 16 * refs.len().max(1)],
                    count: 1,
                    size: (16 * refs.len().max(1)) as u32,
                    align: 4,
                    fields: refs.iter().enumerate().map(|(i, r)| (16 * i as u32, Value::Ref(r.clone()))).collect(),
                }],
                ..Tree::default()
            }),
        }))
    }

    fn raw(&mut self, _: &RawRes) -> Result<Vec<u8>> {
        Ok(Vec::new())
    }

    fn groups(&self) -> Vec<map::TagGroup> {
        Vec::new()
    }
}

fn k(g: &[u8; 4], path: &str) -> TagKey {
    TagKey::new(FourCC(*g), path)
}

/// A BSP's `wgeo` tag, which no field names, is reached from the BSP at
/// its path; a BSP without one is no missing key; a named key the source
/// lacks still is.
#[test]
fn a_structure_brings_its_wgeo_and_a_missing_one_is_no_gap() {
    let (scnr, wide, narrow) = (k(b"scnr", "s"), k(b"sbsp", "levels\\wide"), k(b"sbsp", "levels\\narrow"));
    let gone = k(b"bitm", "gone");
    let mut src = Mem(vec![
        (scnr.clone(), vec![wide.clone(), narrow.clone(), gone.clone()]),
        (wide.clone(), Vec::new()),
        (narrow.clone(), Vec::new()),
        (k(b"wgeo", "levels\\wide"), Vec::new()),
        (k(b"wgeo", "levels\\elsewhere"), Vec::new()),
    ]);
    let c = closure(&mut src, std::slice::from_ref(&scnr)).unwrap();
    let got: Vec<&TagKey> = c.tags.iter().map(|t| &t.key).collect();
    assert_eq!(got, [&scnr, &wide, &narrow, &k(b"wgeo", "levels\\wide")]);
    assert_eq!(c.missing.len(), 1);
    assert_eq!(c.missing.get(&gone), Some(&scnr));
    assert_eq!(companion(&wide), Some(k(b"wgeo", "levels\\wide")));
    assert_eq!(companion(&scnr), None);
}
