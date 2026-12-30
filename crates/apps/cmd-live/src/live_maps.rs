//! `h2 live maps publish|import|list`: share a map package over Live
//! (docs/formats/content/maps.md §5, docs/live/live-server/api/live-api.md "Custom maps").
//!
//! `publish DIR` reads the package's `manifest.toml` (checked as the
//! runtime checks it), uploads every layer and the preview image to the
//! content store by SHA-256, then signs the manifest as a `MapPublished`
//! event with the local account's key and puts it; the repository's
//! extras (category, source URL) come from the package's `mod.toml` or
//! the flags. `import FILE` turns a third-party mod (a whole modded map,
//! or a PPF, IPS or BPS) into a package over the user's own disc map
//! (crate::live_mod_import) and publishes it. `list` prints what the
//! server has. `credit` sets who made published packages (an admin's
//! `PUT /v1/maps/{id}/credit`), one by flags or many from a credits file
//! (docs/game/mod-credits.toml). `analyze` reports what a mod contains
//! and `details` sets published packages' descriptions, screenshots,
//! reports and map packs (crate::live_maps_details,
//! docs/game/mod-details.toml). `census` sets a map's census for the
//! hopper gate (docs/formats/rules/rules-start-gate.md).
use std::path::Path;

use anyhow::{Context, Result, bail};
use cli_help::Help;
use content::disc_mark;
use content::manifest::{MANIFEST_FILE, relative};
use content::{Manifest, MapId};
use content_hash::Sha256;
use live_proto::maps::{Credit, MAP_PUBLISHED, MapAnswer, MapDocument, MapSummary, package_stream};
use live_proto::sign::{EventBody, issue_token};
use live_proto::{Page, lxm};

use crate::live_accounts;
use crate::live_cmd::{Args, Client, accounts_path, call, now, pick_account};
use crate::live_mod_import::{ImportOptions, extras_in, import};

pub(crate) static HELP: Help = Help {
    name: "h2 live maps",
    usage: &[
        "h2 live maps publish DIR [OPTIONS]",
        "h2 live maps import FILE [OPTIONS]",
        "h2 live maps list [OPTIONS]",
        "h2 live maps credit MAP_ID [OPTIONS] | --file CREDITS.toml [OPTIONS]",
        "h2 live maps analyze FILE --base MAP [OPTIONS] | --map-id ID [OPTIONS]",
        "h2 live maps census MAP [OPTIONS]",
        "h2 live maps details --file DETAILS.toml [OPTIONS]",
    ],
    summary: "Publish, list and describe custom map packages on a Live server.",
    commands: &[
        ("publish DIR", "upload a map package (DIR/manifest.toml, its layers and image) as yours"),
        ("import FILE", "make a package of a third-party mod over your disc's map, and publish it"),
        ("list", "list the packages the server has"),
        ("credit", "set who made published packages (admin)"),
        ("analyze", "report what a mod changes over your disc's map"),
        ("census MAP", "set a map's census for the hopper gate (admin)"),
        ("details", "set packages' descriptions, screenshots, reports and map packs (admin)"),
    ],
    options: &[
        ("--server <URL>", "the Live server (default: $H2_LIVE_SERVER, then http://127.0.0.1:8074)"),
        ("--as <GAMERTAG>", "the local account to act as"),
    ],
    sections: &[
        ("PUBLISH OPTIONS", &[
            ("--category <C>", "gameplay, weapons, vehicles, visuals, maps or other"),
            ("--source-url <URL>", "where the package came from; mod.toml gives it too"),
            ("--unlisted", "in no list: only its map id finds it, as a lobby on it does"),
        ]),
        ("IMPORT OPTIONS", &[
            ("--base <MAP>", "the disc map the mod is built on"),
            ("--disc <ISO>", "the retail disc (default: the repo disc)"),
            ("--mappack <ISO>", "the Map Pack disc (default: mappack.iso beside the disc)"),
            ("--out <DIR>", "where to write the package"),
            ("--name <NAME>", "the package's name"),
            ("--info <FILE>", "a mod.toml with the package's extras"),
            ("--category <C>", "gameplay, weapons, vehicles, visuals, maps or other"),
            ("--no-publish", "make the package and stop"),
        ]),
        ("LIST OPTIONS", &[
            ("--base <MAP>", "only packages on this disc map"),
            ("--author <GAMERTAG>", "only this author's packages"),
            ("--json", "print JSON"),
        ]),
        ("CREDIT OPTIONS", &[
            ("--author <NAME>", "an author; repeat for each"),
            ("--release <NAME>", "the release's name"),
            ("--released <DATE>", "the release's date"),
            ("--source-url <URL>", "where the release came from"),
            ("--notes <TEXT>", "notes on the credit"),
            ("--clear", "drop an admin's credit"),
            ("--file <CREDITS.toml>", "set many: [[mod]] tables of map_id, authors, release, released, source_url, notes"),
            ("--dry-run", "with --file: say what would change, change nothing"),
            ("--data <DIR>", "sign as the operator, with the server key in DIR"),
        ]),
        ("ANALYZE OPTIONS", &[
            ("--base <MAP>", "the disc map FILE is built on"),
            ("--map-id <ID>", "analyze a published package's layer instead of FILE"),
            ("--disc <ISO>", "the retail disc (default: the repo disc)"),
            ("--mappack <ISO>", "the Map Pack disc (default: mappack.iso beside the disc)"),
            ("--format <F>", "the kind of FILE, when its name does not say"),
            ("--out <REPORT.toml>", "write the report, for details --contents"),
        ]),
        ("CENSUS OPTIONS", &[
            ("--id <N>", "the map's decimal id, for a map that is not retail's"),
            ("--file <MAP.map>", "read a modded map instead of the disc's"),
            ("--disc <ISO>", "the retail disc (default: the repo disc)"),
            ("--mappack <ISO>", "the Map Pack disc (default: mappack.iso beside the disc)"),
            ("--clear", "drop the map's census"),
            ("--data <DIR>", "sign as the operator, with the server key in DIR"),
        ]),
        ("DETAILS OPTIONS", &[
            ("--file <DETAILS.toml>", "the details to set (required)"),
            ("--images <DIR>", "screenshots, in DIR/<slug>/, uploaded as --as"),
            ("--contents <DIR>", "contents reports, as DIR/<slug>.toml"),
            ("--dry-run", "say what would change, change nothing"),
            ("--data <DIR>", "sign as the operator, with the server key in DIR"),
        ]),
    ],
    examples: &[
        "h2 live maps publish content/maps/my_map --as Alpha",
        "h2 live maps import ~/mods/zanzibar_mod.ppf --base zanzibar --no-publish",
        "h2 live maps list --base zanzibar --json",
        "h2 live maps analyze ~/mods/zanzibar_mod.ppf --base zanzibar",
    ],
    see: &["docs/formats/content/maps.md", "docs/live/live-server/api/live-api.md"],
};

