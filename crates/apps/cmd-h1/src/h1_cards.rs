//! `h2 h1 cards`: Halo 1 levels' menu pictures, rendered from their card
//! cameras (docs/games/h1/level-cards.md).
//!
//! Each card of the game's set (`content/halo1/cards/<level>.card.yaml`)
//! whose level the tag store has is rendered by Studio's `card.render` on
//! a headless `h2-editor --serve` (or a running editor, `--socket`): the
//! level built from the store under its native sandbox, drawn at 880x828.
//! The PNG goes to every place the UI reads the level's picture from
//! (`workspace::card::destinations`); a multiplayer package's manifest
//! names it as its `image`. With no GPU adapter the run stops with that
//! named; no other picture stands in.
//!
//! `--init` writes the cards a level lacks from its Halo 1 map's player
//! spawns and BSP bounds (`workspace::card::default_camera`).

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use agent_proto::{CallError, Client};
use anyhow::{Context, Result, bail};
use cli_help::Help;
use h1_map::H1Map;
use serde_json::{Value, json};
use studio_proto::method as m;
use workspace::card::{self, CardCamera, LevelKind, Spawn};

pub static HELP: Help = Help {
    name: "h2 h1 cards",
    usage: &[
        "h2 h1 cards [--only LEVEL]... [--data DIR] [--disc ISO] [--socket PATH]",
        "h2 h1 cards --init ISO|MAP... [--to DIR] [--force]",
    ],
    summary: "Render each Halo 1 level's menu picture from its card camera.",
    commands: &[],
    options: &[
        ("--only <LEVEL>", "render only this level; repeatable"),
        ("--data <DIR>", "the data root holding the tag store (default: h2's)"),
        ("--disc <ISO>", "the Halo 2 disc (or extracted folder) the cards read default.xbe and shared maps from (default: $H2_DISC, else disc/halo2.iso)"),
        ("--socket <PATH>", "use a running Studio instead of starting one headless"),
        ("--init", "write the cards the given levels lack, from their spawns and BSP bounds"),
        ("--to <DIR>", "with --init: where the cards go (default: content/halo1/cards)"),
        ("--force", "with --init: write every card again"),
    ],
    sections: &[
        (
            "WHERE PICTURES GO",
            &[
                ("campaign level", "<data>/campaigns/halo1/cards/<level>.png"),
                ("multiplayer map", "preview.png in its folder under <data>/tags/halo1/levels/"),
            ],
        ),
        (
            "NOTES",
            &[
                ("size", "880x828, the level alone"),
                ("no GPU", "the run fails naming it; no other picture stands in"),
                ("missing level", "a level the store lacks is skipped and said"),
            ],
        ),
    ],
    examples: &["h2 h1 cards", "h2 h1 cards --only a30", "h2 h1 cards --init disc/halo1.iso"],
    see: &["docs/games/h1/level-cards.md"],
};

#[derive(Debug, Default, PartialEq)]
pub struct Args {
    pub only: Vec<String>,
    pub data: Option<PathBuf>,
    pub disc: Option<PathBuf>,
    pub socket: Option<PathBuf>,
    pub init: Vec<PathBuf>,
    pub to: Option<PathBuf>,
    pub force: bool,
}

pub fn parse(args: &[String]) -> Result<Args, String> {
    let mut a = Args::default();
    let mut init = false;
    let mut it = args.iter();
    while let Some(x) = it.next() {
        let mut value = |what: &str| it.next().cloned().ok_or(format!("{x} needs {what}"));
        match x.as_str() {
            "--only" => a.only.push(value("a level")?.to_ascii_lowercase()),
            "--data" => a.data = Some(value("a directory")?.into()),
            "--disc" => a.disc = Some(value("the Halo 2 disc")?.into()),
            "--socket" => a.socket = Some(value("a path")?.into()),
            "--to" => a.to = Some(value("a directory")?.into()),
            "--force" => a.force = true,
            "--init" => init = true,
            s if s.starts_with('-') => return Err(format!("unknown option {s}")),
            s if init => a.init.push(s.into()),
            s => return Err(format!("unexpected {s}")),
        }
    }
    if init && a.init.is_empty() {
        return Err("--init needs a Halo 1 disc or .map files".into());
    }
    if !init && (a.to.is_some() || a.force) {
        return Err("--to and --force go with --init".into());
    }
    Ok(a)
}

