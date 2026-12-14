//! [`to_xbox_shader`] and [`nearest_template`] on invented templates and
//! shaders: one test per [`How`] and per refusal.
use crate::import_shaders::{How, STEM, nearest_template, template, to_xbox_shader};
use map::FourCC;
use tags::repo::{Body, LooseTag, Node, Region, TagKey, TagSource, Tree, Value};

fn four(s: &str) -> FourCC {
    s.parse().unwrap()
}
fn key(group: &str, path: &str) -> TagKey {
    TagKey::new(four(group), path)
}
fn spas(name: &str) -> TagKey {
    key("spas", &format!("invented\\{name}"))
}
fn bitmap(name: &str) -> TagKey {
    key("bitm", &format!("invented\\{name}"))
}
fn shader_key() -> TagKey {
    key("shad", "invented\\shader")
}
fn vista_key() -> TagKey {
    key("stem", "invented\\vista template")
}
fn xbox_key() -> TagKey {
    key("stem", "invented\\xbox template")
}

/// A binding: target, lane, source.
fn bind(target: u16, lane: u8, source: u8) -> [u8; 4] {
    let t = target.to_le_bytes();
    [t[0], t[1], lane, source]
}

/// The packed range of `count` elements from `start`.
fn packed(start: usize, count: usize) -> u16 {
    (start as u16) | ((count as u16) << 9)
}

/// One template implementation's bindings: bitmaps, colours, vectors.
#[derive(Default, Clone)]
struct Imp {
    b: Vec<[u8; 4]>,
    c: Vec<[u8; 4]>,
    v: Vec<[u8; 4]>,
}

/// Nodes of a tree under construction.
#[derive(Default)]
struct Nodes(Vec<Node>);

impl Nodes {
    fn add(&mut self, bytes: Vec<u8>, size: u32, fields: Vec<(u32, Value)>) -> u32 {
        let count = bytes.len() as u32 / size;
        self.0.push(Node {
            bytes,
            count,
            size,
            align: 4,
            fields,
        });
        self.0.len() as u32 - 1
    }

    /// The block at `at` of `parent` made `child`.
    fn link(&mut self, parent: u32, at: u32, child: u32) {
        let count = self.0[child as usize].count;
        let p = &mut self.0[parent as usize];
        p.bytes[at as usize..at as usize + 4].copy_from_slice(&count.to_le_bytes());
        p.fields.push((at, Value::Block(child)));
        p.fields.sort_by_key(|f| f.0);
    }

    /// A block of `bytes` at `at` of `parent`, unless empty.
    fn block(&mut self, parent: u32, at: u32, bytes: Vec<u8>, size: u32, fields: Vec<(u32, Value)>) {
        if bytes.is_empty() {
            return;
        }
        let c = self.add(bytes, size, fields);
        self.link(parent, at, c);
    }

    fn tag(self, key: TagKey) -> LooseTag {
        LooseTag {
            key,
            body: Body::Tree(Tree {
                region: Region::Metadata,
                nodes: self.0,
                raws: Vec::new(),
                losses: Vec::new(),
                format: Default::default(),
            }),
        }
    }
}

/// A template of `passes`: each its `spas` and implementations. One LOD,
/// one layer naming every pass.
fn stem(key: TagKey, passes: &[(TagKey, Vec<Imp>)]) -> LooseTag {
    let (mut bindings, mut imps, mut pass_bytes): (Vec<u8>, Vec<u8>, Vec<u8>) = (Vec::new(), Vec::new(), Vec::new());
    let mut pass_fields: Vec<(u32, Value)> = Vec::new();
    for (pi, (spas, list)) in passes.iter().enumerate() {
        let first = imps.len() / 6;
        for imp in list {
            for kind in [&imp.b, &imp.c, &imp.v] {
                let start = bindings.len() / 4;
                for b in kind {
                    bindings.extend_from_slice(b);
                }
                imps.extend_from_slice(&packed(start, kind.len()).to_le_bytes());
            }
        }
        let mut p = vec![0u8; 0xa];
        p[0..4].copy_from_slice(&spas.group.as_u32().to_le_bytes());
        p[8..10].copy_from_slice(&packed(first, list.len()).to_le_bytes());
        pass_fields.push(((pi * 0xa + 4) as u32, Value::Ref(spas.clone())));
        pass_bytes.extend(p);
    }
    let mut n = Nodes::default();
    let root = n.add(vec![0; 0x60], 0x60, Vec::new());
    let pp = n.add(vec![0; 0x28], 0x28, Vec::new());
    n.link(root, 0x58, pp);
    let mut lod = vec![0u8; 0xa];
    lod[0..2].copy_from_slice(&packed(0, 1).to_le_bytes());
    n.block(pp, 0, lod, 0xa, Vec::new());
    n.block(pp, 8, packed(0, passes.len()).to_le_bytes().to_vec(), 2, Vec::new());
    n.block(pp, 0x10, pass_bytes, 0xa, pass_fields);
    n.block(pp, 0x18, imps, 6, Vec::new());
    n.block(pp, 0x20, bindings, 4, Vec::new());
    n.tag(key)
}

