//! [`to_xbox_shader`], [`to_vista_shader`], [`nearest_template`] and
//! [`nearest_vista_template`] on invented templates and shaders: one test
//! per [`How`] and per refusal.
use crate::import_shaders::{
    How, Refit, Role, RoleFit, STEM, Usual, by_role_vista_shader, nearest_template, nearest_vista_template, template,
    to_vista_shader, to_xbox_shader,
};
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
pub(crate) fn shader_key() -> TagKey {
    key("shad", "invented\\shader")
}
fn vista_key() -> TagKey {
    key("stem", "invented\\vista template")
}
pub(crate) fn xbox_key() -> TagKey {
    key("stem", "invented\\xbox template")
}

/// [`to_xbox_shader`] with the Vista template and no store to learn from.
fn fit(shad: &LooseTag, vista: &LooseTag, xbox: &LooseTag) -> tags::repo::Result<Refit> {
    to_xbox_shader(shad, Some(vista), xbox, &mut |_| Ok(None))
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
pub(crate) struct Shad {
    bitmaps: Vec<Option<TagKey>>,
    colours: Vec<u32>,
    vectors: Vec<u32>,
    /// Implementations: bitmap, render-state, stage-state, colour and
    /// vector animation ranges.
    imps: Vec<[u16; 5]>,
    anims: Vec<[u8; 4]>,
    /// Parameter bitmaps: the bitmap index.
    params: Vec<i16>,
    /// Runtime-properties maps: base, self-illumination, alpha test,
    /// specular.
    runtime: [Option<TagKey>; 4],
}

/// A shader on `template`, Xbox layout.
pub(crate) fn shader(template: &TagKey, s: &Shad) -> LooseTag {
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
    if s.runtime.iter().any(Option::is_some) {
        let fields = [4u32, 0xc, 0x30, 0x38]
            .iter()
            .zip(&s.runtime)
            .filter_map(|(at, k)| k.clone().map(|k| (*at, Value::Ref(k))))
            .collect();
        n.block(r, 0xc, vec![0; 0x50], 0x50, fields);
    }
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
    let got = fit(&shad, &stem(vista_key(), &passes), &stem(xbox_key(), &passes)).unwrap();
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
    let got = fit(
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
        ..Default::default()
    };
    let shad = shader(&vista_key(), &s);
    let got = fit(&shad, &stem(vista_key(), &vista), &stem(xbox_key(), &xbox)).unwrap();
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
    let err = fit(&shad, &stem(vista_key(), &vista), &stem(xbox_key(), &xbox))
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
    let err = fit(&shad, &stem(vista_key(), &vista), &stem(xbox_key(), &xbox))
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
    let err = fit(&shad, &stem(vista_key(), &vista), &stem(xbox_key(), &xbox))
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
    let err = fit(&shad, &stem(vista_key(), &passes), &bare.tag(xbox_key()))
        .unwrap_err()
        .to_string();
    assert!(err.contains("no compiled part"), "{err}");
}

#[test]
fn a_shader_on_another_template_is_refused() {
    let shad = shader(&xbox_key(), &Shad::default());
    let passes = [(spas("p"), vec![Imp::default()])];
    let err = fit(&shad, &stem(vista_key(), &passes), &stem(xbox_key(), &passes))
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

/// Store shaders on the Xbox template: bitmap 1 is the base map in both
/// that have one; colour and vector 0 mostly `0xc0` and 5.
fn store() -> Vec<LooseTag> {
    let one = |m: &str, base: bool, colour: u32, vector: u32| {
        shader(
            &xbox_key(),
            &Shad {
                bitmaps: vec![Some(bitmap("x0")), Some(bitmap(m))],
                colours: vec![colour],
                vectors: vec![vector],
                runtime: [base.then(|| bitmap(m)), None, None, None],
                ..Default::default()
            },
        )
    };
    vec![one("m1", true, 0xc0, 5), one("m2", true, 0xc0, 5), one("u", false, 0xc1, 6)]
}

/// [`to_xbox_shader`] with what [`store`] usually holds.
fn fit_over_store(shad: &LooseTag, vista: Option<&LooseTag>, xbox: &LooseTag) -> tags::repo::Result<Refit> {
    let usual = Usual::from_shaders(&store());
    to_xbox_shader(shad, vista, xbox, &mut |k| Ok(usual.learned(k).cloned()))
}

/// The Xbox template: pass `p` as Vista has it, and a pass Vista lacks
/// binding bitmap 1, colour 0 and vector 0.
fn xbox_with_extra_pass() -> LooseTag {
    let p = Imp {
        b: vec![bind(0, 0, 0)],
        ..Default::default()
    };
    stem(
        xbox_key(),
        &[
            (spas("p"), vec![p]),
            (
                spas("xbox only"),
                vec![Imp {
                    b: vec![bind(1, 0, 1)],
                    c: vec![bind(0x0080, 4, 0)],
                    v: vec![bind(0x1b2, 0, 0)],
                }],
            ),
        ],
    )
}

fn vista_p() -> LooseTag {
    stem(
        vista_key(),
        &[(
            spas("p"),
            vec![Imp {
                b: vec![bind(0, 0, 0)],
                ..Default::default()
            }],
        )],
    )
}

#[test]
fn usual_learns_the_commonest_values_and_the_roles() {
    let usual = Usual::from_shaders(&store());
    let l = usual.learned(&xbox_key()).unwrap();
    assert_eq!(l.shaders, 3);
    assert_eq!(l.bitmaps[0].bitmap, Some(bitmap("x0")));
    assert_eq!(l.bitmaps[0].role, None, "never the base map");
    assert_eq!(l.bitmaps[1].role, Some(Role::Base), "the base map in 2 of the 2 that have one");
    assert_eq!(l.colours, [0xc0_u32.to_le_bytes()]);
    let five: [u8; 16] = [5_u32; 4].map(u32::to_le_bytes).concat().try_into().unwrap();
    assert_eq!(l.vectors, [five]);
    assert!(usual.learned(&vista_key()).is_none());
}

#[test]
fn unfed_slots_take_the_shaders_own_map_of_their_role_and_the_usual_values() {
    let shad = shader(
        &vista_key(),
        &Shad {
            bitmaps: vec![Some(bitmap("a"))],
            runtime: [Some(bitmap("own base")), None, None, None],
            ..Default::default()
        },
    );
    let got = fit_over_store(&shad, Some(&vista_p()), &xbox_with_extra_pass()).unwrap();
    assert_eq!(
        got.how,
        How::Approximated {
            resolved: 1,
            by_role: 1,
            defaulted: 2,
            dropped_animations: 0
        }
    );
    names_template(&got.tag, &xbox_key());
    assert_eq!(bitmaps(&got.tag), [Some(bitmap("a")), Some(bitmap("own base"))]);
    assert_eq!(words(pp_block(&got.tag, 0xc)), [0xc0_u32]);
    assert_eq!(words(pp_block(&got.tag, 0x14)), [5_u32; 4]);
}

#[test]
fn an_unfed_bitmap_with_no_own_map_takes_the_usual_bitmap() {
    let shad = shader(
        &vista_key(),
        &Shad {
            bitmaps: vec![Some(bitmap("a"))],
            ..Default::default()
        },
    );
    let got = fit_over_store(&shad, Some(&vista_p()), &xbox_with_extra_pass()).unwrap();
    assert!(matches!(got.how, How::Approximated { by_role: 0, defaulted: 3, .. }), "{:?}", got.how);
    let usual = Usual::from_shaders(&store());
    let want = usual.learned(&xbox_key()).unwrap().bitmaps[1].bitmap.clone();
    assert!(want.is_some());
    assert_eq!(bitmaps(&got.tag), [Some(bitmap("a")), want]);
}

#[test]
fn with_no_vista_template_every_slot_is_approximated() {
    let shad = shader(
        &vista_key(),
        &Shad {
            bitmaps: vec![Some(bitmap("a"))],
            imps: vec![[0, 0, 0, packed(0, 1), 0]],
            anims: vec![[0x83, 0, 0, 0]],
            ..Default::default()
        },
    );
    let got = fit_over_store(&shad, None, &xbox_with_extra_pass()).unwrap();
    assert_eq!(
        got.how,
        How::Approximated {
            resolved: 0,
            by_role: 0,
            defaulted: 4,
            dropped_animations: 1
        }
    );
    assert_eq!(bitmaps(&got.tag)[0], Some(bitmap("x0")));
    for at in [0x1c, 0x34, 0x54] {
        assert!(pp_block(&got.tag, at).is_none(), "postprocess block {at:#x} left empty");
    }
}

#[test]
fn a_template_no_store_shader_names_is_refused() {
    let shad = shader(&vista_key(), &Shad::default());
    let err = to_xbox_shader(&shad, None, &xbox_with_extra_pass(), &mut |_| Ok(None))
        .unwrap_err()
        .to_string();
    assert!(err.contains("no Vista template at hand, and no store shader on the template to learn from"), "{err}");
    let err = fit(&shad, &vista_p(), &xbox_with_extra_pass()).unwrap_err().to_string();
    assert!(err.contains("Xbox slots no Vista binding feeds: bitmap 1"), "{err}");
    assert!(err.contains("no store shader on the template to learn from"), "{err}");
}

#[test]
fn a_slot_no_store_shader_holds_is_refused() {
    let xbox = stem(
        xbox_key(),
        &[(
            spas("xbox only"),
            vec![Imp {
                v: vec![bind(0x1b2, 0, 3)],
                ..Default::default()
            }],
        )],
    );
    let shad = shader(&vista_key(), &Shad::default());
    let err = fit_over_store(&shad, None, &xbox).unwrap_err().to_string();
    assert!(err.contains("slots no store shader on the template holds: vector 3"), "{err}");
}

/// Donor shaders on the Vista template: as [`store`], on `vista_key`.
fn donors() -> Vec<LooseTag> {
    store()
        .iter()
        .map(|s| {
            let mut t = s.clone();
            retemplate(&mut t, &vista_key());
            t
        })
        .collect()
}

/// `shad` naming `to` in its root and postprocess.
fn retemplate(shad: &mut LooseTag, to: &TagKey) {
    let Body::Tree(t) = &mut shad.body else { panic!("a tree") };
    for n in &mut t.nodes {
        for (_, v) in &mut n.fields {
            if let Value::Ref(k) = v
                && k.group == STEM
            {
                *k = to.clone();
            }
        }
    }
}

/// [`to_vista_shader`] with what [`donors`] usually hold.
fn export_fit(shad: &LooseTag, xbox: &LooseTag, vista: &LooseTag) -> tags::repo::Result<Refit> {
    let usual = Usual::from_shaders(&donors());
    to_vista_shader(shad, xbox, vista, &mut |k| Ok(usual.learned(k).cloned()))
}

#[test]
fn an_xbox_shader_reslots_onto_a_vista_template() {
    let xbox = [(
        spas("p"),
        vec![Imp {
            b: vec![bind(0, 0, 1), bind(1, 0, 0)],
            // Lane 4 by its lane byte.
            c: vec![bind(0x0080, 4, 0)],
            v: vec![bind(0x1b2, 0, 0)],
        }],
    )];
    let vista = [(
        spas("p"),
        vec![Imp {
            b: vec![bind(0, 0, 0), bind(1, 0, 1)],
            // Lane 4 by target bits 5-7.
            c: vec![bind(0x83, 0, 0)],
            v: vec![bind(0x1b2, 0, 0)],
        }],
    )];
    let s = Shad {
        bitmaps: vec![Some(bitmap("a")), Some(bitmap("b"))],
        colours: vec![0x11],
        vectors: vec![0x22],
        ..Default::default()
    };
    let shad = shader(&xbox_key(), &s);
    let got = export_fit(&shad, &stem(xbox_key(), &xbox), &stem(vista_key(), &vista)).unwrap();
    assert_eq!(got.how, How::Reslotted { dropped_animations: 0 });
    names_template(&got.tag, &vista_key());
    assert_eq!(bitmaps(&got.tag), [Some(bitmap("b")), Some(bitmap("a"))]);
    assert_eq!(words(pp_block(&got.tag, 0xc)), [0x11_u32]);
    assert_eq!(words(pp_block(&got.tag, 0x14)), [0x22_u32; 4]);
}

#[test]
fn equal_templates_copy_an_xbox_shader() {
    let passes = [(
        spas("p"),
        vec![Imp {
            b: vec![bind(0, 0, 0)],
            ..Default::default()
        }],
    )];
    let shad = shader(
        &xbox_key(),
        &Shad {
            bitmaps: vec![Some(bitmap("a"))],
            ..Default::default()
        },
    );
    let got = export_fit(&shad, &stem(xbox_key(), &passes), &stem(vista_key(), &passes)).unwrap();
    assert_eq!(got.how, How::Copied);
    names_template(&got.tag, &vista_key());
    assert_eq!(bitmaps(&got.tag), [Some(bitmap("a"))]);
}

/// The Vista template: pass `p` as the Xbox has it, and a pass the Xbox
/// lacks binding bitmap 1, colour 0 and vector 0.
fn vista_with_extra_pass() -> LooseTag {
    let p = Imp {
        b: vec![bind(0, 0, 0)],
        ..Default::default()
    };
    stem(
        vista_key(),
        &[
            (spas("p"), vec![p]),
            (
                spas("vista only"),
                vec![Imp {
                    b: vec![bind(1, 0, 1)],
                    c: vec![bind(0x83, 0, 0)],
                    v: vec![bind(0x1b2, 0, 0)],
                }],
            ),
        ],
    )
}

pub(crate) fn xbox_p() -> LooseTag {
    let mut t = vista_p();
    t.key = xbox_key();
    t
}

#[test]
fn vista_slots_no_xbox_binding_feeds_take_the_donors_usual() {
    let shad = shader(
        &xbox_key(),
        &Shad {
            bitmaps: vec![Some(bitmap("a"))],
            ..Default::default()
        },
    );
    let got = export_fit(&shad, &xbox_p(), &vista_with_extra_pass()).unwrap();
    assert!(
        matches!(got.how, How::Approximated { resolved: 1, by_role: 0, defaulted: 3, .. }),
        "{:?}",
        got.how
    );
    names_template(&got.tag, &vista_key());
    let usual = Usual::from_shaders(&donors());
    let want = usual.learned(&vista_key()).unwrap().bitmaps[1].bitmap.clone();
    assert!(want.is_some());
    assert_eq!(bitmaps(&got.tag), [Some(bitmap("a")), want]);
    assert_eq!(words(pp_block(&got.tag, 0xc)), [0xc0_u32]);
    assert_eq!(words(pp_block(&got.tag, 0x14)), [5_u32; 4]);
}

#[test]
fn an_xbox_shader_no_donor_shader_teaches_is_refused() {
    let shad = shader(
        &xbox_key(),
        &Shad {
            bitmaps: vec![Some(bitmap("a"))],
            ..Default::default()
        },
    );
    let err = to_vista_shader(&shad, &xbox_p(), &vista_with_extra_pass(), &mut |_| Ok(None))
        .unwrap_err()
        .to_string();
    assert!(err.contains("does not refit onto invented\\vista template.stem"), "{err}");
    assert!(err.contains("Vista slots no Xbox binding feeds: bitmap 1 (invented\\vista only)"), "{err}");
    assert!(err.contains("no donor shader on the template to learn from"), "{err}");
}

#[test]
fn the_nearest_vista_template_feeds_the_most_slots() {
    let b = |binds: Vec<[u8; 4]>| Imp {
        b: binds,
        ..Default::default()
    };
    let xbox = stem(
        xbox_key(),
        &[(spas("p"), vec![b(vec![bind(0, 0, 0), bind(1, 0, 1), bind(2, 0, 2)])])],
    );
    let cand = |name: &str, passes: &[(TagKey, Vec<Imp>)]| stem(key("stem", &format!("invented\\{name}")), passes);
    // No pass of the same `spas`: nothing fed.
    let far = cand("far", &[(spas("other"), vec![b(vec![bind(0, 0, 0)])])]);
    let one = cand("one", &[(spas("p"), vec![b(vec![bind(0, 0, 0)])])]);
    // Two fed, one left to approximate.
    let extra = cand(
        "extra",
        &[
            (spas("p"), vec![b(vec![bind(0, 0, 0), bind(1, 0, 1)])]),
            (spas("vista only"), vec![b(vec![bind(0, 0, 2)])]),
        ],
    );
    let two = cand("two", &[(spas("p"), vec![b(vec![bind(0, 0, 0), bind(1, 0, 1)])])]);
    let mut all = vec![far.clone(), one, extra, two.clone()];
    assert_eq!(nearest_vista_template(&xbox, &all).unwrap().map(|t| &t.key), Some(&two.key));
    all.reverse();
    assert_eq!(nearest_vista_template(&xbox, &all).unwrap().map(|t| &t.key), Some(&two.key));
    // A tie goes to the longer shared path.
    let mut near = two.clone();
    near.key = key("stem", "invented\\xbox tem");
    let tied = [two.clone(), near.clone()];
    assert_eq!(nearest_vista_template(&xbox, &tied).unwrap().map(|t| &t.key), Some(&near.key));
    // Vista slot 0 fed by Xbox slots 0 and 1: never nearest.
    let twice = cand(
        "twice",
        &[(spas("p"), vec![b(vec![bind(0, 0, 0), bind(1, 0, 0), bind(2, 0, 2)])])],
    );
    assert_eq!(nearest_vista_template(&xbox, &[twice]).unwrap(), None);
    assert_eq!(nearest_vista_template(&xbox, &[far]).unwrap(), None);
}

/// A Vista template no donor shader names, binding bitmap 0 through a pass
/// the Xbox template lacks.
fn plain_vista() -> LooseTag {
    stem(
        key("stem", "invented\\plain"),
        &[(
            spas("plain only"),
            vec![Imp {
                b: vec![bind(0, 0, 0)],
                ..Default::default()
            }],
        )],
    )
}

/// [`by_role_vista_shader`] with what [`donors`] usually hold.
fn role_fit<'c>(shad: &LooseTag, candidates: &'c [LooseTag]) -> tags::repo::Result<Option<RoleFit<'c>>> {
    let usual = Usual::from_shaders(&donors());
    by_role_vista_shader(shad, candidates, &|k| usual.learned(k).cloned())
}