pub fn run(mut args: Args) -> Result<()> {
    match args.0.first().map(String::as_str) {
        Some("publish") => {
            args = args.shift();
            let server = args.take("--server")?;
            let as_tag = args.take("--as")?;
            let category = args.take("--category")?;
            let source_url = args.take("--source-url")?;
            let unlisted = args.flag("--unlisted");
            let [dir] = args
                .positional_for(&HELP)?
                .try_into()
                .map_err(|_| HELP.error("publish takes one package directory"))?;
            let client = Client::connect(server)?;
            let me = pick_account(&client, &accounts_path()?, as_tag.as_deref())?;
            let answer = publish_member(
                &client,
                &me,
                Path::new(&dir),
                category,
                source_url,
                None,
                unlisted,
            )?;
            print_published(&answer);
            Ok(())
        }
        Some("import") => {
            args = args.shift();
            let server = args.take("--server")?;
            let as_tag = args.take("--as")?;
            let base = args.take("--base")?;
            let disc = args.take("--disc")?;
            let mappack = args.take("--mappack")?;
            let out = args.take("--out")?;
            let name = args.take("--name")?;
            let info = args.take("--info")?;
            let category = args.take("--category")?;
            let no_publish = args.flag("--no-publish");
            let [file] = args
                .positional_for(&HELP)?
                .try_into()
                .map_err(|_| HELP.error("import takes one mod file"))?;
            let disc = match disc {
                Some(d) => std::path::PathBuf::from(d),
                None => crate::default_disc()?,
            };
            // As `h2 play` finds it: mappack.iso beside the disc.
            let mappack = mappack
                .map(std::path::PathBuf::from)
                .or_else(|| crate::mappack_cmd::discover(&disc));
            let made = import(&ImportOptions {
                input: file.into(),
                disc,
                mappack,
                base,
                out: out.map(Into::into),
                info: info.map(Into::into),
                name,
                category,
            })?;
            println!(
                "{}: {} on {}{}, a {} layer for a {} mod",
                made.dir.display(),
                made.manifest.package.name,
                made.manifest.base.map,
                match made.base_from {
                    crate::live_mod_import::BaseFrom::Disc => "",
                    crate::live_mod_import::BaseFrom::MapPack => " (map pack)",
                },
                fmt_size(made.layer_size),
                fmt_size(made.input_size)
            );
            if no_publish {
                return Ok(());
            }
            let client = Client::connect(server)?;
            let answer = publish(
                &client,
                &accounts_path()?,
                as_tag.as_deref(),
                &made.dir,
                None,
                None,
            )?;
            print_published(&answer);
            Ok(())
        }
        Some("list") => {
            args = args.shift();
            let server = args.take("--server")?;
            let base = args.take("--base")?;
            let author = args.take("--author")?;
            let as_json = args.flag("--json");
            if !args.positional_for(&HELP)?.is_empty() {
                return Err(HELP.error("list takes no positional arguments"));
            }
            let client = Client::connect(server)?;
            let maps = list(&client, base, author)?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&maps)?);
            } else if maps.is_empty() {
                println!("no map packages on {}", client.base);
            } else {
                for m in &maps {
                    println!(
                        "{}  {}  by {} on {}  {}",
                        m.map_id,
                        m.name,
                        m.author.gamertag,
                        m.base.map,
                        fmt_size(m.size)
                    );
                }
            }
            Ok(())
        }
        Some("credit") => {
            args = args.shift();
            let server = args.take("--server")?;
            let as_tag = args.take("--as")?;
            let data = args.take("--data")?;
            let file = args.take("--file")?;
            let dry_run = args.flag("--dry-run");
            let clear = args.flag("--clear");
            let mut authors = Vec::new();
            while let Some(a) = args.take("--author")? {
                authors.push(a);
            }
            let flags = Credit {
                authors,
                release: args.take("--release")?,
                released: args.take("--released")?,
                source_url: args.take("--source-url")?,
                notes: args.take("--notes")?,
            }
            .tidy();
            let positional = args.positional_for(&HELP)?;
            let wanted: Vec<CreditEntry> = match (file, positional.as_slice()) {
                (Some(path), []) => {
                    if !flags.is_empty() || clear {
                        bail!("--file takes its credits from the file, not flags");
                    }
                    read_credits(Path::new(&path))?
                }
                (None, [id]) => {
                    if flags.is_empty() != clear {
                        bail!("give the credit's flags, or --clear to drop an admin's credit");
                    }
                    vec![CreditEntry {
                        map_id: id
                            .parse()
                            .map_err(|_| anyhow::anyhow!("{id:?} is not a MapId"))?,
                        name: None,
                        credit: flags,
                    }]
                }
                _ => return Err(HELP.error("credit takes one MAP_ID or --file")),
            };
            let client = Client::connect(server)?;
            let signer = match data {
                Some(d) => Signer::Operator(crate::live_cmd::operator(Some(d), &client)?),
                None => {
                    Signer::Account(pick_account(&client, &accounts_path()?, as_tag.as_deref())?)
                }
            };
            let done = apply_credits(&client, &signer, &wanted, dry_run)?;
            for line in done {
                println!("{line}");
            }
            Ok(())
        }
        Some("analyze") => {
            args = args.shift();
            let server = args.take("--server")?;
            let base = args.take("--base")?;
            let disc = args.take("--disc")?;
            let mappack = args.take("--mappack")?;
            let format = args.take("--format")?;
            let map_id = args.take("--map-id")?;
            let out = args.take("--out")?;
            let file = match args.positional_for(&HELP)?.as_slice() {
                [] => None,
                [f] => Some(std::path::PathBuf::from(f)),
                _ => return Err(HELP.error("analyze takes one mod file")),
            };
            let client = match &file {
                Some(_) => None,
                None => Some(Client::connect(server)?),
            };
            let disc = match disc {
                Some(d) => std::path::PathBuf::from(d),
                None => crate::default_disc()?,
            };
            let mappack = mappack
                .map(std::path::PathBuf::from)
                .or_else(|| crate::mappack_cmd::discover(&disc));
            let a = crate::live_maps_details::analyze(
                &crate::live_maps_details::AnalyzeOptions {
                    input: file,
                    disc,
                    mappack,
                    base,
                    format,
                    map_id,
                },
                client.as_ref(),
            )?;
            for line in &a.contents.lines {
                println!("{line}");
            }
            if a.contents.lines.is_empty() {
                println!("(no changes found)");
            }
            if let Some(out) = out {
                std::fs::write(&out, toml::to_string(&a)?)
                    .with_context(|| format!("writing {out}"))?;
                println!("wrote {out}");
            }
            Ok(())
        }
        Some("census") => {
            args = args.shift();
            let server = args.take("--server")?;
            let as_tag = args.take("--as")?;
            let data = args.take("--data")?;
            let id = args.take("--id")?;
            let file = args.take("--file")?.map(std::path::PathBuf::from);
            let disc = args.take("--disc")?;
            let mappack = args.take("--mappack")?;
            let clear = args.flag("--clear");
            let [map] = args
                .positional_for(&HELP)?
                .try_into()
                .map_err(|_| HELP.error("census takes one MAP"))?;
            let (map_id, stem) = census_map(&map, id.as_deref())?;
            let set = if clear {
                None
            } else {
                let bytes = match &file {
                    Some(f) => {
                        std::fs::read(f).with_context(|| format!("reading {}", f.display()))?
                    }
                    None => {
                        let stem = stem.context(
                            "that map id is not a retail map's: name its file with --file",
                        )?;
                        let disc = match disc {
                            Some(d) => std::path::PathBuf::from(d),
                            None => crate::default_disc()?,
                        };
                        let mappack = mappack
                            .map(std::path::PathBuf::from)
                            .or_else(|| crate::mappack_cmd::discover(&disc));
                        crate::live_mod_import::disc_map_bytes(&disc, mappack.as_deref(), &stem)?
                    }
                };
                Some(census_of_map(bytes)?)
            };
            let client = Client::connect(server)?;
            let signer = match data {
                Some(d) => Signer::Operator(crate::live_cmd::operator(Some(d), &client)?),
                None => {
                    Signer::Account(pick_account(&client, &accounts_path()?, as_tag.as_deref())?)
                }
            };
            let answer = census(&client, &signer, map_id, set.as_ref())?;
            println!(
                "map {}: census {}",
                answer.map_id,
                if answer.set { "set" } else { "cleared" }
            );
            for b in &answer.blocked {
                println!(
                    "blocked: playlist {} entry {} (map {}): {}",
                    b.hopper,
                    b.entry,
                    b.map_id,
                    b.problems.join("; ")
                );
            }
            if !answer.blocked.is_empty() {
                println!(
                    "{} published hopper entries are blocked by this census; fix or remove them",
                    answer.blocked.len()
                );
            }
            Ok(())
        }
        Some("details") => {
            args = args.shift();
            let server = args.take("--server")?;
            let as_tag = args.take("--as")?;
            let data = args.take("--data")?;
            let file = args
                .take("--file")?
                .context("details takes --file DETAILS.toml")?;
            let images = args.take("--images")?.map(std::path::PathBuf::from);
            let contents = args.take("--contents")?.map(std::path::PathBuf::from);
            let dry_run = args.flag("--dry-run");
            if !args.positional_for(&HELP)?.is_empty() {
                return Err(HELP.error("details takes no positional arguments"));
            }
            let text = std::fs::read_to_string(&file).with_context(|| format!("reading {file}"))?;
            let parsed =
                crate::live_maps_details::DetailsFile::parse(&text).context(file.clone())?;
            let (packs, mods) =
                crate::live_maps_details::wanted(&parsed, images.as_deref(), contents.as_deref())?;
            let client = Client::connect(server)?;
            let account = match (&data, &as_tag) {
                (Some(_), None) => None,
                _ => Some(Signer::Account(pick_account(
                    &client,
                    &accounts_path()?,
                    as_tag.as_deref(),
                )?)),
            };
            let admin = match data {
                Some(d) => Signer::Operator(crate::live_cmd::operator(Some(d), &client)?),
                None => {
                    Signer::Account(pick_account(&client, &accounts_path()?, as_tag.as_deref())?)
                }
            };
            let done = crate::live_maps_details::apply_details(
                &client,
                &admin,
                account.as_ref(),
                &packs,
                &mods,
                dry_run,
            )?;
            for line in done {
                println!("{line}");
            }
            Ok(())
        }
        Some(other) => Err(HELP.error(format!("unknown maps command {other:?}"))),
        None => Err(HELP.error("name a maps command")),
    }
}