/// An invented shader's parts.
#[derive(Default, Clone)]
struct Shad {
    bitmaps: Vec<Option<TagKey>>,
    colours: Vec<u32>,
    vectors: Vec<u32>,
    /// Implementations: bitmap, render-state, stage-state, colour and
    /// vector animation ranges.
    imps: Vec<[u16; 5]>,
    anims: Vec<[u8; 4]>,
    /// Parameter bitmaps: the bitmap index.
    params: Vec<i16>,
}

/// A shader on `template`, Xbox layout.
fn shader(template: &TagKey, s: &Shad) -> LooseTag {
    let mut n = Nodes::default();
    let mut root = vec![0u8; 0x54];
    root[0..4].copy_from_slice(&STEM.as_u32().to_le_bytes());
    let r = n.add(root, 0x54, vec![(4, Value::Ref(template.clone()))]);
    let pp = n.add(vec![0; 0x7c], 0x7c, vec![(0, Value::Ref(template.clone()))]);
    n.link(r, 0x20, pp);
    let (mut bytes, mut fields): (Vec<u8>, Vec<(u32, Value)>) = (Vec::new(), Vec::new());
    for (i, b) in s.bitmaps.iter().enumerate() {
        match b {
            Some(k) => {
                bytes.extend([0; 4]);
                fields.push(((i * 0xc) as u32, Value::Ref(k.clone())));
            }
            None => bytes.extend([0xff; 4]),
        }
        bytes.extend(0u32.to_le_bytes());
        bytes.extend((i as f32).to_le_bytes());
    }
    n.block(pp, 4, bytes, 0xc, fields);
    n.block(pp, 0xc, s.colours.iter().flat_map(|c| c.to_le_bytes()).collect(), 4, Vec::new());
    n.block(pp, 0x14, s.vectors.iter().flat_map(|v| [*v; 4].map(u32::to_le_bytes).concat()).collect(), 0x10, Vec::new());
    if !s.anims.is_empty() {
        n.block(pp, 0x1c, vec![1, 0, 0, 0, 0, 2], 6, Vec::new());
        n.block(pp, 0x3c, vec![0; 0x14], 0x14, Vec::new());
    }
    n.block(pp, 0x34, s.imps.iter().flat_map(|i| (*i).map(u16::to_le_bytes).concat()).collect(), 0xa, Vec::new());
    n.block(pp, 0x54, s.anims.concat(), 4, Vec::new());
    n.block(
        pp,
        0x5c,
        s.params.iter().flat_map(|p| [p.to_le_bytes(), (-1i16).to_le_bytes()].concat()).collect(),
        4,
        Vec::new(),
    );
    n.tag(shader_key())
}

fn tree(tag: &LooseTag) -> &Tree {
    tag.tree().unwrap()
}

/// The child of the block at `at` of `node`.
fn child(t: &Tree, node: u32, at: u32) -> Option<&Node> {
    t.nodes[node as usize].fields.iter().find_map(|(o, v)| match v {
        Value::Block(c) if *o == at => Some(&t.nodes[*c as usize]),
        _ => None,
    })
}

fn postprocess(tag: &LooseTag) -> &Node {
    child(tree(tag), 0, 0x20).unwrap()
}

