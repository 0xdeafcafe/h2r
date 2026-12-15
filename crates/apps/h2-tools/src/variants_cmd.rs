//! `h2 variants port|migrate|from-script`: a game type is one `.rules`
//! file with its presets (docs/formats/rules/rules-presets.md), and a
//! `.h2variant` is only the import from Halo 2 and the export a playlist
//! or Live takes. `port` and `migrate` are the import: each variant
//! becomes a preset of its game type's file
//! (`variants::game_type::import`). `from-script` is the export: the
//! `.h2variant` of a script's own variant or of one of its presets
//! (`variants::portable::from_script`, `variants::game_type::from_preset`).
//! Pure over their inputs except `--all-builtins`, which reads the retail
//! built-ins from the disc's main menu map. [`import_inputs`] and
//! [`from_script_bundle`] do the work, so tests run them without a process.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use cli_help::Help;
use rules::ir::OptionValue;
use variants::game_type::{self, ImportError};
use variants::portable::{self, Bundle};
use variants::record::GameVariant;

pub(crate) static HELP: Help = Help {
    name: "h2 variants",
    usage: &[
        "h2 variants port INPUT... [--name <NAME>] [--description <TEXT>] [-o <DIR>]",
        "h2 variants port --all-builtins [DISC] [-o <DIR>]",
        "h2 variants migrate DIR [-o <DIR>]",
        "h2 variants from-script FILE.rules [--preset <NAME> | --option <KEY=VALUE>...] [-o <DIR>]",
    ],
    summary: "Import Halo 2 variants as presets of game type .rules files, and write a preset's .h2variant.",
    commands: &[
        ("port INPUT...", "import each variant as a preset of its game type's .rules file; print each file and preset"),
        ("migrate DIR", "import every .h2variant in DIR the same way; list what does not import and why"),
        ("from-script FILE.rules", "write the .h2variant of the script's own variant, or of one preset, with its source attached"),
    ],
    options: &[
        ("-o, --out <DIR>", "where to write the files (default: .); a game type's file there gains the presets"),
        ("--preset <NAME>", "from-script: the preset whose variant to write"),
        ("--option <KEY=VALUE>", "from-script: set a script option (int, true, false or an enum name); repeats"),
    ],
    sections: &[(
        "PORT OPTIONS",
        &[
            ("--name <NAME>", "the preset's name (one input only)"),
            ("--description <TEXT>", "the preset's about (one input only)"),
            ("--all-builtins", "import every retail built-in variant, read from the disc's mainmenu.map"),
        ],
    )],
    examples: &[
        "h2 variants port slayer.bin --name \"My Slayer\" -o rules",
        "h2 variants port --all-builtins disc/halo2.iso -o rules",
        "h2 variants migrate data/game-variants -o rules",
        "h2 variants from-script slayer.rules --preset Pro -o variants",
    ],
    see: &["docs/formats/rules/rules-presets.md", "docs/formats/variants/variants.md"],
};

pub fn run(words: Vec<String>) -> Result<()> {
    let mut it = words.into_iter();
    let Some(sub) = it.next() else {
        return Err(HELP.error("expected `port`, `migrate` or `from-script`"));
    };
    let rest: Vec<String> = it.collect();
    match sub.as_str() {
        "-h" | "--help" => HELP.exit(),
        "port" => port_cmd(&rest),
        "migrate" => migrate_cmd(&rest),
        "from-script" => from_script_cmd(&rest),
        other => Err(HELP.error(format!("unknown command `{other}`"))),
    }
}

/// The words of every command.
#[derive(Debug, Default, PartialEq)]
struct Parsed {
    inputs: Vec<PathBuf>,
    out: Option<PathBuf>,
    all_builtins: bool,
    name: Option<String>,
    description: Option<String>,
    preset: Option<String>,
    options: Vec<(String, String)>,
}

impl Parsed {
    fn options(&self) -> Vec<(String, OptionValue)> {
        self.options.iter().map(|(k, v)| (k.clone(), OptionValue::parse(v))).collect()
    }

    fn out(&self) -> PathBuf {
        self.out.clone().unwrap_or_else(|| PathBuf::from("."))
    }
}