/// One `[[mod]]` of a credits file: the package and who made it. Other
/// keys (`name`, `base`, `confidence`, `evidence`) are for the reader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreditEntry {
    pub map_id: MapId,
    /// Checked against the server's name, when given.
    pub name: Option<String>,
    pub credit: Credit,
}

#[derive(serde::Deserialize)]
struct CreditsFile {
    #[serde(default, rename = "mod")]
    mods: Vec<CreditRow>,
}

#[derive(serde::Deserialize)]
struct CreditRow {
    map_id: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    authors: Vec<String>,
    #[serde(default)]
    release: Option<String>,
    #[serde(default)]
    released: Option<String>,
    #[serde(default)]
    source_url: Option<String>,
    #[serde(default)]
    notes: Option<String>,
}

/// The credits in `path`, each checked as the server checks it.
pub fn read_credits(path: &Path) -> Result<Vec<CreditEntry>> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    parse_credits(&text).with_context(|| path.display().to_string())
}

pub fn parse_credits(text: &str) -> Result<Vec<CreditEntry>> {
    let file: CreditsFile = toml::from_str(text)?;
    let mut seen = std::collections::BTreeSet::new();
    file.mods
        .into_iter()
        .map(|r| {
            let map_id: MapId = r
                .map_id
                .parse()
                .map_err(|_| anyhow::anyhow!("{:?} is not a MapId", r.map_id))?;
            if !seen.insert(map_id) {
                bail!("{map_id} is credited twice");
            }
            let credit = Credit {
                authors: r.authors,
                release: r.release,
                released: r.released,
                source_url: r.source_url,
                notes: r.notes,
            }
            .tidy();
            credit
                .validate()
                .map_err(|e| anyhow::anyhow!("{map_id}: {e}"))?;
            Ok(CreditEntry {
                map_id,
                name: r.name,
                credit,
            })
        })
        .collect()
}