/// `h2 h1 cards ...`.
pub fn run(args: &[String]) -> Result<()> {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        HELP.exit();
    }
    let a = parse(args).map_err(|e| crate::h1_cmd::parse_failed(&HELP, e))?;
    if !a.init.is_empty() {
        let to = a
            .to
            .clone()
            .unwrap_or_else(|| crate::repo_root().join("content/halo1/cards"));
        return init(&a.init, &to, a.force);
    }
    let data = a.data.clone().unwrap_or_else(content::store::default_data_root);
    let disc = halo2_disc(a.disc.clone(), std::env::var_os("H2_DISC").map(PathBuf::from), crate::repo_root().join("disc").join("halo2.iso"));
    let s = render(&data, &a.only, a.socket.as_deref(), disc.as_deref(), &mut |l| println!("{l}"))?;
    println!("{} rendered, {} skipped (not in the store), {} failed", s.rendered, s.skipped.len(), s.failed.len());
    if !s.failed.is_empty() {
        let names: Vec<&str> = s.failed.iter().map(|(l, _)| l.as_str()).collect();
        bail!("{} card(s) did not render: {} (each is said above; `h2 h1 cards --only <level>` retries one)", s.failed.len(), names.join(", "));
    }
    Ok(())
}

/// The Halo 2 disc the cards read from: `--disc`, else `$H2_DISC`, else
/// the repo's `disc/halo2.iso` when it is there; `None` otherwise.
pub fn halo2_disc(arg: Option<PathBuf>, env: Option<PathBuf>, repo_disc: PathBuf) -> Option<PathBuf> {
    arg.or(env).or_else(|| repo_disc.exists().then_some(repo_disc))
}

/// What a run did.
#[derive(Debug, Default)]
pub struct Summary {
    pub rendered: usize,
    pub skipped: Vec<String>,
    /// Levels whose card did not render, each with why. The run goes on to
    /// the next level; the caller says these and decides the exit.
    pub failed: Vec<(String, String)>,
}

/// An error that ends the whole run, not one level's card: no GPU, or the
/// editor gone.
#[derive(Debug)]
struct Fatal(String);

impl std::fmt::Display for Fatal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Fatal {}

/// Renders the cards of `only` (every card with none) into `data`. A level
/// whose card does not render (it does not build, its BSPs do not load, its
/// entry does not read) is named in [`Summary::failed`] and the run goes on;
/// no GPU or a lost editor ends it. A level the store lacks is skipped
/// unless `only` names it. `halo2` is the Halo 2 disc each card's built map
/// takes its `default.xbe` (the scene palette) and shared maps from; `None`
/// leaves them to what lies beside the built map, which is nothing.
pub fn render(data: &Path, only: &[String], socket: Option<&Path>, halo2: Option<&Path>, say: &mut dyn FnMut(String)) -> Result<Summary> {
    let mut ed = Editor::start(data, socket)?;
    let list = ed.call(m::CARD_LIST, json!({}))?;
    for p in list["problems"].as_array().into_iter().flatten() {
        say(format!("card: {}", p.as_str().unwrap_or_default()));
    }
    let cards = list["cards"].as_array().cloned().unwrap_or_default();
    for want in only {
        if !cards.iter().any(|c| c["level"] == json!(want)) {
            bail!("no card for {want} in the game's packages (content/halo1/cards/{want}.card.yaml)");
        }
    }
    let mut s = Summary::default();
    for c in &cards {
        let level = c["level"].as_str().unwrap_or_default().to_owned();
        if !only.is_empty() && !only.contains(&level) {
            continue;
        }
        // In the store, but its entry does not read here (a Studio older
        // than the import, say): named, never "not in the store".
        if let Some(e) = c["store_error"].as_str() {
            let why = format!("Studio cannot read the store's entry: {e} (an h2-editor built before this h2 may not know its format)");
            say(format!("{level}: card not rendered: {why}"));
            s.failed.push((level, why));
            continue;
        }
        if c["in_store"] != json!(true) {
            if !only.is_empty() {
                bail!("{level}: the tag store has no such Halo 1 level (`h2 import halo1` imports it)");
            }
            say(format!("{level}: not in the store; skipped"));
            s.skipped.push(level);
            continue;
        }
        match card_of(&mut ed, &level, c, halo2, say) {
            Ok(()) => s.rendered += 1,
            Err(e) if e.downcast_ref::<Fatal>().is_some() => return Err(e),
            Err(e) => {
                let mut why = format!("{e:#}");
                if why.contains("cache size limit") {
                    // The limit a Halo 1 campaign level builds under is the
                    // native campaign slot's (`level_sandbox::file_size_limit`);
                    // an editor older than this h2 has retail's.
                    why.push_str(&format!(" (rendered by {}: an h2-editor older than this h2 builds with older file size limits)", ed.describe()));
                }
                say(format!("{level}: card not rendered: {why}"));
                s.failed.push((level, why));
            }
        }
    }
    Ok(s)
}