fn parse_words(words: &[String]) -> Result<Parsed> {
    let mut p = Parsed::default();
    let mut it = words.iter();
    while let Some(w) = it.next() {
        match w.as_str() {
            "-o" | "--out" => p.out = Some(PathBuf::from(it.next().context("-o requires a directory")?)),
            "--all-builtins" => p.all_builtins = true,
            "--name" => p.name = Some(it.next().context("--name requires a name")?.clone()),
            "--description" => {
                p.description = Some(it.next().context("--description requires text")?.clone());
            }
            "--preset" => p.preset = Some(it.next().context("--preset requires a name")?.clone()),
            "--option" => {
                let kv = it.next().context("--option requires <key>=<value>")?;
                let (k, v) = kv
                    .split_once('=')
                    .filter(|(k, _)| !k.is_empty())
                    .with_context(|| format!("--option takes <key>=<value>, not {kv:?}"))?;
                p.options.push((k.to_string(), v.to_string()));
            }
            "-h" | "--help" => HELP.exit(),
            f if !f.starts_with('-') => p.inputs.push(PathBuf::from(f)),
            other => return Err(HELP.unknown(other)),
        }
    }
    Ok(p)
}

/// `port`'s words: inputs or `--all-builtins`, a name and about for one
/// input. A preset takes its options from the record, so `--option` and
/// `--preset` are `from-script`'s.
fn parse(words: &[String]) -> Result<Parsed> {
    let p = parse_words(words)?;
    if p.inputs.is_empty() && !p.all_builtins {
        return Err(HELP.error("expected an INPUT, or --all-builtins"));
    }
    if (p.name.is_some() || p.description.is_some()) && (p.all_builtins || p.inputs.len() > 1) {
        bail!("--name and --description take one input");
    }
    if p.preset.is_some() || !p.options.is_empty() {
        bail!("port takes no --preset or --option: a preset's options are the record's");
    }
    Ok(p)
}

/// `migrate`'s words: one directory and `-o`.
fn parse_migrate(words: &[String]) -> Result<Parsed> {
    let p = parse_words(words)?;
    if p.inputs.len() != 1
        || p.all_builtins
        || p.name.is_some()
        || p.description.is_some()
        || p.preset.is_some()
        || !p.options.is_empty()
    {
        return Err(HELP.error("migrate takes one DIR, with only -o"));
    }
    Ok(p)
}

/// `from-script`'s words: one script, a preset or its options, the directory.
fn parse_from_script(words: &[String]) -> Result<Parsed> {
    let p = parse_words(words)?;
    if p.inputs.len() != 1 || p.all_builtins || p.name.is_some() || p.description.is_some() {
        return Err(HELP.error("from-script takes one FILE.rules, with only --preset, --option and -o"));
    }
    if p.preset.is_some() && !p.options.is_empty() {
        bail!("--preset and --option do not go together: a preset sets its own options");
    }
    Ok(p)
}

/// The bundle of the script in `src`: compiled, verified and held to the
/// budget (`rules::ship`), then the preset named `preset` (any case) through
/// [`game_type::from_preset`], else the script's own variant with
/// `options` through [`portable::from_script`]; the source travels with
/// it. Errors name `label`.
pub fn from_script_bundle(
    label: &str,
    src: &str,
    preset: Option<&str>,
    options: &[(String, OptionValue)],
) -> Result<Bundle, String> {
    let (ir, _) = rules::ship(src).map_err(|e| format!("{label}: {e}"))?;
    let Some(name) = preset else {
        return portable::from_script(&ir, Some(src), options).map_err(|e| format!("{label}: {e}"));
    };
    let presets = rules::lang::diagnose(src).presets;
    let Some(p) = presets.iter().find(|p| p.name.eq_ignore_ascii_case(name)) else {
        let names: Vec<String> = presets.iter().map(|p| format!("{:?}", p.name)).collect();
        return Err(match names.is_empty() {
            true => format!("{label}: no preset {name:?}: the file has none"),
            false => format!("{label}: no preset {name:?}; the file has {}", names.join(", ")),
        });
    };
    game_type::from_preset(&ir, Some(src), p).map_err(|e| format!("{label}: preset {:?}: {e}", p.name))
}

fn from_script_cmd(words: &[String]) -> Result<()> {
    let p = parse_from_script(words)?;
    let path = &p.inputs[0];
    let label = path.display().to_string();
    let src = std::fs::read_to_string(path).with_context(|| format!("reading {label}"))?;
    let b = match from_script_bundle(&label, &src, p.preset.as_deref(), &p.options()) {
        Ok(b) => b,
        Err(e) => bail!("{e}"),
    };
    let dir = p.out();
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    println!("{}", write_bundle(&dir, &b)?);
    Ok(())
}