/// Who signs the credit's token: an admin's account, or the operator.
pub enum Signer {
    Account(crate::live_accounts::LocalAccount),
    Operator(live_server::ServerIdentity),
}

impl Signer {
    pub fn token(&self, client: &Client, method: &str) -> Result<String> {
        Ok(match self {
            Signer::Account(me) => {
                let key = me.key_pair()?;
                let author = me
                    .id
                    .clone()
                    .unwrap_or_else(|| live_accounts::author_id(me.xuid, &client.discovery.id));
                issue_token(&key, &author, &client.discovery.id, method, now())
            }
            Signer::Operator(op) => issue_token(&op.key, &op.author(), &op.id, method, now()),
        })
    }
}

/// Puts each credit that differs from the server's (all of them when an
/// entry clears), or only says what it would with `dry_run`. One line per
/// package. A package the server does not list, or lists under another
/// name than the entry's, is an error before anything is sent.
pub fn apply_credits(
    client: &Client,
    signer: &Signer,
    wanted: &[CreditEntry],
    dry_run: bool,
) -> Result<Vec<String>> {
    let listed: std::collections::HashMap<MapId, MapSummary> = list(client, None, None)?
        .into_iter()
        .map(|m| (m.map_id, m))
        .collect();
    for w in wanted {
        let m = listed
            .get(&w.map_id)
            .with_context(|| format!("{}: the server lists no such package", w.map_id))?;
        if let Some(name) = &w.name
            && name.trim() != m.name
        {
            bail!(
                "{}: the server names it {:?}, the credit {:?}",
                w.map_id,
                m.name,
                name
            );
        }
    }
    let mut out = Vec::new();
    for w in wanted {
        let m = &listed[&w.map_id];
        let now_credit = m.credits.clone().unwrap_or_default();
        let say = match w.credit.names() {
            Some(n) => n,
            None if w.credit.is_empty() => "(cleared)".into(),
            None => "an unknown author".into(),
        };
        if !w.credit.is_empty() && now_credit == w.credit {
            out.push(format!("{}  {}: already {say}", w.map_id, m.name));
            continue;
        }
        if dry_run {
            out.push(format!(
                "{}  {}: would credit {say} (now {})",
                w.map_id,
                m.name,
                m.credit.as_deref().unwrap_or("none")
            ));
            continue;
        }
        let req = client
            .agent
            .put(&client.url(&format!("/maps/{}/credit", w.map_id)))
            .set("content-type", "application/json");
        let req = client.authorized(req, signer.token(client, lxm::CONTENT_MODERATE)?)?;
        let body = serde_json::to_vec(&w.credit)?;
        call(req, Some(&body)).with_context(|| format!("crediting {} ({})", m.name, w.map_id))?;
        out.push(format!("{}  {}: credited {say}", w.map_id, m.name));
    }
    Ok(out)
}