/// One level's card: rendered by the editor and placed where the UI reads it.
fn card_of(ed: &mut Editor, level: &str, c: &Value, halo2: Option<&Path>, say: &mut dyn FnMut(String)) -> Result<()> {
    let started = Instant::now();
    let mut params = json!({ "level": level, "discard": ed.own });
    if let Some(disc) = halo2 {
        params["halo2"] = json!(disc);
    }
    let r = ed
        .call(m::CARD_RENDER, params)
        .with_context(|| format!("{level}: card.render"))?;
    if let Some(e) = r.get("native_errors") {
        bail!("{level}: BSPs did not load for the native renderer: {e}");
    }
    let png = PathBuf::from(r["path"].as_str().unwrap_or_default());
    let dests: Vec<PathBuf> = c["destinations"].as_array().into_iter().flatten().filter_map(|d| d.as_str().map(PathBuf::from)).collect();
    place(&png, &dests).with_context(|| level.to_owned())?;
    for d in &dests {
        say(format!("{level}: {} ({:.1?})", d.display(), started.elapsed()));
    }
    Ok(())
}

/// Copies the rendered `png` to each destination; a destination with a
/// package manifest beside it gets its `image` named.
pub fn place(png: &Path, dests: &[PathBuf]) -> Result<()> {
    let bytes = std::fs::read(png).with_context(|| png.display().to_string())?;
    for d in dests {
        let dir = d.parent().context("a destination has a folder")?;
        std::fs::create_dir_all(dir).with_context(|| dir.display().to_string())?;
        content::store::write_atomic(d, &bytes).with_context(|| d.display().to_string())?;
        let manifest = dir.join(content::manifest::MANIFEST_FILE);
        let Ok(text) = std::fs::read_to_string(&manifest) else {
            continue;
        };
        let mut man = content::Manifest::from_toml(&text)
            .map_err(|e| anyhow::anyhow!("{}: {e}", manifest.display()))?;
        let name = d.file_name().and_then(|n| n.to_str()).context("a file name")?;
        if man.package.image.as_deref() != Some(name) {
            man.package.image = Some(name.to_owned());
            content::store::write_atomic(&manifest, man.to_toml().as_bytes())?;
        }
    }
    Ok(())
}

/// The Studio the cards are rendered on: one started headless for the
/// run (stopped with it), or a running one at `--socket`.
struct Editor {
    child: Option<Child>,
    client: Client,
    /// Whether this run started it (so its open map may be discarded).
    own: bool,
    /// The binary this run started; `None` for a running editor at `--socket`.
    bin: Option<PathBuf>,
}

/// `h2-editor` beside this `h2`, else on PATH.
fn editor_binary() -> PathBuf {
    let name = format!("h2-editor{}", std::env::consts::EXE_SUFFIX);
    std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.join(&name)))
        .filter(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from(name))
}