#[test]
fn with_no_shared_pass_the_template_taking_the_most_roles_is_picked() {
    // Neither candidate shares a pass with the Xbox template (`xbox only`).
    let shad = shader(
        &xbox_key(),
        &Shad {
            bitmaps: vec![Some(bitmap("a"))],
            runtime: [Some(bitmap("own base")), None, None, None],
            ..Default::default()
        },
    );
    let vista = vista_with_extra_pass();
    for candidates in [vec![plain_vista(), vista.clone()], vec![vista.clone(), plain_vista()]] {
        let got = role_fit(&shad, &candidates).unwrap().expect("a template");
        assert_eq!(got.onto.key, vista_key());
        assert_eq!((got.roles, got.unheld), (1, 0));
        assert_eq!(
            got.refit.how,
            How::Approximated {
                resolved: 0,
                by_role: 1,
                defaulted: 3,
                dropped_animations: 0
            }
        );
        names_template(&got.refit.tag, &vista_key());
        // Slot 0 the donors' usual, slot 1 the shader's own base map.
        assert_eq!(bitmaps(&got.refit.tag), [Some(bitmap("x0")), Some(bitmap("own base"))]);
        assert_eq!(words(pp_block(&got.refit.tag, 0xc)), [0xc0_u32]);
        assert_eq!(words(pp_block(&got.refit.tag, 0x14)), [5_u32; 4]);
    }
}