/// The map id a hopper entry names and, for a retail map, its file stem:
/// `map` is a retail map's name (`zanzibar`, `ivory_tower`) or its id; `id`
/// overrides the id (a map that is not retail's).
fn census_map(map: &str, id: Option<&str>) -> Result<(u32, Option<String>)> {
    use live_proto::hopper::defaults::RETAIL_MAPS;
    let norm = |s: &str| s.to_ascii_lowercase().replace([' ', '_'], "");
    let retail = match map.parse::<u32>() {
        Ok(n) => RETAIL_MAPS.iter().find(|(m, _)| *m == n),
        Err(_) => RETAIL_MAPS.iter().find(|(_, name)| norm(name) == norm(map)),
    };
    let stem = retail.map(|(_, name)| name.to_ascii_lowercase().replace(' ', "_"));
    let id = match (id, retail) {
        (Some(i), _) => i
            .parse::<u32>()
            .map_err(|_| anyhow::anyhow!("--id is a decimal map id"))?,
        (None, Some((m, _))) => *m,
        (None, None) => map.parse::<u32>().map_err(|_| {
            anyhow::anyhow!("{map:?} is not a retail map's name or id; give its id with --id")
        })?,
    };
    Ok((id, stem))
}

/// A map file's census: its netgame flags, starting locations and tags.
fn census_of_map(bytes: Vec<u8>) -> Result<rules::labels::Census> {
    use forge_doc::CensusOf;
    let mut map = map::Map::from_reader(std::io::Cursor::new(bytes)).context("reading the map")?;
    rules::labels::Census::of_file(&mut map, None)
        .map_err(|e| anyhow::anyhow!("reading the map's census: {e}"))
}

/// `PUT /v1/maps/{map_id}/census`: sets the census (None clears it) and
/// answers with the published hopper entries it blocks.
pub fn census(
    client: &Client,
    signer: &Signer,
    map_id: u32,
    census: Option<&rules::labels::Census>,
) -> Result<live_proto::map_census::CensusAnswer> {
    let req = client
        .agent
        .put(&client.url(&format!("/maps/{map_id}/census")))
        .set("content-type", "application/json");
    let req = client.authorized(req, signer.token(client, lxm::CONTENT_MODERATE)?)?;
    let body = serde_json::to_vec(&census)?;
    let text = call(req, Some(&body)).with_context(|| format!("setting map {map_id}'s census"))?;
    serde_json::from_str(&text).context("reading the server's answer")
}

fn print_published(answer: &MapAnswer) {
    let m = &answer.map.summary;
    println!(
        "published {} ({}) on {}: {}",
        m.name,
        fmt_size(m.size),
        m.base.map,
        m.map_id
    );
}

fn fmt_size(n: u64) -> String {
    match n {
        n if n >= 1 << 20 => format!("{:.1} MiB", n as f64 / f64::from(1 << 20)),
        n if n >= 1 << 10 => format!("{:.1} KiB", n as f64 / 1024.0),
        n => format!("{n} bytes"),
    }
}

/// Every map package on the server (all pages).
pub fn list(
    client: &Client,
    base: Option<String>,
    author: Option<String>,
) -> Result<Vec<MapSummary>> {
    let mut out = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let mut q = vec![("limit", "1000".to_string())];
        q.extend(base.clone().map(|b| ("base", b)));
        q.extend(author.clone().map(|a| ("author", a)));
        q.extend(cursor.clone().map(|c| ("cursor", c)));
        let page: Page<MapSummary> = client.get("/maps", &q)?;
        out.extend(page.items);
        match page.next {
            Some(next) => cursor = Some(next),
            None => return Ok(out),
        }
    }
}

/// Uploads `dir`'s layers and image, then publishes its manifest as the
/// local account `as_tag` (by default the only one on this server), with
/// the repository's extras from `dir/mod.toml` unless `category` or
/// `source_url` are given.
pub fn publish(
    client: &Client,
    accounts: &Path,
    as_tag: Option<&str>,
    dir: &Path,
    category: Option<String>,
    source_url: Option<String>,
) -> Result<MapAnswer> {
    let me = pick_account(client, accounts, as_tag)?;
    publish_member(client, &me, dir, category, source_url, None, false)
}

