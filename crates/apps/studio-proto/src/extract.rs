//! `h2 studio extract`: tags of a map written out as standard files, with
//! no window and no running Studio (docs/apps/studio/extract.md, "From the
//! command line"). This is the command's words: its help, its arguments as
//! `extract.run`'s params, and how it prints the answer. `h2studio extract`
//! runs it (`studio::extract_cli`).
use std::path::{Path, PathBuf};

use anyhow::Result;
use cli_help::Help;
use serde_json::{Map, Value, json};

pub static HELP: Help = Help {
    name: "h2 studio extract",
    usage: &["h2 studio extract MAP [--tag TAG | --kind KIND | --search WORDS]... [OPTIONS]"],
    summary: "Write tags of a map out as WAV, FLAC, glTF, OBJ, PNG, DDS, JSON and CSV. No Studio needs to run.",
    commands: &[],
    options: &[
        ("--tag <TAG>", "a tag, as group:path; give it again for more"),
        ("--kind <KIND>", "every tag of a kind: sound, model, bitmap, structure, strings or scenario; give it again for more"),
        ("--search <WORDS>", "the tags whose path has these words"),
        ("--out <DIR>", "the folder to write in (default <data>/extract/<map>)"),
        ("--option <KEY[=VALUE]>", "how to write them: flac, obj, dds, up=z, variants=a,b; the docs page lists them"),
        ("--plan", "list the files it would write, and write nothing"),
        ("--json", "print the answer as JSON"),
        ("--disc <ISO>", "the Halo 2 disc (default: $H2_DISC, then disc/halo2.iso)"),
        ("--folder <DIR>", "a folder of .map files, in place of the disc"),
        ("--data <DIR>", "the data folder"),
    ],
    sections: &[(
        "MAP",
        &[
            ("a name", "a map of the disc or folder: lockout, shared"),
            ("a path", "a .map file; its folder gives the maps it shares with"),
        ],
    )],
    examples: &[
        "h2 studio extract lockout --kind bitmap --search metal --out /tmp/metal",
        "h2 studio extract lockout --tag 'weap:objects\\weapons\\rifle\\battle_rifle\\battle_rifle' --option obj",
    ],
    see: &["docs/apps/studio/extract.md"],
};

/// What the command was asked.
#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    /// The disc or folder; the default disc when none.
    pub source: Option<PathBuf>,
    pub data: Option<PathBuf>,
    pub map: String,
    /// List the files, write nothing.
    pub plan: bool,
    pub json: bool,
    /// The params of `extract.plan` and `extract.run`.
    pub params: Value,
}

/// The options that take names, and the words each also takes.
const NAMES: [(&str, &[&str]); 4] = [
    ("variants", &["all"]),
    ("regions", &["all"]),
    ("permutations", &["variant", "each"]),
    ("animations", &["all"]),
];

/// `flac` is true, `up=z` a word, `variants=a,b` a list. Studio checks the
/// key and the value.
fn option(text: &str) -> (String, Value) {
    let Some((key, value)) = text.split_once('=') else {
        return (text.to_owned(), json!(true));
    };
    let value = match (value, NAMES.iter().find(|(k, _)| *k == key)) {
        ("true", _) => json!(true),
        ("false", _) => json!(false),
        (v, Some((_, words))) if !words.contains(&v) => v.split(',').map(str::trim).collect(),
        (v, _) => json!(v),
    };
    (key.to_owned(), value)
}

/// The arguments after `extract`; `None` for `--help`.
pub fn parse(args: &[String]) -> Result<Option<Ask>> {
    let (mut map, mut source, mut data) = (None, None, None);
    let (mut tags, mut kinds, mut options) = (Vec::new(), Vec::new(), Map::new());
    let (mut search, mut out) = (None, None);
    let (mut plan, mut json) = (false, false);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = || it.next().cloned().ok_or_else(|| HELP.error(format!("{arg} needs a value")));
        match arg.as_str() {
            "-h" | "--help" => return Ok(None),
            "--tag" => tags.push(value()?),
            "--kind" => kinds.push(value()?),
            "--search" => search = Some(value()?),
            "--out" => out = Some(value()?),
            "--option" => {
                let (key, value) = option(&value()?);
                options.insert(key, value);
            }
            "--plan" => plan = true,
            "--json" => json = true,
            "--disc" | "--folder" => {
                if source.replace(PathBuf::from(value()?)).is_some() {
                    return Err(HELP.error("give one of --disc and --folder"));
                }
            }
            "--data" => data = Some(PathBuf::from(value()?)),
            word if word.starts_with('-') || map.is_some() => return Err(HELP.unknown(word)),
            word => map = Some(word.to_owned()),
        }
    }
    let mut map = map.ok_or_else(|| HELP.error("expected a map"))?;
    let path = PathBuf::from(&map);
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("map")) {
        if source.is_some() {
            return Err(HELP.error("a .map path takes no --disc or --folder: its own folder is read"));
        }
        let folder = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        source = Some(folder.to_owned());
        map = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    }
    if tags.is_empty() && kinds.is_empty() && search.is_none() {
        return Err(HELP.error("pick tags with --tag, --kind or --search"));
    }
    let mut params = json!({ "options": options });
    for (key, value) in [("query", search), ("out", out)] {
        if let Some(value) = value {
            params[key] = json!(value);
        }
    }
    for (key, list) in [("tags", tags), ("kinds", kinds)] {
        if !list.is_empty() {
            params[key] = json!(list);
        }
    }
    Ok(Some(Ask { source, data, map, plan, json, params }))
}