/// Writes `b` into `dir` under its name; returns the line `from-script`
/// prints: its id and path.
fn write_bundle(dir: &Path, b: &Bundle) -> Result<String> {
    let path = dir.join(portable::file_name(&b.name));
    let pretty = serde_json::to_string_pretty(b).expect("plain data serializes");
    std::fs::write(&path, pretty + "\n").with_context(|| format!("writing {}", path.display()))?;
    Ok(format!("{}  {}", b.id(), path.display()))
}

/// One variant to import: its record, the name and about its preset
/// takes, and the script source the file carries, if any.
#[derive(Debug, Clone)]
pub struct Input {
    pub label: String,
    pub variant: GameVariant,
    pub name: String,
    pub about: Option<String>,
    pub carried: Option<String>,
}

/// Reads one input's bytes (a raw record, a saved-variant file, a hopper
/// slot or a `.h2variant` of either version, as
/// [`portable::port_input`] takes them): a `.h2variant` gives its name,
/// description and the script source it carries.
pub fn read_input(label: &str, bytes: &[u8]) -> Result<Input, String> {
    let first = bytes.iter().find(|b| !b.is_ascii_whitespace());
    if first == Some(&b'{') {
        let text = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
        let b = portable::read(text).map_err(|e| e.to_string())?;
        let variant = b.variant().map_err(|e| e.to_string())?;
        let about = (!b.description.is_empty()).then(|| b.description.clone());
        // A script of several files does not compile from its root alone;
        // the import says so.
        let carried = b.script.and_then(|s| s.source);
        return Ok(Input { label: label.to_string(), variant, name: b.name, about, carried });
    }
    let (variant, about) = portable::port_input(bytes).map_err(|e| e.to_string())?;
    Ok(Input { label: label.to_string(), name: variant.name(), variant, about, carried: None })
}

/// What one input became.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// A preset of `file`; `lost` names what it could not carry.
    Preset { file: String, preset: String, lost: Vec<String> },
    /// `file` already holds this preset as `preset`.
    Already { file: String, preset: String },
}

/// The import of a run: the game type files to write (file name, text)
/// and one outcome or refusal per input, in order.
#[derive(Debug, Default)]
pub struct Imported {
    pub files: BTreeMap<String, String>,
    pub results: Vec<(String, Result<Outcome, String>)>,
}

/// A script's file name: `rules "King of the Hill"` is
/// `king_of_the_hill.rules`.
pub fn file_name_of(title: &str) -> String {
    let mut s = String::new();
    for c in title.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            s.push(c);
        } else if !s.is_empty() && !s.ends_with('_') {
            s.push('_');
        }
    }
    let stem = s.trim_end_matches('_');
    format!("{}.rules", if stem.is_empty() { "game_type" } else { stem })
}

/// The `rules "<name>"` of `text`, when it parses.
fn title_of(text: &str) -> Option<String> {
    rules::lang::diagnose(text).ir.map(|ir| ir.header.name)
}

/// The scripts a record may name with no source carried: the built-ins
/// and examples, by their IR's 8-byte hash prefix.
fn known_scripts() -> Vec<([u8; 8], &'static str)> {
    let mut out = Vec::new();
    let builtins = (0..=u8::MAX).filter_map(rules::builtin::builtin);
    let examples = rules::builtin::examples().iter().map(|&(_, src)| src);
    for src in builtins.chain(examples) {
        if let Ok(ir) = rules::compile(src) {
            out.push((ir.id().0[..8].try_into().unwrap(), src));
        }
    }
    out
}

/// Imports `inputs` as presets ([`game_type::import`]). A game type's
/// file is `<script name snake_case>.rules` (another number when that name
/// is a different game type's); `on_disk` gives the current text of a file
/// in the output directory, which the presets join. A file on disk that
/// does not compile is never rewritten: its game type goes to the next
/// name. `known` also holds the source every input carries, so a variant
/// whose file carries no source finds its script in another input.
pub fn import_inputs(inputs: &[Input], on_disk: &dyn Fn(&str) -> Option<String>) -> Imported {
    let mut known = known_scripts().into_iter().map(|(p, s)| (p, s.to_string())).collect::<Vec<_>>();
    for i in inputs {
        if let Some(src) = &i.carried
            && let Ok(ir) = rules::compile(src)
        {
            known.push((ir.id().0[..8].try_into().unwrap(), src.clone()));
        }
    }
    let mut out = Imported::default();
    // Game type name -> file name, once chosen.
    let mut chosen: BTreeMap<String, String> = BTreeMap::new();
    for input in inputs {
        let result = import_one(input, &known, &mut out.files, &mut chosen, on_disk);
        out.results.push((input.label.clone(), result));
    }
    out
}