/// [`publish`] as `me`: for `pack`, or `unlisted`. A map shared as its
/// recipe sends that and not the map
/// (docs/apps/studio/shared-recipes.md).
pub fn publish_member(
    client: &Client,
    me: &live_accounts::LocalAccount,
    dir: &Path,
    category: Option<String>,
    source_url: Option<String>,
    pack: Option<&str>,
    unlisted: bool,
) -> Result<MapAnswer> {
    let path = dir.join(MANIFEST_FILE);
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let manifest = Manifest::from_toml(&text).with_context(|| path.display().to_string())?;
    manifest
        .validate_in(dir)
        .with_context(|| path.display().to_string())?;
    let extras = extras_in(dir)?;
    let mut doc = MapDocument::new(manifest.clone(), None);
    doc.staged_for = pack.map(str::to_owned);
    doc.unlisted = unlisted;
    doc.category = category.or(extras.category);
    doc.source_url = source_url.or(extras.source_url);
    doc.credit = extras.credit;
    // The Mods page's checklist, game types and version (an older server
    // refuses a document with them: publish those once it is updated).
    crate::live_mod_import::PageExtras::read(dir)?.apply(&mut doc);
    doc.validate_extras().map_err(|e| anyhow::anyhow!(e))?;
    let key = me.key_pair()?;
    let author = me
        .id
        .clone()
        .unwrap_or_else(|| live_accounts::author_id(me.xuid, &client.discovery.id));
    let token = |method: &str| issue_token(&key, &author, &client.discovery.id, method, now());

    let mut files: Vec<(&str, Option<Sha256>)> = manifest
        .travels()
        .iter()
        .map(|l| (l.file, Some(l.sha256)))
        .collect();
    if let Some(image) = &manifest.package.image {
        files.push((image, None));
    }
    // Nothing is sent when any of it is built from the player's own disc.
    for (file, _) in &files {
        let p = dir.join(relative(file)?);
        let held = std::fs::File::open(&p).and_then(disc_mark::read_holds);
        if held.with_context(|| format!("reading {}", p.display()))? {
            bail!(disc_mark::Refused {
                name: format!("{file} in {}", manifest.display_name()),
                way: disc_mark::Way::Publish,
            });
        }
    }
    let mut image_hash = None;
    for (file, want) in files {
        let p = dir.join(relative(file)?);
        let bytes = std::fs::read(&p).with_context(|| format!("reading {}", p.display()))?;
        let sha = Sha256::of(&bytes);
        match want {
            Some(w) if w != sha => bail!("{file}: its SHA-256 is {sha}, the manifest says {w}"),
            Some(_) => {}
            None => image_hash = Some(sha),
        }
        let req = client
            .agent
            .put(&client.url(&format!("/content/{sha}")))
            .set("content-type", "application/octet-stream");
        write_package_request(pack.is_some(), || {
            let req = client.authorized(req.clone(), token(lxm::CONTENT_WRITE))?;
            call(req, Some(&bytes))
        })
        .with_context(|| format!("uploading {file}"))?;
    }

    let id = MapId::of(&manifest);
    doc.image = image_hash;
    let jws = EventBody::at_unix(
        &key,
        &author,
        &package_stream(&id),
        MAP_PUBLISHED,
        serde_json::to_value(&doc).expect("serializes"),
        now(),
    )
    .sign(&key);
    let req = client
        .agent
        .put(&client.url("/maps"))
        .set("content-type", "application/jose");
    let text = write_package_request(pack.is_some(), || {
        let req = client.authorized(req.clone(), token(lxm::CONTENT_WRITE))?;
        call(req, Some(jws.as_bytes()))
    })
    .context("publishing the manifest")?;
    serde_json::from_str(&text).context("the server's answer to the publish")
}

