//! [`to_vista_mcc_map_with`] on invented tags, an invented edit table and
//! invented layouts under real group names: exported, parsed with
//! [`VistaMccMap`] and read back with [`VistaMccSource`].
use crate::export::{ExportOptions, ExportReport, to_vista_mcc_map_with};
use crate::lay::{VistaMccOptions, to_vista_mcc_set};
use crate::source::VistaMccSource;
use crate::{Table, convert, layered};
use map::{CacheType, FourCC, TagGroup, TagId};
use vista_mcc_map::{VistaMccKind, VistaMccMap};
use tags::repo::{
    Body, Error, LooseTag, Node, Origin, RawRes, Region, Result, TagKey, TagSource, Tree, Value,
    sha256,
};
use tags::schema::Schema;

/// Xbox layouts. `matg`: a tag reference and a raw pointer. `scnr`: two
/// tag references and a string.
const XBOX: &str = "\
group matg 0xc align 4
  0x0 tagref
  0x8 raw
group scnr 0x30 align 4
  0x0 tagref
  0x8 tagref
  0x10 string
group spas 0x8 align 4
  0x0 tagref
group wgit 0x68 align 4
  0x0 string
group mcsr 0x4 align 4
  0x0 string
group bitm 0x4 align 4
  0x0 string
";

/// Vista grows the scenario root by 4 and gives the widget its cursor
/// reference at `+0x68`.
const EDITS: &str = "\
edit vista scnr root 0x30 -> 0x34
  copy 0x0 0x30 -> 0x0
edit vista wgit root 0x68 -> 0x70
  copy 0x0 0x68 -> 0x0
  0x68 tagref
";

const RAW: &[u8] = b"invented raw bytes";
const KINDS: [VistaMccKind; 2] = [VistaMccKind::Vista, VistaMccKind::Mcc];

fn four(s: &str) -> FourCC {
    s.parse().unwrap()
}
fn key(group: &str, path: &str) -> TagKey {
    TagKey::new(four(group), path)
}
fn id(slot: usize) -> TagId {
    TagId((((0xe174 + slot as u32) & 0xffff) << 16) | slot as u32)
}
fn put(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}
fn word(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}
fn table() -> Table {
    Table::parse(EDITS).unwrap()
}
fn xbox() -> Schema {
    Schema::parse(XBOX).unwrap()
}
fn pc(kind: VistaMccKind) -> Schema {
    layered(&xbox(), &table(), kind).unwrap().0
}
fn globals_key() -> TagKey {
    key("matg", "invented\\globals")
}
fn scenario_key() -> TagKey {
    key("scnr", "invented\\scenario")
}
fn raw() -> RawRes {
    RawRes {
        origin: Origin::Local,
        len: RAW.len() as u32,
        hash: sha256(RAW),
    }
}

/// A one-node tag.
fn one(key: TagKey, bytes: Vec<u8>, fields: Vec<(u32, Value)>, raws: Vec<RawRes>) -> LooseTag {
    let size = bytes.len() as u32;
    LooseTag {
        key,
        body: Body::Tree(Tree {
            region: Region::Metadata,
            format: Default::default(),
            nodes: vec![Node {
                bytes,
                count: 1,
                size,
                align: 4,
                fields,
            }],
            raws,
            losses: Vec::new(),
        }),
    }
}

/// The globals: a null tag reference and the raw resource.
fn globals() -> LooseTag {
    let mut b = vec![0u8; 0xc];
    b[..8].fill(0xff);
    one(globals_key(), b, vec![(8, Value::Raw(0))], vec![raw()])
}

/// The scenario: a reference to the globals, one to `target` (or null),
/// and a string.
fn scenario(target: Option<&TagKey>) -> LooseTag {
    let mut b = vec![0u8; 0x30];
    put(&mut b, 0, four("matg").as_u32());
    let mut fields = vec![(4, Value::Ref(globals_key()))];
    match target {
        Some(t) => {
            put(&mut b, 8, t.group.as_u32());
            fields.push((0xc, Value::Ref(t.clone())));
        }
        None => b[8..0x10].fill(0xff),
    }
    fields.push((0x10, Value::String("invented".into())));
    one(scenario_key(), b, fields, Vec::new())
}