fn import_one(
    input: &Input,
    known: &[([u8; 8], String)],
    files: &mut BTreeMap<String, String>,
    chosen: &mut BTreeMap<String, String>,
    on_disk: &dyn Fn(&str) -> Option<String>,
) -> Result<Outcome, String> {
    let file_for = |title: &str, files: &BTreeMap<String, String>, chosen: &BTreeMap<String, String>| {
        if let Some(f) = chosen.get(title) {
            return f.clone();
        }
        let base = file_name_of(title);
        let stem = base.trim_end_matches(".rules").to_string();
        for n in 1.. {
            let name = if n == 1 { base.clone() } else { format!("{stem}_{n}.rules") };
            if chosen.values().any(|f| *f == name) {
                continue;
            }
            match files.get(&name).cloned().or_else(|| on_disk(&name)) {
                None => return name,
                Some(text) if title_of(&text).as_deref() == Some(title) => return name,
                Some(_) => continue,
            }
        }
        unreachable!()
    };
    let existing = |title: &str| {
        let name = file_for(title, files, chosen);
        files.get(&name).cloned().or_else(|| on_disk(&name))
    };
    let known_fn = |prefix: &[u8; 8]| known.iter().find(|(p, _)| p == prefix).map(|(_, s)| s.clone());
    let got = game_type::import(
        &input.variant,
        &input.name,
        input.about.as_deref(),
        input.carried.as_deref(),
        &known_fn,
        &existing,
    )
    .map_err(|e: ImportError| e.to_string())?;
    let file = file_for(&got.game_type, files, chosen);
    chosen.insert(got.game_type.clone(), file.clone());
    // A preset the file holds already, under the name asked for: the same
    // import run again adds nothing. The file is the one the import began
    // from (a bundle's own source, say), without the repeat.
    if let Some(same) = already_there(&got.source, &got.preset, &input.name) {
        if !files.contains_key(&file) && on_disk(&file).is_none() {
            let base = rules::preset::splice(&got.source, &got.preset, None).unwrap_or(got.source);
            files.insert(file.clone(), base);
        }
        return Ok(Outcome::Already { file, preset: same });
    }
    files.insert(file.clone(), got.source);
    Ok(Outcome::Preset { file, preset: got.preset, lost: got.lost })
}

/// The name of the preset of `source` that its preset `added` repeats
/// (asked for as `asked`), when the import gave it a free name only because
/// the file had one of that name with the same values.
fn already_there(source: &str, added: &str, asked: &str) -> Option<String> {
    if added.eq_ignore_ascii_case(asked.trim()) {
        return None;
    }
    let presets = rules::lang::diagnose(source).presets;
    let old = presets.iter().find(|p| p.name.eq_ignore_ascii_case(asked.trim()))?;
    let new = presets.iter().find(|p| p.name == added)?;
    let same = rules::preset::Preset { name: old.name.clone(), ..new.clone() };
    (same == *old).then(|| old.name.clone())
}

/// What `port` and `migrate` print for one result: a line for stdout, or
/// for stderr (a warning or a refusal), and whether it failed.
fn outcome_lines(dir: &Path, label: &str, result: &Result<Outcome, String>) -> (Option<String>, Option<String>, bool) {
    match result {
        Ok(Outcome::Preset { file, preset, lost }) => {
            let path = dir.join(file).display().to_string();
            let warn = (!lost.is_empty())
                .then(|| format!("warning: {label}: preset {preset:?} does not carry {}", lost.join(", ")));
            (Some(format!("{path}: preset {preset:?}")), warn, false)
        }
        Ok(Outcome::Already { file, preset }) => {
            let path = dir.join(file).display().to_string();
            (Some(format!("{path}: preset {preset:?} (already there)")), None, false)
        }
        Err(e) => (None, Some(format!("{label}: {e}")), true),
    }
}

/// Writes the game type files into `dir` and prints each result; the
/// number of inputs that did not import.
fn write_imported(dir: &Path, imported: &Imported) -> Result<usize> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    for (name, text) in &imported.files {
        let path = dir.join(name);
        std::fs::write(&path, text).with_context(|| format!("writing {}", path.display()))?;
    }
    let mut failed = 0;
    for (label, result) in &imported.results {
        let (out, err, bad) = outcome_lines(dir, label, result);
        if let Some(l) = out {
            println!("{l}");
        }
        if let Some(l) = err {
            eprintln!("{l}");
        }
        failed += usize::from(bad);
    }
    Ok(failed)
}

