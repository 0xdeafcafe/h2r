//! `cargo xtask census-slots`: every instruction in the retail image that
//! hard-codes the object pool's or the physics components' size, in a
//! function that touches one of their globals
//! (docs/engine/sim-objects/notes/2026-12-15-slot-count-census.md).
//!
//! ```text
//! cargo xtask census-slots                          # TSV to stdout
//! cargo xtask census-slots --md census.md           # and a markdown table
//! cargo xtask census-slots --pruned /Volumes/Builds/h2recomp/image/src
//! cargo xtask census-slots --function 0x1cabc0      # every site in it too
//! ```
//!
//! The functions are the ones `analyze::analyze` finds; each is walked
//! through its CFG (`analyze::cfg::CfgBuilder`) and decoded with iced-x86,
//! the decoder the recompiler uses. The real instructions are read, so the
//! lifter's flag masks (`0x800` is OF, `0x200` IF) never count.
//!
//! A function is in scope when one of its instructions names a watched
//! global ([`watched`]): a memory operand's displacement or a 32-bit
//! immediate. In scope, each instruction whose immediate is one of
//! [`IMMEDIATES`] is a row, with the way it is used ([`imm_uses`]). Any
//! instruction that names an address in the visit marks
//! (`0x4de2f8..0x4e0300`) is a row of its own, in scope or not.
//!
//! The status column comes from the pruned table a lift writes
//! (`h2gen_pruned.c`, docs/recompiler/emit/lift-pruning.md, "Boot safety"):
//! `replaced (POINT)` for a root (an entry every boot profile replaces
//! with Rust marked `replaces_guest`), `dropped` for code inside a left-out
//! range, `lifted` otherwise. Without `--pruned` the column is `?`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use iced_x86::{Formatter, Instruction, IntelFormatter, Mnemonic, OpKind, Register};

const USAGE: &str = "\
cargo xtask census-slots [--xbe PATH] [--pruned PATH] [--md PATH] [--function ADDR]...

  --xbe PATH       the retail image (default $H2_XBE, then disc/default.xbe)
  --pruned PATH    the lift's h2gen_pruned.c (or its decoded text, or the
                   image's src directory holding it) for the status column
  --md PATH        also write the table as markdown
  --function ADDR  report every listed immediate in this function, global or
                   not (repeatable)
";

/// The immediates that can be one of the two caps or derived from them:
/// 2048 objects (`0x800`, `0x7ff`, the marks clear `0x802`, the marks'
/// bytes `0x2000`), 512 components (`0x200`, `0x1ff`), the Havok class
/// pages (`0x76`) and the Havok heap (`0x106470`).
pub const IMMEDIATES: &[u32] = &[0x800, 0x7ff, 0x802, 0x2000, 0x200, 0x1ff, 0x76, 0x106470];

/// First and one-past-last address of the visit marks: the in-use byte
/// `0x4de2f8`, the generation `0x4de2fc`, then 2,048 words.
pub const MARKS: (u32, u32) = (0x4de2f8, 0x4e0300);

/// The name of a watched global at `addr`, or `None`.
pub fn watched(addr: u32) -> Option<String> {
    let name = match addr {
        0x4e0300 => "objects",
        0x4de2ec => "object_bodies",
        0x51e9b8 => "components",
        0x479888 => "havok_heap",
        0x4de2d0 => "object_names",
        0x4de2d4..=0x4de2dc => return Some(format!("noncollideable_refs+{}", addr - 0x4de2d4)),
        0x4de2e0..=0x4de2e8 => return Some(format!("collideable_refs+{}", addr - 0x4de2e0)),
        _ => return marks(addr),
    };
    Some(name.to_owned())
}

/// The name of an address in the visit marks, or `None`.
pub fn marks(addr: u32) -> Option<String> {
    if !(MARKS.0..MARKS.1).contains(&addr) {
        return None;
    }
    Some(match addr {
        0x4de2f8 => "marks_lock".to_owned(),
        0x4de2fc => "marks_generation".to_owned(),
        0x4de300 => "marks".to_owned(),
        a => format!("marks+0x{:x}", a - 0x4de300),
    })
}