/// What the command prints for Studio's answer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Printed {
    /// One file per line, or the JSON.
    pub out: String,
    /// What was left out, what failed, and the count.
    pub err: String,
    /// Whether a tag failed.
    pub failed: bool,
}

pub fn print(ask: &Ask, answer: &Value) -> Printed {
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    let rows = list(&answer[if ask.plan { "items" } else { "written" }]);
    let mut p = Printed { failed: rows.iter().any(|r| r["error"].is_string()), ..Printed::default() };
    if ask.json {
        p.out = format!("{answer:#}\n");
        return p;
    }
    for r in &rows {
        for file in list(&r["files"]) {
            p.out += &format!("{}\n", text(&file));
        }
        for note in list(&r["notes"]) {
            p.err += &format!("{}: {}\n", text(&r["tag"]), text(&note));
        }
        if let Some(why) = r["error"].as_str() {
            p.err += &format!("{}: failed: {why}\n", text(&r["tag"]));
        }
    }
    for s in list(&answer["skipped"]) {
        p.err += &format!("{}: skipped: {}\n", text(&s["tag"]), text(&s["why"]));
    }
    let files = answer["files"].as_u64().unwrap_or(0);
    let verb = if ask.plan { "would write" } else { "wrote" };
    p.err += &format!("{verb} {files} file{} in {}\n", if files == 1 { "" } else { "s" }, text(&answer["out"]));
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(args: &[&str]) -> Result<Option<Ask>> {
        parse(&args.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>())
    }

    #[test]
    fn the_arguments_are_extract_runs_params() {
        let a = ask(&[
            "lockout", "--tag", "snd!:a", "--tag", "bitm:b", "--search", "metal wall", "--out", "/tmp/x", "--option", "flac",
            "--option", "up=z", "--option", "variants=red,blue", "--option", "permutations=each", "--option", "materials=false",
            "--disc", "h2.iso",
        ])
        .unwrap()
        .unwrap();
        assert_eq!((a.map.as_str(), a.source.as_deref()), ("lockout", Some(Path::new("h2.iso"))));
        assert!(!a.plan && !a.json);
        assert_eq!(
            a.params,
            json!({
                "tags": ["snd!:a", "bitm:b"], "query": "metal wall", "out": "/tmp/x",
                "options": {"flac": true, "up": "z", "variants": ["red", "blue"], "permutations": "each", "materials": false},
            })
        );
    }

    #[test]
    fn a_map_file_reads_its_own_folder_and_wrong_words_are_refused() {
        let a = ask(&["maps/example.map", "--kind", "sound", "--plan"]).unwrap().unwrap();
        assert_eq!((a.map.as_str(), a.source.as_deref(), a.plan), ("example", Some(Path::new("maps")), true));
        assert_eq!(ask(&["example.map", "--kind", "sound"]).unwrap().unwrap().source.as_deref(), Some(Path::new(".")));
        for (args, why) in [
            (&["lockout"][..], "--tag, --kind or --search"),
            (&["--kind", "sound"], "expected a map"),
            (&["lockout", "--kind"], "needs a value"),
            (&["lockout", "--kidn", "sound"], "--kidn"),
            (&["lockout", "midship", "--kind", "sound"], "midship"),
            (&["a.map", "--kind", "sound", "--disc", "h2.iso"], "own folder"),
            (&["lockout", "--kind", "sound", "--disc", "a", "--folder", "b"], "one of"),
        ] {
            let e = ask(args).unwrap_err().to_string();
            assert!(e.contains(why), "{args:?}: {e}");
        }
        assert_eq!(ask(&["--help"]).unwrap(), None);
    }

    #[test]
    fn files_go_to_stdout_and_the_rest_to_stderr() {
        let mut a = ask(&["lockout", "--kind", "sound"]).unwrap().unwrap();
        let answer = json!({
            "out": "/x", "files": 1, "failed": 1,
            "written": [
                {"tag": "snd!:a", "kind": "sound", "files": ["/x/a.wav"], "notes": ["one range"], "error": null},
                {"tag": "snd!:b", "kind": "sound", "files": [], "notes": [], "error": "no samples"},
            ],
            "skipped": [{"tag": "weap:c", "why": "not a kind"}],
        });
        let p = print(&a, &answer);
        assert_eq!(p.out, "/x/a.wav\n");
        assert_eq!(p.err, "snd!:a: one range\nsnd!:b: failed: no samples\nweap:c: skipped: not a kind\nwrote 1 file in /x\n");
        assert!(p.failed);
        a.json = true;
        assert_eq!(serde_json::from_str::<Value>(&print(&a, &answer).out).unwrap(), answer);
    }

    #[test]
    fn the_help_names_every_flag() {
        cli_help::assert_help_documented!(HELP, &[]);
    }
}