/// The text of `name` in `dir`, if there is one.
fn disk_reader(dir: &Path) -> impl Fn(&str) -> Option<String> + '_ {
    move |name| std::fs::read_to_string(dir.join(name)).ok()
}

fn port_cmd(words: &[String]) -> Result<()> {
    let p = parse(words)?;
    let dir = p.out();
    let mut inputs = Vec::new();
    let mut failed = 0;
    if p.all_builtins {
        for (name, v) in retail_builtins(p.inputs.first().map(PathBuf::as_path))? {
            inputs.push(Input { label: name.clone(), variant: v, name, about: None, carried: None });
        }
    } else {
        for path in &p.inputs {
            let label = path.display().to_string();
            let bytes = std::fs::read(path).with_context(|| format!("reading {label}"))?;
            match read_input(&label, &bytes) {
                Ok(mut i) => {
                    if let Some(n) = &p.name {
                        i.name = n.clone();
                    }
                    if p.description.is_some() {
                        i.about = p.description.clone();
                    }
                    inputs.push(i);
                }
                Err(e) => {
                    eprintln!("{label}: {e}");
                    failed += 1;
                }
            }
        }
    }
    let imported = import_inputs(&inputs, &disk_reader(&dir));
    failed += write_imported(&dir, &imported)?;
    if failed > 0 {
        bail!("{failed} variant(s) not imported");
    }
    Ok(())
}

/// Every `.h2variant` in `dir`, by name, read as [`read_input`] reads
/// them; a file that does not read is a refusal with its reason.
pub fn migrate_inputs(dir: &Path) -> Result<(Vec<Input>, Vec<(String, String)>)> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
        .with_context(|| format!("reading {}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_file() && p.extension().and_then(|e| e.to_str()) == Some(portable::EXTENSION))
        .collect();
    paths.sort();
    let mut inputs = Vec::new();
    let mut refused = Vec::new();
    for path in paths {
        let label = path.display().to_string();
        match std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| read_input(&label, &b)) {
            Ok(i) => inputs.push(i),
            Err(e) => refused.push((label, e)),
        }
    }
    Ok((inputs, refused))
}

/// `migrate DIR`: the `.h2variant` files of a `game-variants` folder
/// imported as presets. The input files are only read.
fn migrate_cmd(words: &[String]) -> Result<()> {
    let p = parse_migrate(words)?;
    let (inputs, refused) = migrate_inputs(&p.inputs[0])?;
    if inputs.is_empty() && refused.is_empty() {
        bail!("{} holds no .{} files", p.inputs[0].display(), portable::EXTENSION);
    }
    let dir = p.out();
    let imported = import_inputs(&inputs, &disk_reader(&dir));
    let mut failed = write_imported(&dir, &imported)?;
    for (label, why) in &refused {
        eprintln!("{label}: {why}");
        failed += 1;
    }
    if failed > 0 {
        bail!("{failed} variant(s) not imported");
    }
    Ok(())
}