/// One row of the table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Site {
    pub function: u32,
    pub site: u32,
    pub text: String,
    /// The watched globals the function names, comma-joined; for a marks
    /// row, the marks address itself.
    pub global: String,
    /// `None` for a marks row.
    pub imm: Option<u32>,
    /// `cmp`, `mask`, `mul`, `shl`, `sub`, `add`, `mov`, `push`, or `marks`.
    pub kind: &'static str,
}

/// Every address an instruction names: memory displacements and 32-bit
/// immediates.
fn addresses(insn: &Instruction) -> Vec<u32> {
    let mut out = Vec::new();
    for i in 0..insn.op_count() {
        match insn.op_kind(i) {
            OpKind::Memory if !matches!(insn.memory_segment(), Register::FS | Register::GS) => {
                out.push(insn.memory_displacement32());
            }
            OpKind::Immediate32 => out.push(insn.immediate32()),
            _ => {}
        }
    }
    out
}

fn is_listed(v: u32) -> bool {
    IMMEDIATES.contains(&v)
}

/// The listed immediates an instruction uses, and how: `(value, use)`.
pub fn imm_uses(insn: &Instruction) -> Vec<(u32, &'static str)> {
    let mut out = Vec::new();
    for i in 0..insn.op_count() {
        let v = match insn.op_kind(i) {
            OpKind::Immediate8
            | OpKind::Immediate16
            | OpKind::Immediate32
            | OpKind::Immediate8to16
            | OpKind::Immediate8to32 => insn.immediate(i) as u32,
            _ => continue,
        };
        let neg = v.wrapping_neg();
        let hit = match insn.mnemonic() {
            Mnemonic::Cmp => is_listed(v).then_some((v, "cmp")),
            Mnemonic::Test | Mnemonic::And => is_listed(v).then_some((v, "mask")),
            Mnemonic::Imul => is_listed(v).then_some((v, "mul")),
            Mnemonic::Sub | Mnemonic::Sbb => is_listed(v).then_some((v, "sub")),
            Mnemonic::Add | Mnemonic::Adc => {
                if is_listed(v) {
                    Some((v, "add"))
                } else if is_listed(neg) {
                    Some((neg, "sub"))
                } else {
                    None
                }
            }
            Mnemonic::Mov => is_listed(v).then_some((v, "mov")),
            Mnemonic::Push => is_listed(v).then_some((v, "push")),
            // A multiply by a power of two: `shl r, 11` is `* 0x800`.
            Mnemonic::Shl | Mnemonic::Sal => {
                if v < 32 && is_listed(1u32 << v) {
                    Some((1u32 << v, "shl"))
                } else {
                    None
                }
            }
            _ => None,
        };
        out.extend(hit);
    }
    // `lea r, [base + 0x800]` adds, `lea r, [base - 0x800]` subtracts.
    if insn.mnemonic() == Mnemonic::Lea && insn.memory_base() != Register::None {
        let d = insn.memory_displacement32();
        if is_listed(d) {
            out.push((d, "add"));
        } else if is_listed(d.wrapping_neg()) {
            out.push((d.wrapping_neg(), "sub"));
        }
    }
    out
}

/// Intel syntax with `0x` hex, as the docs write it.
pub fn text(insn: &Instruction) -> String {
    let mut f = IntelFormatter::new();
    let o = f.options_mut();
    o.set_hex_prefix("0x");
    o.set_hex_suffix("");
    o.set_uppercase_hex(false);
    o.set_add_leading_zero_to_hex_numbers(false);
    o.set_space_after_operand_separator(true);
    let mut s = String::new();
    f.format(insn, &mut s);
    s
}

/// The rows of one function, its instructions in address order. `forced`
/// puts it in scope with no watched global.
pub fn scan_function(function: u32, insns: &[Instruction], forced: bool) -> Vec<Site> {
    let mut touched = BTreeSet::new();
    let mut rows = Vec::new();
    for insn in insns {
        for a in addresses(insn) {
            if let Some(name) = watched(a) {
                touched.insert(name);
            }
            if let Some(name) = marks(a) {
                rows.push(Site {
                    function,
                    site: insn.ip32(),
                    text: text(insn),
                    global: name,
                    imm: None,
                    kind: "marks",
                });
            }
        }
    }
    // An instruction naming the same marks address twice is one row.
    rows.dedup();
    if touched.is_empty() && !forced {
        return rows;
    }
    let global = if touched.is_empty() { "-".to_owned() } else { touched.into_iter().collect::<Vec<_>>().join(",") };
    for insn in insns {
        for (imm, kind) in imm_uses(insn) {
            rows.push(Site { function, site: insn.ip32(), text: text(insn), global: global.clone(), imm: Some(imm), kind });
        }
    }
    rows.sort_by(|a, b| (a.site, a.imm, a.kind).cmp(&(b.site, b.imm, b.kind)));
    rows
}