#[test]
fn a_template_no_donor_shader_names_takes_null_slots() {
    let shad = shader(
        &xbox_key(),
        &Shad {
            bitmaps: vec![Some(bitmap("a"))],
            ..Default::default()
        },
    );
    let candidates = [plain_vista()];
    let got = role_fit(&shad, &candidates).unwrap().expect("a template");
    assert_eq!((got.roles, got.unheld), (0, 1));
    assert_eq!(
        got.refit.how,
        How::Approximated {
            resolved: 0,
            by_role: 0,
            defaulted: 1,
            dropped_animations: 0
        }
    );
    assert_eq!(bitmaps(&got.refit.tag), [None]);
}

#[test]
fn with_no_donor_template_the_role_rule_gives_none() {
    let shad = shader(&xbox_key(), &Shad::default());
    assert!(role_fit(&shad, &[]).unwrap().is_none());
    // A shader is not a template.
    assert!(role_fit(&shad, std::slice::from_ref(&shad)).unwrap().is_none());
}

/// One own shader of the map read by `src`: converted, then refitted onto
/// the store's template of its template's name (or the nearest), and
/// whether a map at hand holds the Vista template.
fn refit_one(
    src: &mut crate::source::VistaMccSource<'_>,
    donors: &mut [crate::source::VistaMccSource<'_>],
    repo: &mut dyn tags::repo::TagSource,
    usual: &mut Usual,
    kind: vista_mcc_map::VistaMccKind,
    key: &TagKey,
) -> std::result::Result<(Refit, bool), String> {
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
    let theirs = match repo.read(&named).map_err(|e| format!("store template: {e}"))? {
        Some(s) => s,
        None => nearest_template(&named)
            .and_then(|n| repo.read(&n).ok().flatten())
            .ok_or_else(|| "the store has no template of the name, nor a nearest".to_string())?,
    };
    let had = vista.is_some();
    to_xbox_shader(&xbox, vista.as_ref(), &theirs, &mut |k| Ok(usual.of(&mut *repo, k)?.cloned()))
        .map(|r| (r, had))
        .map_err(|e| {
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
#[ignore = "needs H2_VISTA_MAPS (Halo 2 Vista maps) and H2_TAGS (the Xbox tag store)"]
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
        let map = vista_mcc_map::VistaMccMap::open(path).unwrap();
        let mut src = source(&map, &caches);
        let mut donors: Vec<_> = caches.iter().map(|(_, m)| crate::source::VistaMccSource::new(m).unwrap()).collect();
        let keys: Vec<TagKey> = src.keys().into_iter().filter(|k| k.group == four("shad")).collect();
        // Per rule: shaders, held by the store, equal whole, equal postprocess.
        let mut hows: BTreeMap<&str, [usize; 4]> = BTreeMap::new();
        let (mut dropped, mut by_role, mut defaulted) = (0, 0, 0);
        let mut usual = Usual::new();
        let mut reasons: BTreeMap<String, (usize, Vec<String>)> = BTreeMap::new();
        for key in &keys {
            match refit_one(&mut src, &mut donors, &mut repo, &mut usual, map.kind(), key) {
                Ok((refit, had)) => {
                    let rule = match refit.how {
                        How::Copied => "copied",
                        How::Recoloured => "recoloured",
                        How::Reslotted { dropped_animations } => {
                            dropped += dropped_animations;
                            "reslotted"
                        }
                        How::Approximated {
                            by_role: r,
                            defaulted: d,
                            dropped_animations,
                            ..
                        } => {
                            dropped += dropped_animations;
                            by_role += r;
                            defaulted += d;
                            if had { "approximated" } else { "no template" }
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
        println!("animation entries dropped: {dropped}; approximated slots: {by_role} by role, {defaulted} usual");
        println!("refused  reason (first shaders)");
        for (why, (n, some)) in &reasons {
            println!("{n:>7}  {why} ({})", some.join(", "));
        }
    }
}