/// The retail built-in variants, built as the game builds them at load
/// (`variants::Schema::build`) from the disc's `goof` tag.
fn retail_builtins(disc: Option<&Path>) -> Result<Vec<(String, GameVariant)>> {
    let disc = match disc {
        Some(d) => d.to_path_buf(),
        None => crate::default_disc()
            .context("--all-builtins needs the disc: the retail built-ins are in mainmenu.map")?,
    };
    let mut map = crate::maps::load_map("mainmenu", Some(disc.clone()))
        .with_context(|| format!("reading mainmenu.map from the disc {}", disc.display()))?;
    let schema = variants::Schema::from_map(&mut map, tags::Language::English)
        .context("reading the built-in variants from mainmenu.map")?;
    schema
        .builtins
        .iter()
        .map(|b| {
            let v = schema
                .build(b)
                .with_context(|| format!("building the built-in {:?}", b.name))?;
            Ok((b.name.clone(), v))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn help_documents_every_flag() {
        cli_help::assert_help_documented!(super::HELP, &[]);
    }

    use super::*;
    use variants::record::{GameType, SettingId};

    fn words(s: &str) -> Vec<String> {
        s.split_whitespace().map(str::to_string).collect()
    }

    fn slayer(name: &str, score: i32) -> GameVariant {
        let mut v = GameVariant::stock(GameType::Slayer).unwrap();
        v.set_name(name).unwrap();
        let (_, row) = rules::settings::named("score_limit").unwrap();
        v.set(SettingId(row.setting(GameType::Slayer.engine() as u8).unwrap()), score).unwrap();
        v
    }

    fn input(label: &str, bytes: &[u8]) -> Input {
        read_input(label, bytes).unwrap()
    }

    /// An outcome without what it lost: a retail record on Slayer's index
    /// keeps type-area values the `uses slayer` file's record (on the script
    /// index) has no place for, which `game_type::import` names.
    fn placed(o: Outcome) -> Outcome {
        match o {
            Outcome::Preset { file, preset, .. } => Outcome::Preset { file, preset, lost: vec![] },
            o => o,
        }
    }

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("h2-variants-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn parses_port_words() {
        let p = parse(&words("a.bin b.h2variant -o out")).unwrap();
        assert_eq!(p.inputs, [PathBuf::from("a.bin"), PathBuf::from("b.h2variant")]);
        assert_eq!(p.out, Some(PathBuf::from("out")));
        assert!(parse(&words("--all-builtins")).unwrap().all_builtins);
        assert!(parse(&[]).is_err());
        assert!(parse(&words("a --bogus")).is_err());
        assert!(parse(&words("a --script builtin")).is_err(), "--script is gone");
        assert!(parse(&words("a --option a=1")).is_err());
        assert!(parse(&words("a --preset Pro")).is_err());
        let p = parse(&["a.bin".into(), "--name".into(), "Big Hill".into(), "--description".into(), "More".into()]).unwrap();
        assert_eq!(p.name.as_deref(), Some("Big Hill"));
        assert_eq!(p.description.as_deref(), Some("More"));
        assert!(parse(&words("a b --name Two")).is_err());
        assert!(parse(&words("--all-builtins --description x")).is_err());
        // migrate: one directory and -o.
        assert_eq!(parse_migrate(&words("gv -o rules")).unwrap().inputs, [PathBuf::from("gv")]);
        assert!(parse_migrate(&words("a b")).is_err());
        assert!(parse_migrate(&words("a --name X")).is_err());
    }

    #[test]
    fn snake_case_file_names() {
        assert_eq!(file_name_of("King of the Hill"), "king_of_the_hill.rules");
        assert_eq!(file_name_of("Slayer+"), "slayer.rules");
        assert_eq!(file_name_of("  "), "game_type.rules");
        assert_eq!(file_name_of("CTF: 1-Flag"), "ctf_1_flag.rules");
    }

    #[test]
    fn port_imports_each_kind_of_input_into_one_game_type_file() {
        let v = slayer("Quick", 15);
        let raw = v.to_bytes().to_vec();
        let save = variants::save::encode_file(&v, &variants::save::RUNTIME_KEY);
        let v1 = portable::export(&slayer("Old", 20)).into_bytes();
        let inputs = vec![input("raw", &raw), input("save", &save), input("v1", &v1)];
        assert_eq!(inputs[2].name, "Old");
        let got = import_inputs(&inputs, &|_| None);
        assert_eq!(got.files.keys().collect::<Vec<_>>(), ["slayer.rules"]);
        let outcomes: Vec<Outcome> = got.results.iter().map(|(_, r)| placed(r.clone().unwrap())).collect();
        assert_eq!(
            outcomes,
            [
                Outcome::Preset { file: "slayer.rules".into(), preset: "Quick".into(), lost: vec![] },
                // The save is the same record: the file has it already.
                Outcome::Already { file: "slayer.rules".into(), preset: "Quick".into() },
                Outcome::Preset { file: "slayer.rules".into(), preset: "Old".into(), lost: vec![] },
            ]
        );
        let text = &got.files["slayer.rules"];
        assert!(text.starts_with("rules \"Slayer\" 1\ntype slayer\nuses slayer\n"), "{text}");
        let c = rules::lang::diagnose(text);
        let ir = c.ir.unwrap();
        assert_eq!(c.presets.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Quick", "Old"]);
        let made = game_type::record_for_preset(&ir, &c.presets[0]).unwrap();
        assert_eq!(made.get(SettingId(2)), v.get(SettingId(2)));
        // A short file is refused by name.
        assert!(read_input("short", &[0; 4]).is_err());
    }

    #[test]
    fn port_joins_the_file_on_disk_and_never_rewrites_one_it_cannot_read() {
        let dir = temp("port-disk");
        let inputs = vec![input("a", &slayer("Quick", 15).to_bytes())];
        let first = import_inputs(&inputs, &disk_reader(&dir));
        write_imported(&dir, &first).unwrap();
        // The same import again adds nothing; another preset joins.
        let again = import_inputs(&[inputs[0].clone(), input("b", &slayer("Long", 40).to_bytes())], &disk_reader(&dir));
        assert_eq!(again.results[0].1, Ok(Outcome::Already { file: "slayer.rules".into(), preset: "Quick".into() }));
        assert_eq!(placed(again.results[1].1.clone().unwrap()), Outcome::Preset { file: "slayer.rules".into(), preset: "Long".into(), lost: vec![] });
        // A file of that name that is not this game type, or does not
        // compile, is left alone.
        std::fs::write(dir.join("slayer.rules"), "rules \"Slayer\" 1\ntype slayer\nnope\n").unwrap();
        let other = import_inputs(&inputs, &disk_reader(&dir));
        assert_eq!(other.files.keys().collect::<Vec<_>>(), ["slayer_2.rules"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    const COUNT: &str = "rules \"Count Up\" 1\ntype slayer\noption kill_points: int 1..5 = 1\non kill(victim, killer) {\n    if let k = killer {\n        score(k, kill_points)\n    }\n}\n\npreset \"Pro\" {\n    score_limit = 50\n    kill_points = 2\n}\n";

    #[test]
    fn migrate_reads_each_bundles_own_script_and_names_what_does_not_import() {
        let dir = temp("migrate");
        let out = dir.join("rules");
        let pro = from_script_bundle("count.rules", COUNT, Some("Pro"), &[]).unwrap();
        std::fs::write(dir.join("Pro.h2variant"), serde_json::to_string_pretty(&pro).unwrap()).unwrap();
        // A bundle whose record names a script it does not carry, and no
        // input or built-in has.
        let mut rec = pro.variant().unwrap();
        rec.set_name("Bare").unwrap();
        let mut e = rec.ext();
        e.script.prefix = [9; 8];
        rec.set_ext(&e).unwrap();
        let orphan = portable::export(&rec);
        std::fs::write(dir.join("Orphan.h2variant"), &orphan).unwrap();
        std::fs::write(dir.join("Broken.h2variant"), "{ not json").unwrap();
        std::fs::write(dir.join("Retail.h2variant"), portable::export(&slayer("Retail", 12))).unwrap();
        std::fs::write(dir.join("notes.txt"), "not a variant").unwrap();

        let (inputs, refused) = migrate_inputs(&dir).unwrap();
        assert_eq!(refused.len(), 1, "{refused:?}");
        assert!(refused[0].0.ends_with("Broken.h2variant"));
        let got = import_inputs(&inputs, &disk_reader(&out));
        write_imported(&out, &got).unwrap();
        let by: BTreeMap<String, Result<Outcome, String>> = got
            .results
            .iter()
            .map(|(l, r)| (Path::new(l).file_name().unwrap().to_string_lossy().into_owned(), r.clone()))
            .collect();
        assert_eq!(by["Pro.h2variant"], Ok(Outcome::Already { file: "count_up.rules".into(), preset: "Pro".into() }));
        assert_eq!(placed(by["Retail.h2variant"].clone().unwrap()), Outcome::Preset { file: "slayer.rules".into(), preset: "Retail".into(), lost: vec![] });
        let why = by["Orphan.h2variant"].as_ref().unwrap_err();
        assert!(why.contains("whose source is not at hand (hash prefix 0909090909090909)"), "{why}");
        // The script's file is its own source with its presets; the inputs
        // are untouched.
        assert_eq!(std::fs::read_to_string(out.join("count_up.rules")).unwrap(), COUNT);
        assert_eq!(std::fs::read_to_string(dir.join("Orphan.h2variant")).unwrap(), orphan);
        assert!(dir.join("Broken.h2variant").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn port_prints_each_preset_and_warns_of_what_it_lost() {
        let dir = Path::new("out");
        let ok = Ok(Outcome::Preset { file: "slayer.rules".into(), preset: "Quick".into(), lost: vec!["setting 29".into()] });
        let (out, warn, bad) = outcome_lines(dir, "q.bin", &ok);
        assert_eq!(out.as_deref(), Some(format!("{}: preset \"Quick\"", dir.join("slayer.rules").display()).as_str()));
        assert_eq!(warn.as_deref(), Some("warning: q.bin: preset \"Quick\" does not carry setting 29"));
        assert!(!bad);
        let (out, warn, bad) = outcome_lines(dir, "q.bin", &Err("why".into()));
        assert_eq!((out, warn.as_deref(), bad), (None, Some("q.bin: why"), true));
    }

    #[test]
    fn parses_from_script_words() {
        let p = parse_from_script(&words("swat.rules -o out --option a=1")).unwrap();
        assert_eq!(p.inputs, [PathBuf::from("swat.rules")]);
        assert_eq!(p.out, Some(PathBuf::from("out")));
        assert_eq!(p.options, [("a".to_string(), "1".to_string())]);
        assert_eq!(parse_from_script(&words("swat.rules --preset Pro")).unwrap().preset.as_deref(), Some("Pro"));
        assert!(parse_from_script(&[]).is_err());
        assert!(parse_from_script(&words("a.rules b.rules")).is_err());
        assert!(parse_from_script(&words("a.rules --name X")).is_err());
        assert!(parse_from_script(&words("a.rules --preset P --option a=1")).is_err());
        assert!(parse_from_script(&words("--all-builtins")).is_err());
    }

    const SWAT: &str = "rules \"SWAT\" 1
type slayer
uses slayer
about \"No shields. 50 points to win.\"
settings {
    score_limit = 50
    shields = none
}
";

    #[test]
    fn from_script_writes_the_scripts_own_variant() {
        let b = from_script_bundle("swat.rules", SWAT, None, &[]).unwrap();
        assert_eq!(b.name, "SWAT");
        assert_eq!(b.description, "No shields. 50 points to win.");
        assert_eq!(b.game_type, "Slayer");
        // This SWAT sets no team play, so its record moves to the script index
        // (`variants::portable::plays_teams` keeps only team scripts on Slayer's).
        assert_eq!(b.engine, variants::GameType::Script.engine());
        let v = b.variant().unwrap();
        assert_eq!(v.get(variants::SettingId(2)), Some(50));
        assert_eq!(v.get(variants::SettingId(19)), Some(1));
        assert_eq!(b.script.as_ref().unwrap().source.as_deref(), Some(SWAT));
        // The same script, the same file.
        assert_eq!(from_script_bundle("swat.rules", SWAT, None, &[]).unwrap().id(), b.id());

        let dir = temp("from-script");
        let line = write_bundle(&dir, &b).unwrap();
        assert_eq!(line, format!("{}  {}", b.id(), dir.join("SWAT.h2variant").display()));
        let text = std::fs::read_to_string(dir.join("SWAT.h2variant")).unwrap();
        assert_eq!(portable::read(&text).unwrap(), b);
        std::fs::remove_dir_all(&dir).unwrap();

        // Refusals name the file: a compile error, a record the game would
        // not keep, an option the script lacks.
        let e = from_script_bundle("x.rules", "rules \"X\" 1\ntype slayer\n", None, &[]).unwrap_err();
        assert!(e.starts_with("x.rules: "), "{e}");
        let jugg = "rules \"J\" 1\ntype juggernaut\nuses juggernaut\nsettings { team_play = true }\n";
        assert_eq!(
            from_script_bundle("j.rules", jugg, None, &[]).unwrap_err(),
            "j.rules: the game would not keep the record: Juggernaut is never team play"
        );
        let e = from_script_bundle("swat.rules", SWAT, None, &[("nope".into(), OptionValue::Int(1))]).unwrap_err();
        assert_eq!(e, "swat.rules: the option values: the script has no option \"nope\"");
    }

    #[test]
    fn from_script_writes_a_presets_variant() {
        let b = from_script_bundle("count.rules", COUNT, Some("pro"), &[]).unwrap();
        assert_eq!(b.name, "Pro");
        assert_eq!(b.script.as_ref().unwrap().source.as_deref(), Some(COUNT));
        let (ir, _) = rules::ship(COUNT).unwrap();
        let presets = rules::lang::diagnose(COUNT).presets;
        assert_eq!(b, game_type::from_preset(&ir, Some(COUNT), &presets[0]).unwrap());
        // It names the same script as the script's own variant.
        let own = from_script_bundle("count.rules", COUNT, None, &[]).unwrap();
        assert_eq!(own.script.as_ref().unwrap().hash, b.script.as_ref().unwrap().hash);
        assert_ne!(own.id(), b.id());
        assert_eq!(
            from_script_bundle("count.rules", COUNT, Some("Quick"), &[]).unwrap_err(),
            "count.rules: no preset \"Quick\"; the file has \"Pro\""
        );
        assert_eq!(
            from_script_bundle("swat.rules", SWAT, Some("Pro"), &[]).unwrap_err(),
            "swat.rules: no preset \"Pro\": the file has none"
        );
    }
}