/// The rows of every function the analysis finds.
pub fn census(xbe: &xbe::Xbe, analysis: &analyze::Analysis, forced: &BTreeSet<u32>) -> Vec<Site> {
    let builder = analyze::cfg::CfgBuilder::new(analysis, xbe);
    let mut rows = Vec::new();
    for &entry in analysis.functions.keys() {
        let Some(cfg) = builder.build(entry) else { continue };
        let mut pcs: Vec<u32> = cfg.blocks.values().flat_map(|b| b.insns.iter().copied()).collect();
        pcs.sort_unstable();
        pcs.dedup();
        let insns: Vec<Instruction> = pcs.iter().filter_map(|&pc| builder.code().decode(pc)).collect();
        rows.extend(scan_function(entry, &insns, forced.contains(&entry)));
    }
    rows
}

/// The pruned table: replaced roots and left-out ranges.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Pruned {
    /// Entry to its hook point.
    pub roots: BTreeMap<u32, String>,
    /// `[start, end)`.
    pub ranges: Vec<(u32, u32)>,
}

impl Pruned {
    /// The table's text (`root`/`range` rows, docs/recompiler/emit/lift-pruning.md).
    pub fn parse(text: &str) -> Result<Pruned> {
        let hex = |s: &str| u32::from_str_radix(s, 16).with_context(|| format!("pruned table: bad address {s}"));
        let mut p = Pruned::default();
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            let f: Vec<&str> = line.split('\t').collect();
            match f.as_slice() {
                ["root", entry, point, ..] => {
                    p.roots.insert(hex(*entry)?, (*point).to_owned());
                }
                ["range", start, end, ..] => p.ranges.push((hex(*start)?, hex(*end)?)),
                _ => bail!("pruned table: not a root or range row: {line}"),
            }
        }
        Ok(p)
    }

    /// `replaced (POINT)`, `dropped` or `lifted`.
    pub fn status(&self, function: u32) -> String {
        if let Some(point) = self.roots.get(&function) {
            format!("replaced ({point})")
        } else if self.ranges.iter().any(|&(s, e)| (s..e).contains(&function)) {
            "dropped".to_owned()
        } else {
            "lifted".to_owned()
        }
    }
}

/// The table's text from `h2gen_pruned.c` (the `h2gen_pruned_v1` byte
/// array, up to its NUL) or from a file that is already text.
pub fn pruned_text(file: &str) -> Result<String> {
    if !file.contains("h2gen_pruned_v1") {
        return Ok(file.to_owned());
    }
    let body = file.split_once('{').map(|(_, b)| b).ok_or_else(|| anyhow!("h2gen_pruned.c: no array"))?;
    let body = body.split_once('}').map(|(b, _)| b).unwrap_or(body);
    let mut bytes = Vec::new();
    for tok in body.split(',').map(str::trim).filter(|t| !t.is_empty()) {
        let h = tok.strip_prefix("0x").ok_or_else(|| anyhow!("h2gen_pruned.c: bad byte {tok}"))?;
        let b = u8::from_str_radix(h, 16).with_context(|| format!("h2gen_pruned.c: bad byte {tok}"))?;
        if b == 0 {
            break;
        }
        bytes.push(b);
    }
    String::from_utf8(bytes).context("h2gen_pruned.c: not UTF-8")
}

fn read_pruned(path: &Path) -> Result<Pruned> {
    let file = if path.is_dir() {
        [path.join("h2gen_pruned.c"), path.join("src/h2gen_pruned.c")]
            .into_iter()
            .find(|p| p.is_file())
            .ok_or_else(|| anyhow!("{}: no h2gen_pruned.c in it or in its src/", path.display()))?
    } else {
        path.to_owned()
    };
    let text = fs::read_to_string(&file).with_context(|| format!("reading {}", file.display()))?;
    Pruned::parse(&pruned_text(&text)?)
}