/// The postprocess block at `at`.
fn pp_block(tag: &LooseTag, at: u32) -> Option<&Node> {
    let t = tree(tag);
    let pp = t.nodes[0]
        .fields
        .iter()
        .find_map(|(o, v)| match v {
            Value::Block(c) if *o == 0x20 => Some(*c),
            _ => None,
        })
        .unwrap();
    child(t, pp, at)
}

fn words(n: Option<&Node>) -> Vec<u32> {
    n.map(|n| n.bytes.chunks_exact(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect())
        .unwrap_or_default()
}

fn bitmaps(tag: &LooseTag) -> Vec<Option<TagKey>> {
    let Some(n) = pp_block(tag, 4) else { return Vec::new() };
    (0..n.count)
        .map(|i| {
            n.fields.iter().find_map(|(o, v)| match v {
                Value::Ref(k) if *o == i * 0xc => Some(k.clone()),
                _ => None,
            })
        })
        .collect()
}

fn names_template(tag: &LooseTag, want: &TagKey) {
    assert_eq!(template(tag).unwrap(), *want);
    assert!(postprocess(tag).fields.contains(&(0, Value::Ref(want.clone()))));
}

#[test]
fn equal_templates_copy_the_shader() {
    let imp = Imp {
        b: vec![bind(0, 0, 0)],
        c: vec![bind(0x83, 0, 0)],
        v: vec![bind(0x1b2, 0, 0)],
    };
    let passes = [(spas("p"), vec![imp])];
    let s = Shad {
        bitmaps: vec![Some(bitmap("a"))],
        colours: vec![0xaabbccdd],
        vectors: vec![7],
        ..Default::default()
    };
    let shad = shader(&vista_key(), &s);
    let got = to_xbox_shader(&shad, &stem(vista_key(), &passes), &stem(xbox_key(), &passes)).unwrap();
    assert_eq!(got.how, How::Copied);
    names_template(&got.tag, &xbox_key());
    assert_eq!(bitmaps(&got.tag), [Some(bitmap("a"))]);
    assert_eq!(words(pp_block(&got.tag, 0xc)), [0xaabbccdd_u32]);
}

#[test]
fn other_colour_bindings_permute_the_colours_and_retarget_their_animations() {
    let vista = Imp {
        b: vec![bind(0, 0, 0)],
        c: vec![bind(0x83, 0, 0), bind(0x63, 0, 1)],
        v: vec![bind(0x1b2, 0, 0)],
    };
    // Lane 3 (Vista 0x60) and lane 4 (Vista 0x80), the other way round.
    let xbox = Imp {
        c: vec![bind(0x0440, 3, 0), bind(0x0080, 4, 1)],
        ..vista.clone()
    };
    let s = Shad {
        bitmaps: vec![Some(bitmap("a"))],
        colours: vec![0xaaaa, 0xbbbb],
        vectors: vec![7],
        imps: vec![[0, 0, 0, packed(0, 2), 0]],
        anims: vec![[0x83, 0, 0, 7], [0x63, 0, 0, 8]],
        ..Default::default()
    };
    let shad = shader(&vista_key(), &s);
    let got = to_xbox_shader(
        &shad,
        &stem(vista_key(), &[(spas("p"), vec![vista])]),
        &stem(xbox_key(), &[(spas("p"), vec![xbox])]),
    )
    .unwrap();
    assert_eq!(got.how, How::Recoloured);
    names_template(&got.tag, &xbox_key());
    assert_eq!(words(pp_block(&got.tag, 0xc)), [0xbbbb_u32, 0xaaaa]);
    assert_eq!(
        pp_block(&got.tag, 0x54).unwrap().bytes,
        [0x80, 0x00, 4, 7, 0x40, 0x04, 3, 8],
        "target, high byte and lane of the paired Xbox binding"
    );
    assert_eq!(bitmaps(&got.tag), [Some(bitmap("a"))]);
    assert!(pp_block(&got.tag, 0x34).is_some(), "the animation tree is kept");
}

#[test]
fn other_templates_reslot_the_shader_and_drop_its_animations() {
    let vista = [
        (
            spas("p"),
            vec![Imp {
                b: vec![bind(0, 0, 0), bind(1, 0, 1)],
                c: vec![bind(0x83, 0, 0)],
                v: vec![bind(0x1b2, 0, 0)],
            }],
        ),
        (
            spas("vista only"),
            vec![Imp {
                b: vec![bind(0, 0, 1)],
                ..Default::default()
            }],
        ),
    ];
    let xbox = [(
        spas("p"),
        vec![Imp {
            b: vec![bind(0, 0, 1), bind(1, 0, 0)],
            c: vec![bind(0x0080, 4, 0)],
            v: vec![bind(0x1b2, 0, 2)],
        }],
    )];
    let s = Shad {
        bitmaps: vec![Some(bitmap("a")), Some(bitmap("b"))],
        colours: vec![0x11],
        vectors: vec![0x22],
        imps: vec![[0, 0, 0, packed(0, 1), 0]],
        anims: vec![[0x83, 0, 0, 0]],
        params: vec![0, 1, -1],
    };
    let shad = shader(&vista_key(), &s);
    let got = to_xbox_shader(&shad, &stem(vista_key(), &vista), &stem(xbox_key(), &xbox)).unwrap();
    assert_eq!(got.how, How::Reslotted { dropped_animations: 1 });
    names_template(&got.tag, &xbox_key());
    assert_eq!(bitmaps(&got.tag), [Some(bitmap("b")), Some(bitmap("a"))]);
    let lods: Vec<f32> = pp_block(&got.tag, 4)
        .unwrap()
        .bytes
        .chunks_exact(0xc)
        .map(|e| f32::from_le_bytes(e[8..12].try_into().unwrap()))
        .collect();
    assert_eq!(lods, [1.0_f32, 0.0], "each slot keeps its Vista slot's LOD offset");
    assert_eq!(words(pp_block(&got.tag, 0xc)), [0x11_u32]);
    assert_eq!(
        words(pp_block(&got.tag, 0x14)),
        [[0_u32; 4], [0; 4], [0x22; 4]].concat(),
        "vector 2 from Vista's 0; the unbound slots zero"
    );
    for at in [0x1c, 0x24, 0x2c, 0x34, 0x3c, 0x44, 0x4c, 0x54] {
        assert!(pp_block(&got.tag, at).is_none(), "postprocess block {at:#x} left empty");
        assert_eq!(&postprocess(&got.tag).bytes[at as usize..at as usize + 8], [0; 8]);
    }
    let params: Vec<(i16, i16)> = pp_block(&got.tag, 0x5c)
        .unwrap()
        .bytes
        .chunks_exact(4)
        .map(|e| (i16::from_le_bytes([e[0], e[1]]), i16::from_le_bytes([e[2], e[3]])))
        .collect();
    assert_eq!(params, [(1, -1), (0, -1), (-1, -1)], "a parameter follows its bitmap");
    let images = child(tree(&got.tag), 0, 0x2c).unwrap();
    assert_eq!(images.count, 2);
    assert_eq!(
        images.fields,
        [(4, Value::Ref(bitmap("b"))), (0xc, Value::Ref(bitmap("a")))]
    );
    // Root, images, postprocess, bitmaps, colours, vectors, parameters:
    // the replaced and emptied blocks' nodes are gone.
    assert_eq!(tree(&got.tag).nodes.len(), 7);
}

#[test]
fn a_slot_no_vista_binding_feeds_is_refused() {
    let p = Imp {
        b: vec![bind(0, 0, 0)],
        ..Default::default()
    };
    let vista = [(spas("p"), vec![p.clone()])];
    let xbox = [
        (spas("p"), vec![p]),
        (
            spas("xbox only"),
            vec![Imp {
                b: vec![bind(0, 0, 2)],
                ..Default::default()
            }],
        ),
    ];
    let shad = shader(
        &vista_key(),
        &Shad {
            bitmaps: vec![Some(bitmap("a"))],
            ..Default::default()
        },
    );
    let err = to_xbox_shader(&shad, &stem(vista_key(), &vista), &stem(xbox_key(), &xbox))
        .unwrap_err()
        .to_string();
    assert!(err.contains("does not refit onto"), "{err}");
    assert!(
        err.contains("Xbox slots no Vista binding feeds: bitmap 2 (invented\\xbox only)"),
        "{err}"
    );
}

#[test]
fn a_slot_two_vista_slots_feed_is_refused() {
    let vista = [
        (
            spas("p"),
            vec![Imp {
                v: vec![bind(0x1b2, 0, 0)],
                ..Default::default()
            }],
        ),
        (
            spas("p"),
            vec![Imp {
                v: vec![bind(0x1b2, 0, 1)],
                ..Default::default()
            }],
        ),
    ];
    let xbox = [(
        spas("p"),
        vec![Imp {
            v: vec![bind(0x1b2, 0, 0)],
            ..Default::default()
        }],
    )];
    let shad = shader(
        &vista_key(),
        &Shad {
            vectors: vec![1, 2],
            ..Default::default()
        },
    );
    let err = to_xbox_shader(&shad, &stem(vista_key(), &vista), &stem(xbox_key(), &xbox))
        .unwrap_err()
        .to_string();
    assert!(err.contains("Xbox slots fed by two Vista slots: vector 0 from [0, 1]"), "{err}");
}

#[test]
fn a_vista_slot_past_the_shaders_arrays_is_refused() {
    let vista = [(
        spas("p"),
        vec![Imp {
            b: vec![bind(0, 0, 3)],
            ..Default::default()
        }],
    )];
    let xbox = [(
        spas("p"),
        vec![Imp {
            b: vec![bind(0, 0, 0)],
            ..Default::default()
        }],
    )];
    let shad = shader(
        &vista_key(),
        &Shad {
            bitmaps: vec![Some(bitmap("a"))],
            ..Default::default()
        },
    );
    let err = to_xbox_shader(&shad, &stem(vista_key(), &vista), &stem(xbox_key(), &xbox))
        .unwrap_err()
        .to_string();
    assert!(err.contains("Vista slots past the shader's arrays: bitmap 3 of 1"), "{err}");
}

#[test]
fn a_template_without_a_compiled_part_is_refused() {
    let shad = shader(&vista_key(), &Shad::default());
    let mut bare = Nodes::default();
    bare.add(vec![0; 0x60], 0x60, Vec::new());
    let passes = [(spas("p"), vec![Imp::default()])];
    let err = to_xbox_shader(&shad, &stem(vista_key(), &passes), &bare.tag(xbox_key()))
        .unwrap_err()
        .to_string();
    assert!(err.contains("no compiled part"), "{err}");
}

#[test]
fn a_shader_on_another_template_is_refused() {
    let shad = shader(&xbox_key(), &Shad::default());
    let passes = [(spas("p"), vec![Imp::default()])];
    let err = to_xbox_shader(&shad, &stem(vista_key(), &passes), &stem(xbox_key(), &passes))
        .unwrap_err()
        .to_string();
    assert!(err.contains("names template"), "{err}");
}

#[test]
fn nearest_templates_are_the_researched_ones() {
    let t = |p: &str| TagKey::new(STEM, format!("shaders\\shader_templates\\opaque\\{p}"));
    assert_eq!(nearest_template(&t("tex_bump_env_dbl_spec")), Some(t("tex_bump_env")));
    assert_eq!(nearest_template(&t("tex_bump_no_alpha")), Some(t("tex_bump")));
    assert_eq!(nearest_template(&t("invented")), None);
    assert_eq!(nearest_template(&key("shad", &t("tex_bump_no_alpha").path)), None);
}

/// One own shader of the map read by `src`: converted, then refitted onto
/// the store's template of its template's name (or the nearest).
fn refit_one(
    src: &mut crate::source::PcSource<'_>,
    donors: &mut [crate::source::PcSource<'_>],
    repo: &mut dyn tags::repo::TagSource,
    kind: map_pc::PcKind,
    key: &TagKey,
) -> std::result::Result<crate::import_shaders::Refit, String> {
    let tag = src
        .read(key)
        .map_err(|e| format!("read: {e}"))?
        .ok_or_else(|| "read: the map holds no data".to_string())?;
    let xbox = crate::convert::to_xbox(&tag, kind)
        .map_err(|e| format!("convert: {e}"))?
        .tag;
    let named = template(&xbox).map_err(|e| format!("template: {e}"))?;
    let mut vista = src.read(&named).map_err(|e| format!("Vista template: {e}"))?;
    for donor in donors.iter_mut() {
        if vista.is_none() {
            vista = donor.read(&named).map_err(|e| format!("Vista template: {e}"))?;
        }
    }
    let vista = vista.ok_or_else(|| format!("the Vista template is in no map given: {}", named.path))?;
    let theirs = match repo.read(&named).map_err(|e| format!("store template: {e}"))? {
        Some(s) => s,
        None => nearest_template(&named)
            .and_then(|n| repo.read(&n).ok().flatten())
            .ok_or_else(|| "the store has no template of the name, nor a nearest".to_string())?,
    };
    to_xbox_shader(&xbox, &vista, &theirs).map_err(|e| {
        // The rule's reason: `<shad>: does not refit onto <stem>: <reason>: ...`.
        let e = e.to_string();
        let parts: Vec<&str> = e.split(": ").collect();
        match parts.iter().position(|p| p.starts_with("does not refit onto")) {
            Some(i) => parts.get(i + 1).copied().unwrap_or_default().to_string(),
            None => parts.get(1).or(parts.first()).copied().unwrap_or_default().to_string(),
        }
    })
}

/// The owner's Vista maps: every own `shad` refitted onto the Xbox tag
/// store's template. Prints per map the shaders each [`How`] fits and
/// each refusal reason; for the shaders the store also holds by name, how
/// many refits equal the store's tag, whole and in the postprocess (the
/// check of the rules). A measurement: it fails on a panic only.
#[test]
#[ignore = "needs H2_PC_MAPS (Halo 2 Vista maps) and H2_TAGS (the Xbox tag store)"]
fn the_owners_shaders_refit() {
    use crate::disc_tests::{maps, source};
    use std::collections::BTreeMap;
    use tags::repo::canonical;
    let store = std::env::var_os("H2_TAGS").expect("H2_TAGS: the Xbox tag store");
    let mut repo = tags::repo::TagRepo::open(std::path::PathBuf::from(store)).unwrap();
    let (paths, caches) = maps();
    let postprocess = |t: &LooseTag| -> Vec<String> {
        canonical(t).into_iter().filter(|l| l.starts_with("[20")).collect()
    };
    for path in &paths {
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let map = map_pc::PcMap::open(path).unwrap();
        let mut src = source(&map, &caches);
        let mut donors: Vec<_> = caches.iter().map(|(_, m)| crate::source::PcSource::new(m).unwrap()).collect();
        let keys: Vec<TagKey> = src.keys().into_iter().filter(|k| k.group == four("shad")).collect();
        // Per rule: shaders, held by the store, equal whole, equal postprocess.
        let mut hows: BTreeMap<&str, [usize; 4]> = BTreeMap::new();
        let mut dropped = 0;
        let mut reasons: BTreeMap<String, (usize, Vec<String>)> = BTreeMap::new();
        for key in &keys {
            match refit_one(&mut src, &mut donors, &mut repo, map.kind(), key) {
                Ok(refit) => {
                    let rule = match refit.how {
                        How::Copied => "copied",
                        How::Recoloured => "recoloured",
                        How::Reslotted { dropped_animations } => {
                            dropped += dropped_animations;
                            "reslotted"
                        }
                    };
                    let row = hows.entry(rule).or_default();
                    row[0] += 1;
                    if let Ok(Some(theirs)) = repo.read(key) {
                        row[1] += 1;
                        row[2] += usize::from(canonical(&refit.tag) == canonical(&theirs));
                        row[3] += usize::from(postprocess(&refit.tag) == postprocess(&theirs));
                    }
                }
                Err(why) => {
                    let r = reasons.entry(why).or_default();
                    r.0 += 1;
                    if r.1.len() < 3 {
                        r.1.push(key.path.clone());
                    }
                }
            }
        }
        println!("{name}: {} own shaders", keys.len());
        println!("rule        shaders  held by name  equal  equal postprocess");
        for (rule, [n, held, whole, post]) in &hows {
            println!("{rule:<11} {n:>7} {held:>13} {whole:>6} {post:>18}");
        }
        println!("animation entries dropped by re-slotting: {dropped}");
        println!("refused  reason (first shaders)");
        for (why, (n, some)) in &reasons {
            println!("{n:>7}  {why} ({})", some.join(", "));
        }
    }
}