// A pack can use the server's account burst allowance in a single upload.
// Retry only the idempotent write that was throttled, with a fresh token.
pub fn write_package_request<T>(
    bulk: bool,
    mut write: impl FnMut() -> Result<T>,
) -> Result<T> {
    for _ in 0..6 {
        match write() {
            Err(e) if bulk && crate::live_cmd::status_of(&e) == Some(429) => {
                std::thread::sleep(std::time::Duration::from_secs(2));
            }
            result => return result,
        }
    }
    write()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn help_documents_every_flag() {
        cli_help::assert_help_documented!(super::HELP, &[]);
    }
    use crate::live_accounts::LocalAccount;
    use content::manifest::Layer;

    #[test]
    fn publish_uploads_layers_and_image_then_lists() {
        let dir = std::env::temp_dir().join(format!(
            "h2-live-maps-{}-{}",
            std::process::id(),
            live_proto::sign::random_id()
        ));
        let server = live_server::start_embedded(
            live_server::MEMORY_DB,
            "127.0.0.1:0".parse().unwrap(),
            &dir.join("server"),
            Default::default(),
        )
        .unwrap();
        let client = Client::at(&server.url).unwrap();
        let (created, key) = client.create_account("Modder", None).unwrap();
        let accounts = dir.join("accounts.json");
        let mut list_of = Vec::new();
        live_accounts::upsert(
            &mut list_of,
            LocalAccount::new(
                created.xuid,
                created.gamertag.as_str(),
                &client.base,
                &client.discovery,
                &key,
            ),
        );
        live_accounts::save(&accounts, &list_of).unwrap();

        // An invented package: one patch and a preview.
        let pkg = dir.join("snipers");
        std::fs::create_dir_all(&pkg).unwrap();
        let patch = b"PATCH invented for the cli".to_vec();
        std::fs::write(pkg.join("snipers.ips"), &patch).unwrap();
        std::fs::write(pkg.join("preview.png"), b"\x89PNG\r\n\x1a\ninvented").unwrap();
        let mut m = Manifest::retail("lockout", Sha256([0x21; 32]));
        m.package.name = "Lockout Snipers".into();
        m.package.image = Some("preview.png".into());
        m.patches = vec![Layer {
            file: "snipers.ips".into(),
            sha256: Sha256::of(&patch),
        }];
        std::fs::write(pkg.join(MANIFEST_FILE), m.to_toml()).unwrap();

        let answer = publish(&client, &accounts, None, &pkg, None, None).unwrap();
        assert_eq!(answer.map.summary.map_id, MapId::of(&m));
        assert_eq!(answer.map.summary.author.gamertag, "Modder");
        // The preview is uploaded, but a signed manifest alone does not
        // clear it for display (docs/live/live-server/api/live-api.md "Verified
        // screenshot uploads").
        assert!(answer.map.summary.image.is_none());
        assert_eq!(
            answer.map.manifest.package.image.as_deref(),
            Some("preview.png")
        );
        assert!(answer.missing.is_empty());
        let all = list(&client, None, None).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].name, "Lockout Snipers");
        assert!(
            list(&client, Some("midship".into()), None)
                .unwrap()
                .is_empty()
        );

        // A layer whose bytes are not the manifest's is never uploaded.
        std::fs::write(pkg.join("snipers.ips"), b"PATCH changed").unwrap();
        let err = publish(&client, &accounts, None, &pkg, None, None).unwrap_err();
        assert!(format!("{err:#}").contains("SHA-256"), "{err:#}");

        // Nor is one built from the maker's own disc, nor any file with it.
        let marked = [&b"PATCH "[..], &disc_mark::seal(b"walls")].concat();
        std::fs::write(pkg.join("walls.ips"), &marked).unwrap();
        m.patches[0].sha256 = Sha256::of(b"PATCH changed");
        m.patches.push(Layer {
            file: "walls.ips".into(),
            sha256: Sha256::of(&marked),
        });
        std::fs::write(pkg.join(MANIFEST_FILE), m.to_toml()).unwrap();
        let err = publish(&client, &accounts, None, &pkg, None, None).unwrap_err();
        let says = "walls.ips in Lockout Snipers is built from your own disc, so it can't be published.";
        assert!(err.to_string().starts_with(says), "{err:#}");
        let first = Sha256::of(b"PATCH changed");
        let url = client.url(&format!("/content/{first}"));
        assert!(client.agent.get(&url).call().is_err(), "nothing was sent");

        // A map shared as its recipe sends that, and the map stays here.
        let pkg = dir.join("field");
        std::fs::create_dir_all(&pkg).unwrap();
        let built = [&b"daeh"[..], &disc_mark::seal(b"walls")].concat();
        let recipe = content::map_recipe::MapRecipe {
            build: content::map_recipe::Builders { starter: 1, stage: 1 },
            name: "field".into(),
            title: "Field".into(),
            kind: "multiplayer".into(),
            template: "ground".into(),
            discs: [("example".to_owned(), Sha256([1; 32]))].into(),
            texts: Default::default(),
            parts: Default::default(),
            level: None,
            space: None,
        };
        let recipe = recipe.encode().unwrap();
        std::fs::write(pkg.join("field.map"), &built).unwrap();
        std::fs::write(pkg.join("field.h2recipe"), &recipe).unwrap();
        let mut m = Manifest::retail("field", Sha256::of(&built));
        (m.base.sha256, m.base.derived) = (None, true);
        m.package.name = "Field".into();
        let layer = |file: &str, bytes: &[u8]| Layer { file: file.into(), sha256: Sha256::of(bytes) };
        m.patches = vec![layer("field.map", &built)];
        m.recipe = Some(layer("field.h2recipe", &recipe));
        std::fs::write(pkg.join(MANIFEST_FILE), m.to_toml()).unwrap();
        let me = pick_account(&client, &accounts, None).unwrap();
        let answer = publish_member(&client, &me, &pkg, None, None, None, true).unwrap();
        assert_eq!(answer.map.summary.map_id, MapId::of(&m));
        assert_eq!(answer.map.summary.size, recipe.len() as u64);
        assert!(answer.missing.is_empty());
        let url = client.url(&format!("/content/{}", Sha256::of(&built)));
        assert!(client.agent.get(&url).call().is_err(), "the map was sent");
        assert_eq!(list(&client, None, None).unwrap().len(), 1, "it is unlisted");
        drop(server);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn credits_files_read_and_are_checked() {
        let id = "ab".repeat(32);
        let ok = parse_credits(&format!(
            r#"
[[mod]]
map_id = "{id}"
name = "Beasthog"
base = "zanzibar"
authors = [" Group Bocked ", ""]
released = "2005"
source_url = "https://example.invalid/b"
confidence = "high"
evidence = "readme"
"#
        ))
        .unwrap();
        assert_eq!(ok.len(), 1);
        assert_eq!(ok[0].map_id.to_string(), id);
        assert_eq!(ok[0].name.as_deref(), Some("Beasthog"));
        assert_eq!(ok[0].credit.authors, ["Group Bocked"]);
        assert_eq!(ok[0].credit.released.as_deref(), Some("2005"));
        assert!(parse_credits("").unwrap().is_empty());
        let twice = format!("[[mod]]\nmap_id = \"{id}\"\n[[mod]]\nmap_id = \"{id}\"\n");
        assert!(format!("{:#}", parse_credits(&twice).unwrap_err()).contains("twice"));
        let bad_date = format!("[[mod]]\nmap_id = \"{id}\"\nreleased = \"soon\"\n");
        assert!(parse_credits(&bad_date).is_err());
        assert!(parse_credits("[[mod]]\nmap_id = \"nope\"\n").is_err());
    }

    #[test]
    fn the_published_mods_credits_file_reads() {
        let all = parse_credits(include_str!("../../../../docs/game/mod-credits.toml")).unwrap();
        assert!(all.len() >= 47, "{}", all.len());
        assert!(
            all.iter().all(|e| e.name.is_some()),
            "every entry names its package"
        );
        // Nobody is credited as the uploader.
        assert!(all.iter().all(|e| {
            !e.credit
                .authors
                .iter()
                .any(|a| a.eq_ignore_ascii_case("afr"))
        }));
    }

    #[test]
    fn the_operator_credits_published_packages_from_a_file() {
        let dir = std::env::temp_dir().join(format!(
            "h2-live-credit-{}-{}",
            std::process::id(),
            live_proto::sign::random_id()
        ));
        let server = live_server::start_embedded(
            live_server::MEMORY_DB,
            "127.0.0.1:0".parse().unwrap(),
            &dir.join("server"),
            Default::default(),
        )
        .unwrap();
        let client = Client::at(&server.url).unwrap();
        let (created, key) = client.create_account("Importer", None).unwrap();
        let accounts = dir.join("accounts.json");
        let mut list_of = Vec::new();
        live_accounts::upsert(
            &mut list_of,
            LocalAccount::new(
                created.xuid,
                created.gamertag.as_str(),
                &client.base,
                &client.discovery,
                &key,
            ),
        );
        live_accounts::save(&accounts, &list_of).unwrap();
        let pkg = dir.join("hog");
        std::fs::create_dir_all(&pkg).unwrap();
        let patch = b"PATCH invented hog".to_vec();
        std::fs::write(pkg.join("hog.ips"), &patch).unwrap();
        let mut m = Manifest::retail("zanzibar", Sha256([0x22; 32]));
        m.package.name = "Beasthog".into();
        m.package.author = Some("A Guess".into());
        m.patches = vec![Layer {
            file: "hog.ips".into(),
            sha256: Sha256::of(&patch),
        }];
        std::fs::write(pkg.join(MANIFEST_FILE), m.to_toml()).unwrap();
        let id = publish(&client, &accounts, None, &pkg, None, None)
            .unwrap()
            .map
            .summary
            .map_id;

        let wanted = parse_credits(&format!(
            "[[mod]]\nmap_id = \"{id}\"\nname = \"Beasthog\"\nauthors = [\"Group Bocked\"]\nreleased = \"2005\"\n"
        ))
        .unwrap();
        let op = Signer::Operator(
            crate::live_cmd::operator(Some(dir.join("server").display().to_string()), &client)
                .unwrap(),
        );
        let said = apply_credits(&client, &op, &wanted, true).unwrap();
        assert!(
            said[0].contains("would credit Group Bocked (now A Guess)"),
            "{said:?}"
        );
        assert_eq!(
            list(&client, None, None).unwrap()[0].credit.as_deref(),
            Some("A Guess")
        );
        let said = apply_credits(&client, &op, &wanted, false).unwrap();
        assert!(said[0].ends_with("credited Group Bocked"), "{said:?}");
        let listed = &list(&client, None, None).unwrap()[0];
        assert_eq!(listed.credit.as_deref(), Some("Group Bocked"));
        assert_eq!(listed.author.gamertag, "Importer");
        let said = apply_credits(&client, &op, &wanted, false).unwrap();
        assert!(said[0].ends_with("already Group Bocked"), "{said:?}");

        // A plain account is no admin; a wrong name or id sends nothing.
        let me = Signer::Account(pick_account(&client, &accounts, None).unwrap());
        let mut other = wanted.clone();
        other[0].credit.authors = vec!["Someone".into()];
        assert!(apply_credits(&client, &me, &other, false).is_err());
        other[0].name = Some("Not Beasthog".into());
        assert!(apply_credits(&client, &op, &other, false).is_err());
        other[0].name = None;
        other[0].map_id = MapId([7; 32]);
        assert!(apply_credits(&client, &op, &other, false).is_err());
        assert_eq!(
            list(&client, None, None).unwrap()[0].credit.as_deref(),
            Some("Group Bocked")
        );
        drop(server);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sizes_read_well() {
        assert_eq!(fmt_size(12), "12 bytes");
        assert_eq!(fmt_size(2048), "2.0 KiB");
        assert_eq!(fmt_size(3 << 20), "3.0 MiB");
    }
}