/// The TSV, header first.
pub fn tsv(rows: &[Site], status: &dyn Fn(u32) -> String) -> String {
    let mut s = String::from("function\tsite\tinsn\tglobal\timm\tuse\tstatus\n");
    for r in rows {
        let imm = r.imm.map_or("-".to_owned(), |v| format!("0x{v:x}"));
        let _ = writeln!(
            s,
            "0x{:x}\t0x{:x}\t{}\t{}\t{}\t{}\t{}",
            r.function,
            r.site,
            r.text,
            r.global,
            imm,
            r.kind,
            status(r.function)
        );
    }
    s
}

/// The markdown table.
pub fn markdown(rows: &[Site], status: &dyn Fn(u32) -> String) -> String {
    let mut s = String::from(
        "| Function | Site | Instruction | Global | Immediate | Use | Status |\n|---|---|---|---|---|---|---|\n",
    );
    for r in rows {
        let imm = r.imm.map_or("-".to_owned(), |v| format!("`0x{v:x}`"));
        let _ = writeln!(
            s,
            "| `0x{:x}` | `0x{:x}` | `{}` | {} | {} | {} | {} |",
            r.function,
            r.site,
            r.text.replace('|', "\\|"),
            r.global,
            imm,
            r.kind,
            status(r.function)
        );
    }
    s
}

#[derive(Debug, Default, PartialEq)]
struct Opts {
    xbe: Option<PathBuf>,
    pruned: Option<PathBuf>,
    md: Option<PathBuf>,
    functions: BTreeSet<u32>,
    help: bool,
}

fn parse_addr(s: &str) -> std::result::Result<u32, String> {
    let h = s.strip_prefix("0x").unwrap_or(s);
    u32::from_str_radix(h, 16).map_err(|_| format!("not a hex address: {s}"))
}

fn parse(args: &[String]) -> std::result::Result<Opts, String> {
    let mut o = Opts::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let (flag, inline) = match a.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f, Some(v.to_owned())),
            _ => (a.as_str(), None),
        };
        let mut value = |name: &str| {
            inline.clone().or_else(|| it.next().cloned()).ok_or_else(|| format!("argument {name}: expected one argument"))
        };
        match flag {
            "--xbe" => o.xbe = Some(value("--xbe")?.into()),
            "--pruned" => o.pruned = Some(value("--pruned")?.into()),
            "--md" => o.md = Some(value("--md")?.into()),
            "--function" => {
                o.functions.insert(parse_addr(&value("--function")?)?);
            }
            "-h" | "--help" => o.help = true,
            other => return Err(format!("unrecognized arguments: {other}")),
        }
    }
    Ok(o)
}

/// `--xbe`, else `$H2_XBE`, else `disc/default.xbe` in the checkout.
fn xbe_path(root: &Path, given: Option<&Path>) -> Result<PathBuf> {
    let p = match (given, std::env::var_os("H2_XBE")) {
        (Some(p), _) => p.to_owned(),
        (None, Some(p)) => PathBuf::from(p),
        (None, None) => root.join("disc/default.xbe"),
    };
    if !p.is_file() {
        bail!("{}: no retail image (give --xbe or set H2_XBE)", p.display());
    }
    Ok(p)
}

/// Read and analyse the image, then scan it.
pub fn census_of(path: &Path, forced: &BTreeSet<u32>) -> Result<Vec<Site>> {
    let data = fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let x = xbe::Xbe::parse(&data).map_err(|e| anyhow!("{}: {e}", path.display()))?;
    let analysis = analyze::analyze(&x).map_err(|e| anyhow!("{}: {e}", path.display()))?;
    Ok(census(&x, &analysis, forced))
}