/// A tag of `size` zero bytes and no fields (`null_ref`: the first eight
/// bytes a null tag reference).
fn plain(key: &TagKey, size: usize, null_ref: bool) -> LooseTag {
    let mut b = vec![0u8; size];
    if null_ref {
        b[..8].fill(0xff);
    }
    one(key.clone(), b, Vec::new(), Vec::new())
}

/// Tags in memory; serves [`RAW`] by its hash.
struct Mem(Vec<LooseTag>);

impl TagSource for Mem {
    fn keys(&self) -> Vec<TagKey> {
        self.0.iter().map(|t| t.key.clone()).collect()
    }
    fn read(&mut self, k: &TagKey) -> Result<Option<LooseTag>> {
        Ok(self.0.iter().find(|t| &t.key == k).cloned())
    }
    fn raw(&mut self, r: &RawRes) -> Result<Vec<u8>> {
        if r.hash == sha256(RAW) {
            Ok(RAW.to_vec())
        } else {
            Err(Error::Invalid("no such raw".into()))
        }
    }
    fn groups(&self) -> Vec<TagGroup> {
        Vec::new()
    }
}

fn opts<'a>(kind: VistaMccKind, donors: &'a [&'a VistaMccMap], shared: Vec<(TagKey, TagId)>) -> ExportOptions<'a> {
    ExportOptions {
        kind,
        cache_type: CacheType::Multiplayer,
        name: "invented".into(),
        scenario: scenario_key(),
        globals: globals_key(),
        created: 0,
        strings: vec![Some(String::new())],
        donors,
        shared,
        bump_palette: None,
    }
}

fn export(
    src: &mut Mem,
    roots: &[TagKey],
    kind: VistaMccKind,
    donors: &[&VistaMccMap],
    shared: Vec<(TagKey, TagId)>,
) -> Result<(Vec<u8>, ExportReport)> {
    let t = table();
    let schema = |k: VistaMccKind| layered(&xbox(), &t, k).unwrap().0;
    to_vista_mcc_map_with(&t, &schema, src, roots, &opts(kind, donors, shared))
}

fn root(map: &VistaMccMap, id: TagId) -> Vec<u8> {
    let tag = *map.tag(id).unwrap();
    map.tag_bytes(&tag).unwrap().unwrap().to_vec()
}

#[test]
fn a_two_tag_set_exports_and_reads_back() {
    for kind in KINDS {
        let xs = [globals(), scenario(None)];
        let mut src = Mem(xs.to_vec());
        let (bytes, report) = export(&mut src, &[scenario_key()], kind, &[], Vec::new()).unwrap();
        assert_eq!(
            report,
            ExportReport {
                converted: 2,
                ..Default::default()
            },
            "{kind}"
        );
        let map = VistaMccMap::parse(bytes).unwrap();
        assert_eq!(map.kind(), kind);
        let mut back = VistaMccSource::with_schema(&map, pc(kind)).unwrap();
        assert_eq!(back.keys(), [globals_key(), scenario_key()], "{kind}");
        for x in &xs {
            let want = convert::to_vista_mcc_with(&table(), x, kind, &mut |_: &RawRes| None)
                .unwrap()
                .tag;
            assert_eq!(back.read(&x.key).unwrap().unwrap(), want, "{kind}");
        }
        let scn = back.read(&scenario_key()).unwrap().unwrap();
        assert_eq!(scn.tree().unwrap().nodes[0].size, 0x34, "{kind}: the Vista edit ran");
        assert_eq!(back.raw(&raw()).unwrap(), RAW, "{kind}");
    }
}

#[test]
fn a_port_only_tag_is_removed_and_its_reference_cleared() {
    let clouds = key("clds", "invented\\clouds");
    for kind in KINDS {
        let mut src = Mem(vec![globals(), scenario(Some(&clouds)), plain(&clouds, 4, false)]);
        let (bytes, report) = export(&mut src, &[scenario_key()], kind, &[], Vec::new()).unwrap();
        assert_eq!(report.removed, std::slice::from_ref(&clouds), "{kind}");
        assert_eq!(report.converted, 2, "{kind}");
        let map = VistaMccMap::parse(bytes).unwrap();
        let r = root(&map, id(1));
        assert_eq!((word(&r, 8), word(&r, 0xc)), (u32::MAX, u32::MAX), "{kind}: a null reference");
        let back = VistaMccSource::with_schema(&map, pc(kind)).unwrap();
        assert_eq!(back.keys(), [globals_key(), scenario_key()], "{kind}");
    }
}

#[test]
fn a_shader_pass_comes_from_a_donor() {
    let pass = key("spas", "invented\\pass");
    for kind in KINDS {
        let donor_tags = [globals(), scenario(None), plain(&pass, 8, true)];
        let donor_opts = VistaMccOptions {
            kind,
            cache_type: CacheType::Multiplayer,
            name: "donor".into(),
            scenario: scenario_key(),
            globals: globals_key(),
            created: 0,
            strings: vec![Some(String::new())],
            shared: Vec::new(),
        };
        let set = to_vista_mcc_set(&mut Mem(Vec::new()), &donor_tags, &donor_opts).unwrap();
        let donor = VistaMccMap::parse(set.build().unwrap()).unwrap();
        let want = VistaMccSource::with_schema(&donor, pc(kind))
            .unwrap()
            .read(&pass)
            .unwrap()
            .unwrap();
        // The source's own pass (another size) is not the one taken.
        let mut src = Mem(vec![globals(), scenario(Some(&pass)), plain(&pass, 4, false)]);
        let donors = [&donor];
        let (bytes, report) = export(&mut src, &[scenario_key()], kind, &donors, Vec::new()).unwrap();
        assert_eq!(report.from_donor, std::slice::from_ref(&pass), "{kind}");
        assert_eq!(report.converted, 2, "{kind}");
        let map = VistaMccMap::parse(bytes).unwrap();
        let mut back = VistaMccSource::with_schema(&map, pc(kind)).unwrap();
        assert_eq!(back.read(&pass).unwrap().unwrap(), want, "{kind}");

        // A donor of the other engine is an error.
        let other = match kind {
            VistaMccKind::Vista => VistaMccKind::Mcc,
            VistaMccKind::Mcc => VistaMccKind::Vista,
        };
        let err = export(&mut src, &[scenario_key()], other, &donors, Vec::new())
            .unwrap_err()
            .to_string();
        assert!(err.contains("donor"), "{err}");
    }
}

#[test]
fn a_missing_template_and_cursor_are_refused_by_name() {
    let template = key("stem", "invented\\template");
    let widget = plain(&key("wgit", "invented\\widget"), 0x68, false);
    for kind in KINDS {
        let mut src = Mem(vec![globals(), scenario(Some(&template)), widget.clone()]);
        let roots = [scenario_key(), widget.key.clone()];
        let err = export(&mut src, &roots, kind, &[], Vec::new())
            .unwrap_err()
            .to_string();
        assert!(err.contains(&template.to_string()), "{err}");
        let cursor = TagKey::new(convert::MCSR, convert::WGIT_CURSOR);
        assert!(err.contains(&cursor.to_string()), "{err}");
        assert!(err.contains("2 tag(s)"), "{err}: every refusal listed");
    }
}

/// A shader whose template no donor holds, with a donor that holds no
/// template at all: nothing to refit onto, so the shader is refused,
/// naming its template; the template itself is not asked for.
#[test]
fn a_shader_no_donor_template_fits_is_refused_by_name() {
    use crate::import_shaders_tests::{Shad, shader, shader_key, xbox_key, xbox_p};
    let kind = VistaMccKind::Vista;
    let donor_opts = VistaMccOptions {
        kind,
        cache_type: CacheType::Multiplayer,
        name: "donor".into(),
        scenario: scenario_key(),
        globals: globals_key(),
        created: 0,
        strings: vec![Some(String::new())],
        shared: Vec::new(),
    };
    let set = to_vista_mcc_set(&mut Mem(Vec::new()), &[globals(), scenario(None)], &donor_opts).unwrap();
    let donor = VistaMccMap::parse(set.build().unwrap()).unwrap();
    let mut src = Mem(vec![
        globals(),
        scenario(Some(&shader_key())),
        shader(&xbox_key(), &Shad::default()),
        xbox_p(),
    ]);
    let err = export(&mut src, &[scenario_key()], kind, &[&donor], Vec::new())
        .unwrap_err()
        .to_string();
    assert!(err.contains("1 tag(s)"), "{err}: the template is not refused again");
    assert!(
        err.contains(&format!(
            "its template {} is in no donor map and not in the shared map, and no donor map holds a template \
             to approximate it on (no donor template takes any of its slots",
            xbox_key()
        )),
        "{err}"
    );
}

#[test]
fn an_approximated_refit_says_how_it_was_picked_and_filled() {
    use crate::export::{Pick, Refitted};
    use crate::import_shaders::How;
    let mut f = Refitted {
        shader: key("shad", "invented\\shader"),
        own: key("stem", "invented\\xbox template"),
        onto: key("stem", "invented\\vista template"),
        how: How::Approximated {
            resolved: 0,
            by_role: 2,
            defaulted: 5,
            dropped_animations: 1,
        },
        pick: Pick::Roles { roles: 2, unheld: 3 },
    };
    let why = f.approximation().unwrap();
    assert!(why.starts_with("shader on invented\\vista template.stem in place of invented\\xbox template.stem"), "{why}");
    assert!(why.contains("picked by 2 roles of its maps, no shared pass; 3 slots no donor shader holds"), "{why}");
    assert!(why.contains("0 slots from its own, 2 from its own maps, 5 defaulted"), "{why}");
    f.pick = Pick::Passes;
    assert!(f.approximation().unwrap().contains("picked by shared passes"));
    f.how = How::Reslotted { dropped_animations: 0 };
    assert_eq!(f.approximation(), None, "an exact refit is not an approximation");
}

#[test]
fn a_shared_key_becomes_a_shared_slot() {
    let bitmap = key("bitm", "invented\\shared bitmap");
    for kind in KINDS {
        let slot = kind.shared_base() + 3;
        let shared = TagId((0x1234 << 16) | slot as u32);
        // The source holds the bitmap too: it is not converted.
        let mut src = Mem(vec![globals(), scenario(Some(&bitmap)), plain(&bitmap, 4, false)]);
        let (bytes, report) =
            export(&mut src, &[scenario_key()], kind, &[], vec![(bitmap.clone(), shared)]).unwrap();
        assert_eq!(report.shared, std::slice::from_ref(&bitmap), "{kind}");
        assert_eq!(report.converted, 2, "{kind}");
        let map = VistaMccMap::parse(bytes).unwrap();
        let entry = map.slots()[slot].unwrap();
        assert!(entry.external(), "{kind}");
        assert_eq!(entry.group, four("bitm"), "{kind}");
        assert_eq!(word(&root(&map, id(1)), 0xc), shared.0, "{kind}");
        let back = VistaMccSource::with_schema(&map, pc(kind)).unwrap();
        assert_eq!(back.keys(), [globals_key(), scenario_key()], "{kind}");
        assert_eq!(back.shared_keys(), std::slice::from_ref(&bitmap), "{kind}");
    }
}