impl Editor {
    fn start(data: &Path, socket: Option<&Path>) -> Result<Self> {
        if let Some(s) = socket {
            let client = studio_proto::cli::connect(s)?;
            client.set_timeout(Some(Duration::from_secs(600)))?;
            return Ok(Self { child: None, client, own: false, bin: None });
        }
        let sock = agent_proto::cache_dir().join(format!("cards-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&sock);
        let bin = editor_binary();
        let mut child = Command::new(&bin)
            .arg("--serve")
            .arg("--socket")
            .arg(&sock)
            .arg("--data")
            .arg(data)
            .stdin(Stdio::null())
            .spawn()
            .with_context(|| format!("starting {} --serve (Studio renders the cards)", bin.display()))?;
        let until = Instant::now() + Duration::from_secs(60);
        loop {
            if let Some(status) = child.try_wait()? {
                bail!("{} --serve stopped before it listened ({status})", bin.display());
            }
            if sock.exists()
                && let Ok(client) = studio_proto::cli::connect(&sock)
            {
                client.set_timeout(Some(Duration::from_secs(600)))?;
                return Ok(Self { child: Some(child), client, own: true, bin: Some(bin) });
            }
            if Instant::now() > until {
                let _ = child.kill();
                bail!("{} --serve did not listen at {} within a minute", bin.display(), sock.display());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Which editor renders: the binary started, or the socket's.
    fn describe(&self) -> String {
        self.bin.as_ref().map_or_else(|| "the running Studio".to_owned(), |b| b.display().to_string())
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        match self.client.call(method, params) {
            Ok(v) => Ok(v),
            Err(CallError::Rpc(e)) if e.code == studio_proto::code::NO_GPU => {
                Err(Fatal(format!("no GPU adapter: {} (Halo 1 level cards render on the GPU only)", e.message)).into())
            }
            Err(CallError::Rpc(e)) => bail!("{method}: {}", e.message),
            Err(e) => Err(Fatal(format!("{method}: {e}")).into()),
        }
    }
}

impl Drop for Editor {
    fn drop(&mut self) {
        if let Some(c) = &mut self.child {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

// ---- --init ----

/// A Halo 1 map's spawns and BSP bounds, and its kind.
pub fn level_inputs(map: &H1Map) -> Result<(LevelKind, Vec<Spawn>, Vec<[f32; 6]>)> {
    let kind = match map.header().cache_type {
        h1_map::CacheType::Campaign => LevelKind::Campaign,
        _ => LevelKind::Multiplayer,
    };
    let spawns = map
        .multiplayer()
        .context("reading the scenario's starting locations")?
        .starting_locations
        .iter()
        .map(|s| Spawn { position: s.position, facing: s.facing })
        .collect();
    let mut bounds = Vec::new();
    for b in map.structure_bsps()? {
        bounds.push(map.structure_bsp(&b)?.world_bounds());
    }
    Ok((kind, spawns, bounds))
}

fn camera_of(stem: &str, map: &H1Map) -> Result<CardCamera> {
    let (kind, spawns, bounds) = level_inputs(map)?;
    card::default_camera(stem, kind, &spawns, &bounds).with_context(|| format!("{stem}: no player spawns"))
}

/// The levels of `source`: each campaign and multiplayer map of a Halo 1
/// disc, or one `.map` file.
fn sources(source: &Path) -> Result<Vec<(String, H1Map)>> {
    match crate::open_iso(source) {
        Ok(mut iso) => {
            let disc = h1_map::disc::Disc::open(&mut iso)?;
            let mut out = Vec::new();
            for l in h1_map::disc::CAMPAIGN_LEVELS.iter().chain(h1_convert::ui::MP_ORDER.iter()) {
                let Some(e) = disc.map(l) else { continue };
                let m = H1Map::from_reader(Cursor::new(iso.read(&e.clone())?))
                    .with_context(|| l.to_string())?
                    .with_bump_palette(disc.bump_palette.clone().ok());
                out.push(((*l).to_owned(), m));
            }
            Ok(out)
        }
        Err(_) => {
            let stem = source
                .file_stem()
                .and_then(|s| s.to_str())
                .context("a map file's name")?;
            let m = H1Map::open(source).with_context(|| source.display().to_string())?;
            Ok(vec![(h1_store::sources::ce_stem(stem), m)])
        }
    }
}

/// `--init`: a card for each level of `sources` that `to` lacks.
pub fn init(sources_: &[PathBuf], to: &Path, force: bool) -> Result<()> {
    std::fs::create_dir_all(to).with_context(|| to.display().to_string())?;
    for s in sources_ {
        for (stem, m) in sources(s)? {
            let path = to.join(format!("{stem}{}", card::SUFFIX));
            if path.exists() && !force {
                println!("{}: there already", path.display());
                continue;
            }
            let c = camera_of(&stem, &m)?;
            std::fs::write(&path, c.to_yaml()).with_context(|| path.display().to_string())?;
            println!("wrote {}", path.display());
        }
    }
    println!("each card is an item of content/halo1/package.toml (kind = \"card\")");
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn help_documents_every_flag() {
        // --serve starts the editor binary the cards talk to; it is not a flag of this command.
        cli_help::assert_help_documented!(super::HELP, &["--serve"]);
    }

    use super::*;

    fn words(s: &str) -> Vec<String> {
        s.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn the_halo2_disc_is_the_flag_then_the_environment_then_the_repo_s() {
        let t = tempfile::tempdir().unwrap();
        let repo = t.path().join("halo2.iso");
        assert_eq!(halo2_disc(None, None, repo.clone()), None);
        std::fs::write(&repo, b"").unwrap();
        assert_eq!(halo2_disc(None, None, repo.clone()), Some(repo.clone()));
        assert_eq!(halo2_disc(None, Some("/e".into()), repo.clone()), Some("/e".into()));
        assert_eq!(halo2_disc(Some("/a".into()), Some("/e".into()), repo), Some("/a".into()));
        assert_eq!(parse(&words("--disc /d.iso")).unwrap().disc, Some("/d.iso".into()));
    }

    #[test]
    fn cards_parses_its_options() {
        let a = parse(&words("--only A10 --only bloodgulch --data /d --socket /s")).unwrap();
        assert_eq!(a.only, ["a10", "bloodgulch"]);
        assert_eq!(a.data, Some("/d".into()));
        assert_eq!(a.socket, Some("/s".into()));
        let i = parse(&words("--init h1.iso x.map --to cards --force")).unwrap();
        assert_eq!(i.init, [PathBuf::from("h1.iso"), "x.map".into()]);
        assert_eq!(i.to, Some("cards".into()));
        assert!(i.force);
        assert!(parse(&words("--init")).unwrap_err().contains("needs"));
        assert!(parse(&words("--force")).unwrap_err().contains("--init"));
        assert!(parse(&words("a10")).unwrap_err().contains("unexpected"));
        assert!(parse(&words("--bogus")).unwrap_err().contains("unknown"));
    }

    #[test]
    fn the_campaign_folder_is_the_imports() {
        assert_eq!(card::CAMPAIGN_KEY, h1_campaign::manifest::KEY);
        assert_eq!(
            crate::h1_import::campaign_dir(Path::new("/d")).join(content::names::CARDS_DIR).join("a10.png"),
            card::destinations(Path::new("/d"), "a10", LevelKind::Campaign)[0]
        );
    }

    #[test]
    fn a_placed_picture_is_named_by_its_package() {
        let t = tempfile::tempdir().unwrap();
        let png = t.path().join("src.png");
        std::fs::write(&png, b"\x89PNG").unwrap();
        let pkg = t.path().join("h1_bloodgulch");
        std::fs::create_dir_all(&pkg).unwrap();
        let man = format!(
            "[package]\nformat = 1\nname = \"Blood Gulch\"\n[base]\nmap = \"h1_bloodgulch\"\nderived = true\n\
             [[variant]]\nfile = \"h1/h1_bloodgulch.map\"\nsha256 = \"{z}\"\n\
             [variant.origin]\ngame = \"halo1\"\nmap = \"bloodgulch\"\nsandbox = \"h1\"\nsource_sha256 = \"{z}\"\n",
            z = "0".repeat(64)
        );
        std::fs::write(pkg.join(content::manifest::MANIFEST_FILE), man).unwrap();
        let card_png = t.path().join("cards/a10.png");
        place(&png, &[pkg.join("preview.png"), card_png.clone()]).unwrap();
        assert_eq!(std::fs::read(pkg.join("preview.png")).unwrap(), b"\x89PNG");
        assert_eq!(std::fs::read(&card_png).unwrap(), b"\x89PNG");
        let m = content::Manifest::from_toml(
            &std::fs::read_to_string(pkg.join(content::manifest::MANIFEST_FILE)).unwrap(),
        )
        .unwrap();
        assert_eq!(m.package.image.as_deref(), Some("preview.png"));
        assert_eq!(m.package.name, "Blood Gulch");
    }
}