pub fn run(root: &Path, args: &[String]) -> Result<i32> {
    let o = match parse(args) {
        Ok(o) => o,
        Err(msg) => {
            eprint!("{USAGE}");
            eprintln!("census-slots: error: {msg}");
            return Ok(2);
        }
    };
    if o.help {
        print!("{USAGE}");
        return Ok(0);
    }
    let path = xbe_path(root, o.xbe.as_deref())?;
    let pruned = o.pruned.as_deref().map(read_pruned).transpose()?;
    let rows = census_of(&path, &o.functions)?;
    let status = |f: u32| pruned.as_ref().map_or("?".to_owned(), |p| p.status(f));
    print!("{}", tsv(&rows, &status));
    if let Some(md) = &o.md {
        fs::write(md, markdown(&rows, &status)).with_context(|| format!("writing {}", md.display()))?;
    }
    let functions: BTreeSet<u32> = rows.iter().map(|r| r.function).collect();
    let marks = rows.iter().filter(|r| r.kind == "marks").count();
    eprintln!(
        "census-slots: {} rows in {} functions ({} marks rows){}",
        rows.len(),
        functions.len(),
        marks,
        if pruned.is_none() { "; no --pruned, status is ?" } else { "" }
    );
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced_x86::{Decoder, DecoderOptions};

    fn decode(ip: u32, bytes: &[u8]) -> Vec<Instruction> {
        let mut d = Decoder::with_ip(32, bytes, u64::from(ip), DecoderOptions::NONE);
        let mut v = Vec::new();
        while d.can_decode() {
            v.push(d.decode());
        }
        v
    }

    #[test]
    fn a_count_beside_the_objects_global_is_a_row() {
        // objects_initialize 0xb67e1: mov eax, 0x800; mov [0x4e0300], eax
        let insns = decode(0xb67e1, &[0xb8, 0x00, 0x08, 0x00, 0x00, 0xa3, 0x00, 0x03, 0x4e, 0x00]);
        let rows = scan_function(0xb67c0, &insns, false);
        assert_eq!(rows.len(), 1, "{rows:?}");
        let r = &rows[0];
        assert_eq!((r.site, r.imm, r.kind, r.global.as_str()), (0xb67e1, Some(0x800), "mov", "objects"));
        assert_eq!(r.text, "mov eax, 0x800");
    }

    #[test]
    fn a_marks_access_is_a_row_with_or_without_a_count() {
        // bb430 0xbb4ef: cmp [4*edx + 0x4de300], edi
        let insns = decode(0xbb4ef, &[0x39, 0x3c, 0x95, 0x00, 0xe3, 0x4d, 0x00]);
        let rows = scan_function(0xbb430, &insns, false);
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!((rows[0].kind, rows[0].imm, rows[0].global.as_str()), ("marks", None, "marks"));
        // inc dword ptr [0x4de2fc]: the generation
        let rows = scan_function(0xbb430, &decode(0xbb449, &[0xff, 0x05, 0xfc, 0xe2, 0x4d, 0x00]), false);
        assert_eq!(rows[0].global, "marks_generation");
    }

    #[test]
    fn a_count_with_no_watched_global_is_left_out_unless_forced() {
        // cmp eax, 0x800
        let insns = decode(0x9e37d, &[0x3d, 0x00, 0x08, 0x00, 0x00]);
        assert!(scan_function(0x9dfc0, &insns, false).is_empty());
        let rows = scan_function(0x9dfc0, &insns, true);
        assert_eq!((rows[0].kind, rows[0].imm, rows[0].global.as_str()), ("cmp", Some(0x800), "-"));
    }

    #[test]
    fn a_negative_add_is_a_subtract_and_a_shift_a_multiply() {
        // mov ecx, [0x51e9b8]; add eax, -0x200; shl edx, 9; and eax, 0x1ff; cmp ax, 0x280
        let bytes = [
            0x8b, 0x0d, 0xb8, 0xe9, 0x51, 0x00, // mov ecx, [0x51e9b8]
            0x05, 0x00, 0xfe, 0xff, 0xff, // add eax, 0xfffffe00
            0xc1, 0xe2, 0x09, // shl edx, 9
            0x25, 0xff, 0x01, 0x00, 0x00, // and eax, 0x1ff
            0x66, 0x3d, 0x80, 0x02, // cmp ax, 0x280
        ];
        let rows = scan_function(0x100000, &decode(0x100000, &bytes), false);
        let got: Vec<(u32, &str)> = rows.iter().map(|r| (r.imm.unwrap(), r.kind)).collect();
        assert_eq!(got, vec![(0x200, "sub"), (0x200, "shl"), (0x1ff, "mask")]);
        assert!(rows.iter().all(|r| r.global == "components"));
    }

    #[test]
    fn the_pruned_table_names_replaced_dropped_and_lifted() {
        let text = "root\t000bb050\tOBJECT_CALLOUTS\tsim\n\
                    range\t000bb050\t000bb200\t000bb050\n\
                    range\t00100000\t00100100\t00000000\n";
        let p = Pruned::parse(text).unwrap();
        assert_eq!(p.status(0xbb050), "replaced (OBJECT_CALLOUTS)");
        assert_eq!(p.status(0x100010), "dropped");
        assert_eq!(p.status(0xb67c0), "lifted");
        // The clang tier's C file: the same text as bytes, NUL-terminated.
        let c = "H2_EXPORT const unsigned char h2gen_pruned_v1[] = {\n    0x72, 0x6f, 0x6f, 0x74, 0x09, 0x30, 0x30, 0x30,\n    0x30, 0x30, 0x30, 0x31, 0x30, 0x09, 0x50, 0x09, 0x66, 0x0a, 0x00,\n};\n";
        let p = Pruned::parse(&pruned_text(c).unwrap()).unwrap();
        assert_eq!(p.status(0x10), "replaced (P)");
    }

    #[test]
    fn options_parse() {
        let args: Vec<String> = ["--md", "a.md", "--function=0x1cabc0", "--function", "b67c0"].map(String::from).to_vec();
        let o = parse(&args).unwrap();
        assert_eq!(o.md, Some(PathBuf::from("a.md")));
        assert_eq!(o.functions, [0x1cabc0, 0xb67c0].into_iter().collect());
        assert!(parse(&["--nope".to_owned()]).is_err());
    }

    /// `$H2_XBE`, or `disc/default.xbe` in the checkout; skips without one.
    /// Checks rows read by hand (the census note), then the whole table
    /// against `testdata/census-slots.tsv` when it exists;
    /// `H2_UPDATE_SNAPSHOTS=1` writes it. The status column is left out:
    /// it depends on the lift, not the image.
    #[test]
    fn the_census_of_the_retail_image() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let Ok(path) = xbe_path(&root, None) else {
            eprintln!("census-slots: no retail image ($H2_XBE or disc/default.xbe); skipping");
            return;
        };
        let forced: BTreeSet<u32> = [0x1cabc0].into_iter().collect();
        let rows = census_of(&path, &forced).unwrap();
        let has = |f: u32, site: u32, imm: Option<u32>, kind: &str| {
            rows.iter().any(|r| r.function == f && r.site == site && r.imm == imm && r.kind == kind)
        };
        // objects_initialize: the slot count and the marks clear.
        assert!(has(0xb67c0, 0xb67e1, Some(0x800), "mov"), "0xb67e1");
        assert!(has(0xb67c0, 0xb684f, Some(0x802), "mov"), "0xb684f");
        assert!(has(0xb67c0, 0xb6854, None, "marks"), "0xb6854");
        // The components array: 0x200 of 0xa0.
        assert!(has(0x1cec30, 0x1cec5b, Some(0x200), "mov"), "0x1cec5b");
        // The Havok heap's size.
        assert!(has(0x146b30, 0x146b38, Some(0x106470), "push"), "0x146b38");
        // A marks reader.
        assert!(has(0xbb430, 0xbb4ef, None, "marks"), "0xbb4ef");
        // The cluster reference lists' 0x800 (forced: no watched global).
        assert!(has(0x1cabc0, 0x1cabdb, Some(0x800), "mov"), "0x1cabdb");
        // The collector's free-slot test: 0x800 - [objects + 0x3c] <= 0x66.
        assert!(has(0xbf380, 0xbf3ee, Some(0x800), "mov"), "0xbf3ee");
        // The collector gate reads the header, never 0x800.
        assert!(!rows.iter().any(|r| r.function == 0xbf1c0 && r.imm.is_some()), "bf1c0");

        let table = tsv(&rows, &|_: u32| String::new());
        let table: String = table.lines().map(|l| l.trim_end_matches('\t').to_owned() + "\n").collect();
        let snap = Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/census-slots.tsv");
        if std::env::var_os("H2_UPDATE_SNAPSHOTS").is_some() {
            fs::create_dir_all(snap.parent().unwrap()).unwrap();
            fs::write(&snap, &table).unwrap();
            return;
        }
        match fs::read_to_string(&snap) {
            Ok(want) => assert_eq!(want, table, "the census changed; H2_UPDATE_SNAPSHOTS=1 rewrites {}", snap.display()),
            Err(_) => eprintln!("census-slots: no {}; H2_UPDATE_SNAPSHOTS=1 writes it", snap.display()),
        }
    }
}
