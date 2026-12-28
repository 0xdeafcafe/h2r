//! `h2 ui`: print a screen's widget tree from its `wgit` definition, or with
//! `--all` validate every UI tag of one map or of the whole disc.
//!
//! Prints widget kinds, rectangles (UI units, origin at screen centre, Y up),
//! bitmap tag paths, animation indices and string IDs with their string-ID
//! names. It never resolves or prints localized text.
use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs::File;
use std::io::BufReader;
use std::path::PathBuf;
use std::rc::Rc;

use anyhow::{Context, Result, anyhow, bail};
use cli_help::Help;
use map::{Map, TagId, TagQuery};
use tags::ui::{
    self, AnimationRef, BitmapBlock, MapSource, Rect, Screen, ShaderBitmap, SharedGlobals,
    SkinTree, TagRef, TextBlock, UiTag,
    check::{MapCheck, check_map},
};
use tags::wire::StringId;

static HELP: Help = Help {
    name: "h2 ui",
    usage: &[
        "h2 ui MAP SCREEN [--disc <PATH>]",
        "h2 ui --all <MAP|all> [--disc <PATH>]",
        "h2 ui preview <SCREEN|list> [OPTIONS]",
        "h2 ui sheet [OPTIONS]",
        "h2 ui export-yaml [--out <PATH>]",
        "h2 ui inject [OPTIONS]",
    ],
    summary: "Print the widget tree of a map's screen, check a map's UI tags, or draw our screens.",
    commands: &[
        ("MAP SCREEN", "print the widget tree of the wgit tag SCREEN in MAP (a map name or file)"),
        ("preview", "draw one of our screens in its states, offline"),
        ("sheet", "draw every screen of ours in every state, and one page of all"),
        ("export-yaml", "write our screens as YAML under content/ui"),
        ("inject", "build a map with our screens in it and check it"),
    ],
    options: &[
        ("--all", "check every wgit, wgtz, wigl and skin tag of MAP, or of every disc map with `all`"),
        ("--disc <PATH>", "the Halo 2 disc (default: the repo disc)"),
    ],
    sections: &[(
        "NOTES",
        &[
            ("widget tree", "kinds, rectangles [top left bottom right] in UI units (origin at centre, Y up), bitmap paths, string IDs"),
            ("localized text", "is never printed"),
            ("--all", "exits non-zero on a failure, a map without UI tags, or a map without exactly one wigl"),
            ("verbs", "`h2 ui <verb> --help` lists each verb's options"),
        ],
    )],
    examples: &[
        "h2 ui mainmenu main_menu",
        "h2 ui --all mainmenu",
        "h2 ui --all all",
        "h2 ui preview list",
    ],
    see: &["docs/extensions/game/ui-builder.md"],
};

/// The UI docs for the subcommands that run without boot: the checkout's
/// `ui` package, else boot's (`boot::packages::install_ui_docs_for_tool`).
fn checkout_docs() -> Result<()> {
    boot::packages::install_ui_docs_for_tool().map_err(|e| anyhow!(e))
}

pub(super) fn run(args: Vec<String>) -> Result<()> {
    match args.first().map(String::as_str) {
        Some("preview") => return checkout_docs().and_then(|()| preview(args[1..].to_vec())),
        Some("sheet") => return checkout_docs().and_then(|()| sheet(args[1..].to_vec())),
        Some("export-yaml") => return checkout_docs().and_then(|()| export_yaml(&args[1..])),
        Some("inject") => return inject(&args[1..]),
        _ => {}
    }
    let mut args = args.into_iter();
    let (mut positional, mut disc, mut all) = (Vec::new(), None, false);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--all" => all = true,
            "--disc" => {
                disc = Some(PathBuf::from(
                    args.next().ok_or_else(|| HELP.error("--disc needs an ISO path"))?,
                ))
            }
            "-h" | "--help" => HELP.exit(),
            s if s.starts_with('-') => return Err(HELP.unknown(s)),
            _ => positional.push(a),
        }
    }
    match (all, positional.as_slice()) {
        (true, [target]) => validate(target, disc),
        (false, [map_name, screen]) => {
            let mut map = super::maps::load_map(map_name, disc)?;
            let id = map
                .tag(TagQuery::NameInGroup(screen, ui::SCREEN))
                .with_context(|| format!("no wgit tag named {screen}"))?
                .id;
            let mut out = String::new();
            Printer::new(&mut map)?.screen(id, &mut out)?;
            print!("{out}");
            Ok(())
        }
        _ => Err(HELP.error("expected MAP SCREEN, or --all MAP")),
    }
}

/// `--all`: check one map, or every map on the disc with `all`.
fn validate(target: &str, disc: Option<PathBuf>) -> Result<()> {
    let mut total = MapCheck::default();
    let mut maps = 0;
    if target == "all" {
        let disc = disc.map(Ok).unwrap_or_else(super::default_disc)?;
        let mut iso = super::open_iso(&disc)?;
        let entries = iso.entries()?;
        for e in entries
            .iter()
            .filter(|e| !e.is_dir && e.path.to_ascii_lowercase().ends_with(".map"))
        {
            let mut map = super::maps::disc_map(&disc, iso.partition_offset(), e)?;
            total.merge(prefixed(&e.path, check_map(&mut map)));
            maps += 1;
        }
        if maps == 0 {
            bail!("no maps on {}", disc.display());
        }
    } else {
        let mut map = super::maps::load_map(target, disc)?;
        total = prefixed(target, check_map(&mut map));
        maps = 1;
    }
    print!("{}", report(maps, &total));
    for f in &total.failures {
        eprintln!("{f}");
    }
    if !total.failures.is_empty() {
        bail!("{} UI failures", total.failures.len());
    }
    Ok(())
}

fn prefixed(map: &str, mut c: MapCheck) -> MapCheck {
    for f in &mut c.failures {
        *f = format!("{map}: {f}");
    }
    c
}

fn report(maps: usize, c: &MapCheck) -> String {
    let mut s = format!(
        "{maps} maps\ngroup   tags  fail   blocks  nonempty  aliased  foreign  elements    refs  widgets\n"
    );
    for (g, n) in &c.groups {
        let _ = writeln!(
            s,
            "{g}  {:>6} {:>5} {:>8} {:>9} {:>8} {:>8} {:>9} {:>7} {:>8}",
            n.tags,
            n.failures,
            n.stats.blocks,
            n.stats.nonempty_blocks,
            n.stats.aliased_blocks,
            n.stats.foreign_aliases,
            n.stats.elements,
            n.stats.references,
            n.widgets
        );
    }
    let _ = writeln!(
        s,
        "max skin depth {}, largest decode {} of {} budget bytes, skipped table cells {}, \
         ignored shape groups {}\n{} failures",
        c.max_skin_depth,
        c.max_decode_bytes,
        c.budget,
        c.skipped_cells,
        c.ignored_shape_groups,
        c.failures.len()
    );
    s
}

struct Printer<'a> {
    src: MapSource<'a, BufReader<File>>,
    shared: SharedGlobals,
    bitmaps: HashMap<TagId, Vec<Option<(i16, i16)>>>,
    skins: HashMap<TagId, Rc<SkinTree>>,
}

/// `[top left bottom right]`.
fn rect(r: Rect) -> String {
    format!("[{} {} {} {}]", r.top, r.left, r.bottom, r.right)
}
fn anim(a: AnimationRef) -> String {
    a.index().map_or(String::new(), |i| format!(" anim {i}"))
}
/// `(width, height)` as UI units; `None` if a dimension does not fit in i16.
fn image_size(d: [u16; 3]) -> Option<(i16, i16)> {
    Some((i16::try_from(d[0]).ok()?, i16::try_from(d[1]).ok()?))
}

impl<'a> Printer<'a> {
    fn new(map: &'a mut Map<BufReader<File>>) -> Result<Self> {
        let wigl: Vec<TagId> = map
            .tags()
            .iter()
            .filter(|t| t.group == ui::SHARED_GLOBALS)
            .map(|t| t.id)
            .collect();
        let [id] = wigl.as_slice() else {
            bail!(
                "map has {} wigl (shared UI globals) tags; expected exactly 1",
                wigl.len()
            )
        };
        let mut src = MapSource::new(map);
        let shared = match src.decode_tag(*id) {
            Ok(d) => match d.tag {
                UiTag::SharedGlobals(g) => *g,
                _ => bail!("wigl {id} did not decode as shared globals"),
            },
            Err(e) => return Err(anyhow!(e).context(format!("decoding wigl {id}"))),
        };
        Ok(Self {
            src,
            shared,
            bitmaps: HashMap::new(),
            skins: HashMap::new(),
        })
    }
    fn name(&self, r: TagRef) -> String {
        match r.id {
            None => "none".into(),
            Some(id) => match self.src.map_ref().tag(id) {
                Ok(t) => format!("{} {}", t.group, t.name.as_deref().unwrap_or("<unnamed>")),
                Err(_) => format!("{id} <unresolved>"),
            },
        }
    }
    /// String ID value plus its string-ID name (an identifier, not the text).
    fn sid(&self, s: StringId) -> String {
        match s.resolve(self.src.map_ref().strings()) {
            Ok(Some("")) => format!("sid {:#010x} <empty>", s.0),
            Ok(Some(name)) => format!("sid {:#010x} {name}", s.0),
            Ok(None) => "sid none".into(),
            Err(_) => format!("sid {:#010x} <bad>", s.0),
        }
    }
    /// Size of every image of a bitmap tag, `None` where it overflows i16.
    fn image_sizes(&mut self, id: TagId) -> Vec<Option<(i16, i16)>> {
        if let Some(v) = self.bitmaps.get(&id) {
            return v.clone();
        }
        let sizes = match tags::DecodedTag::read(self.src.map(), id) {
            Ok(tags::DecodedTag {
                data: tags::TagData::Bitmap(b),
                ..
            }) => b.images.iter().map(|i| image_size(i.dimensions)).collect(),
            _ => Vec::new(),
        };
        self.bitmaps.insert(id, sizes.clone());
        sizes
    }
    /// A skin and its nested table skins, decoded once per run.
    fn skin_tree(&mut self, id: TagId) -> Result<Rc<SkinTree>> {
        if let Some(t) = self.skins.get(&id) {
            return Ok(t.clone());
        }
        let (tree, _) =
            ui::resolve_skin(&mut self.src, id).with_context(|| format!("decoding skin {id}"))?;
        let tree = Rc::new(tree);
        self.skins.insert(id, tree.clone());
        Ok(tree)
    }

    fn screen(&mut self, id: TagId, out: &mut String) -> Result<()> {
        let decoded = self.src.decode_tag(id)?;
        let UiTag::Screen(s) = decoded.tag else {
            bail!("not a screen")
        };
        let path = self.src.map_ref().tag(id)?.name.clone().unwrap_or_default();
        writeln!(
            out,
            "screen {path} ({id}) screen_id {} flags {:#x}",
            s.screen_id, s.flags
        )?;
        writeln!(out, "  strings {}", self.name(s.strings))?;
        self.header(&s, out)?;
        if s.shape_group != 0 {
            let note = if self.shared.shape_group(s.shape_group).is_none() {
                " (not in wigl; ignored by the engine)"
            } else {
                ""
            };
            writeln!(out, "  shape group {}{note}", s.shape_group - 1)?;
        }
        for (i, l) in s.string_lists.iter().enumerate() {
            writeln!(out, "  string list {i}: {} string IDs", l.strings.len())?;
        }
        for b in &s.preload_bitmaps {
            writeln!(out, "  preload {}", self.name(*b))?;
        }
        for (i, p) in s.panes.iter().enumerate() {
            writeln!(out, "  pane {i}{}", anim(p.animation))?;
            for b in &p.buttons {
                let bitmap = if b.bitmap.id.is_some() {
                    format!(" bitmap {}", self.name(b.bitmap))
                } else {
                    String::new()
                };
                writeln!(
                    out,
                    "    button {} font {} {}{bitmap}{}",
                    rect(b.rect),
                    b.font,
                    self.sid(b.string),
                    anim(b.animation)
                )?;
            }
            for l in &p.lists {
                let skin = self.shared.skin(l.skin);
                let skin_name = skin.map_or_else(|| "<out of range>".into(), |r| self.name(r));
                writeln!(
                    out,
                    "    list anchor ({}, {}) items {} skin {} {skin_name}{}",
                    l.anchor.x,
                    l.anchor.y,
                    l.visible_items,
                    l.skin,
                    anim(l.animation)
                )?;
                if let Some(id) = skin.and_then(|r| r.id) {
                    let tree = self.skin_tree(id)?;
                    self.skin(&tree, "      ", out)?;
                }
            }
            for t in &p.text_blocks {
                self.text(t, "    ", out)?;
            }
            for b in &p.bitmaps {
                self.bitmap(b, "    ", out)?;
            }
            for m in &p.model_scenes {
                writeln!(
                    out,
                    "    model scene viewport {} objects {}+{}{}",
                    rect(m.viewport),
                    m.objects.len(),
                    m.secondary_objects.len(),
                    anim(m.animation)
                )?;
            }
            for b in &p.shader_bitmaps {
                self.shader_bitmap(b, "    ", out)?;
            }
            for t in &p.tables {
                writeln!(
                    out,
                    "    table anchor ({}, {}) cells {} ({} cols x {} rows) skin {}",
                    t.anchor.x,
                    t.anchor.y,
                    t.cells,
                    t.columns,
                    t.rows,
                    self.name(t.skin)
                )?;
                if let Some(id) = t.skin.id {
                    let tree = self.skin_tree(id)?;
                    self.skin(&tree, "      ", out)?;
                }
            }
        }
        Ok(())
    }

    fn header(&self, s: &Screen, out: &mut String) -> Result<()> {
        if s.flags & Screen::NO_HEADER != 0 {
            writeln!(out, "  header hidden")?;
            return Ok(());
        }
        let slot = s.header_layout();
        writeln!(
            out,
            "  header {} font {} {}",
            rect(self.shared.header_layouts[slot].header),
            self.shared.header_fonts[slot],
            self.sid(s.header)
        )?;
        Ok(())
    }

    fn text(&self, t: &TextBlock, indent: &str, out: &mut String) -> Result<()> {
        writeln!(
            out,
            "{indent}text {} font {} justify {} {}{}",
            rect(t.rect),
            t.font,
            ui::justification(t.flags),
            self.sid(t.string),
            anim(t.animation)
        )?;
        Ok(())
    }

    fn shader_bitmap(&self, b: &ShaderBitmap, indent: &str, out: &mut String) -> Result<()> {
        writeln!(
            out,
            "{indent}shader bitmap {} {} shader {}",
            rect(b.rect),
            self.name(b.bitmap),
            self.name(b.shader)
        )?;
        Ok(())
    }

    fn bitmap(&mut self, b: &BitmapBlock, indent: &str, out: &mut String) -> Result<()> {
        let sizes = b
            .bitmap
            .id
            .map(|id| self.image_sizes(id))
            .unwrap_or_default();
        // The update uses the selected image when it is in range, else image 0.
        let index = usize::try_from(b.image)
            .ok()
            .filter(|&i| i < sizes.len())
            .unwrap_or(0);
        let size = sizes.get(index).copied().flatten();
        let kind = if b.flags & BitmapBlock::METER != 0 {
            "meter"
        } else {
            "bitmap"
        };
        let mut extra = String::new();
        if b.scroll_rate != [0.0, 0.0] {
            write!(extra, " scroll {:?}", b.scroll_rate)?;
        }
        if b.sprite_fps >= 0.001 {
            write!(extra, " fps {}", b.sprite_fps)?;
        }
        if b.render_depth_bias != 0 {
            write!(extra, " depth {}", b.render_depth_bias)?;
        }
        writeln!(
            out,
            "{indent}{kind} {} {} image {index}{extra}{}",
            rect(b.rect(size)),
            self.name(b.bitmap),
            anim(b.animation)
        )?;
        Ok(())
    }

    fn skin(&mut self, tree: &SkinTree, indent: &str, out: &mut String) -> Result<()> {
        let s = &tree.skin;
        writeln!(out, "{indent}skin widgets, relative to each item origin:")?;
        for t in &s.text_blocks {
            self.text(t, indent, out)?;
        }
        for b in &s.bitmaps {
            self.bitmap(b, indent, out)?;
        }
        for b in &s.shader_bitmaps {
            self.shader_bitmap(b, indent, out)?;
        }
        for (t, nested) in s.tables.iter().zip(&tree.tables) {
            writeln!(
                out,
                "{indent}table cells {} ({} cols x {} rows) skin {}",
                t.cells,
                t.columns,
                t.rows,
                self.name(t.skin)
            )?;
            if let Some(n) = nested {
                self.skin(n, &format!("{indent}  "), out)?;
            }
        }
        Ok(())
    }
}

static HELP_PREVIEW: Help = Help {
    name: "h2 ui preview",
    usage: &["h2 ui preview <SCREEN|list> [OPTIONS]"],
    summary: "Draw one of our screens in its states and check what was drawn.",
    commands: &[],
    options: &[
        ("--state <NAME|all>", "draw this state (default: all)"),
        ("--focus <N>", "draw the sample with the focus on row N"),
        ("--press <INPUTS>", "step from --state through up,down,left,right,a,b,x,y,start,back"),
        ("--animation <all|in:TICK|out:TICK>", "sample the opening or closing transition (all: five frames)"),
        ("--synthetic", "draw from layout numbers and block text, not the disc"),
        ("--strict", "exit non-zero when any state has a finding"),
        ("--disc <PATH>", "the Halo 2 disc (default: the repo disc)"),
        ("--out <PATH>", "the folder for the images (default: $TMPDIR)"),
    ],
    sections: &[(
        "NOTES",
        &[
            ("SCREEN", "a name from `h2 ui preview list`, which also prints each screen's states"),
            ("output", "SCREEN-STATE.png and .json; the JSON holds the findings and each widget's footprint"),
            ("--press", "prints each effect and draws the end state as STATE-pressed"),
            ("findings", "the kit's checks of each resting state, printed"),
        ],
    )],
    examples: &["h2 ui preview list", "h2 ui preview signin-code --synthetic --out /tmp/ui", "h2 ui preview signin-code --state code --press up,a"],
    see: &["docs/extensions/game/ui-builder.md"],
};

static HELP_SHEET: Help = Help {
    name: "h2 ui sheet",
    usage: &["h2 ui sheet [--synthetic] [--disc <PATH>] [--out <PATH>]"],
    summary: "Draw every screen of ours in every state, and sheet.png with all of them on one page.",
    commands: &[],
    options: &[
        ("--synthetic", "draw from layout numbers and block text, not the disc"),
        ("--disc <PATH>", "the Halo 2 disc (default: the repo disc)"),
        ("--out <PATH>", "the folder for the images (default: $RUSH_KEEP/ui-builder)"),
    ],
    sections: &[],
    examples: &["h2 ui sheet --synthetic --out /tmp/ui-sheet", "h2 ui sheet --disc disc/halo2.iso"],
    see: &["docs/extensions/game/ui-builder.md"],
};

/// The options `preview` and `sheet` share.
#[derive(Default)]
struct DrawArgs {
    name: Option<String>,
    state: Option<String>,
    focus: Option<usize>,
    press: Option<String>,
    animation: Option<Vec<boot::ui_kit::animation::Phase>>,
    synthetic: bool,
    strict: bool,
    disc: Option<PathBuf>,
    out: Option<PathBuf>,
}

fn draw_args(args: Vec<String>, help: &'static Help) -> Result<DrawArgs> {
    let mut args = args.into_iter();
    let mut d = DrawArgs::default();
    while let Some(a) = args.next() {
        let mut value = |what: &str| args.next().ok_or_else(|| help.error(format!("{a} needs {what}")));
        match a.as_str() {
            "--state" => d.state = Some(value("a name or all")?),
            "--focus" => d.focus = Some(value("a row")?.parse()?),
            "--press" => d.press = Some(value("inputs: up,a,b")?),
            "--animation" => d.animation = Some(animation_phases(&value("all, in:TICK or out:TICK")?)?),
            "--synthetic" => d.synthetic = true,
            "--strict" => d.strict = true,
            "--disc" => d.disc = Some(PathBuf::from(value("an ISO path")?)),
            "--out" => d.out = Some(PathBuf::from(value("a directory")?)),
            "-h" | "--help" => help.exit(),
            s if s.starts_with('-') => return Err(help.unknown(s)),
            _ if d.name.is_none() => d.name = Some(a),
            _ => return Err(help.error("one screen only")),
        }
    }
    Ok(d)
}

fn animation_phases(value: &str) -> Result<Vec<boot::ui_kit::animation::Phase>> {
    use boot::ui_kit::animation::{Phase, SAMPLES};
    if value == "all" {
        return Ok(SAMPLES.to_vec());
    }
    let (direction, tick) = value
        .split_once(':')
        .context("--animation needs all, in:TICK or out:TICK")?;
    let tick = tick
        .parse()
        .context("animation tick must be a nonnegative integer")?;
    let phase = match direction {
        "in" => Phase::In(tick),
        "out" => Phase::Out(tick),
        _ => bail!("animation direction must be in or out"),
    };
    Ok(vec![phase])
}

static HELP_INJECT: Help = Help {
    name: "h2 ui inject",
    usage: &["h2 ui inject [--map <mainmenu|shared|single_player_shared>] [--disc <PATH>] [--data <PATH>]"],
    summary: "Build a map with its retail edits and our screens in it, cache it and check it.",
    commands: &[],
    options: &[
        ("--map <NAME>", "the map: mainmenu, shared or single_player_shared (default: mainmenu)"),
        ("--disc <PATH>", "the Halo 2 disc (default: the repo disc)"),
        ("--data <PATH>", "the data root, whose packages/cache/ holds the result (default: the data root)"),
    ],
    sections: &[(
        "NOTES",
        &[
            ("edits", "the retail edits in content/ui/retail-edits, then our screens, through the baked UI package"),
            ("check", "runs the `h2 ui --all` checks on the result; the editor can open it as a loose map"),
        ],
    )],
    examples: &["h2 ui inject", "h2 ui inject --map shared --data /tmp/h2data"],
    see: &["docs/extensions/game/ui-in-maps.md"],
};

/// `h2 ui inject`: the map with our screens in it, built or read from the
/// host cache, and checked the way `h2 ui --all` checks a map.
fn inject(args: &[String]) -> Result<()> {
    let (mut stem, mut disc, mut data) = ("mainmenu".to_owned(), None, None);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--map" => stem = it.next().ok_or_else(|| HELP_INJECT.error("--map needs a name"))?.clone(),
            "--disc" => disc = Some(PathBuf::from(it.next().ok_or_else(|| HELP_INJECT.error("--disc needs an ISO path"))?)),
            "--data" => data = Some(PathBuf::from(it.next().ok_or_else(|| HELP_INJECT.error("--data needs a folder"))?)),
            "-h" | "--help" => HELP_INJECT.exit(),
            _ => return Err(HELP_INJECT.unknown(a)),
        }
    }
    let data = data.unwrap_or_else(content::store::default_data_root);
    let mut source = super::maps::load_map(&stem, disc)?;
    let size = u64::from(source.header().file_size);
    let original = source.read_file_range(0, size)?;
    let stem = stem.to_ascii_lowercase();
    let mut rewrite = boot::packages::ui_rewrite(&data).map_err(|e| anyhow!(e))?;
    let built = rewrite
        .rebuild(&stem, &original)
        .map_err(|e| anyhow!(e))?
        .with_context(|| format!("the UI package does not target {stem}"))?;
    let served = rewrite.served();
    let served = served.lock().unwrap_or_else(|e| e.into_inner());
    let record = &served[&stem];
    println!(
        "{} screens added, {} tags changed in {stem}{}{}",
        record.added,
        record.changed,
        if built.from_cache { " (from cache)" } else { "" },
        built
            .file
            .as_ref()
            .map(|f| format!(", {}", f.display()))
            .unwrap_or_default()
    );
    let mut checked = Map::from_reader(std::io::Cursor::new(built.bytes))?;
    // The goof as the game reads it (0x149f88, community_variants::offered).
    let goof = if checked.tags().iter().any(|t| t.group == tags::ui::VARIANT_SETTINGS) {
        let walked = boot::ui_kit::inject::settings::check_goof(&mut checked)
            .map_err(|e| anyhow!("goof check failed: {e}"))?;
        format!(
            "goof ok: {} pages, {} sily refs, {} options, {} built-ins, {} pairs\n",
            walked.pages, walked.refs, walked.options, walked.builtins, walked.pairs
        )
    } else {
        String::new()
    };
    print!("{goof}");
    let check = check_map(&mut checked);
    print!("{}", report(1, &check));
    for f in &check.failures {
        eprintln!("{f}");
    }
    if !check.failures.is_empty() {
        bail!("{} UI failures", check.failures.len());
    }
    Ok(())
}

static HELP_EXPORT: Help = Help {
    name: "h2 ui export-yaml",
    usage: &["h2 ui export-yaml [--out <PATH>]"],
    summary: "Write every screen of ours as YAML, with the tokens and presets they use.",
    commands: &[],
    options: &[("--out <PATH>", "the folder to write, as DIR/screens/NAME.yaml and DIR/design.yaml (default: content/ui)")],
    sections: &[],
    examples: &["h2 ui export-yaml", "h2 ui export-yaml --out /tmp/ui-yaml"],
    see: &["docs/extensions/game/ui-builder.md"],
};

/// `h2 ui export-yaml`: the screens' presentation, from their Rust, as the
/// files in `content/ui/` (`boot::ui_kit::data::export`).
fn export_yaml(args: &[String]) -> Result<()> {
    // The leaf features' screens, in the kit's registry.
    boot::registration::register_screens();
    let mut out = PathBuf::from("content/ui");
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--out" => out = it.next().ok_or_else(|| HELP_EXPORT.error("--out needs a folder"))?.into(),
            "-h" | "--help" => HELP_EXPORT.exit(),
            _ => return Err(HELP_EXPORT.unknown(a)),
        }
    }
    let written = boot::ui_kit::data::export::export(&out)?;
    println!("wrote {} files under {}", written.len(), out.display());
    Ok(())
}

/// `h2 ui preview`: a screen of ours drawn offline in its states
/// (docs/extensions/game/ui-builder.md).
fn preview(args: Vec<String>) -> Result<()> {
    // The leaf features' screens, in the kit's registry.
    boot::registration::register_screens();
    use boot::ui_kit::{preview, screens};
    let a = draw_args(args, &HELP_PREVIEW)?;
    let name = a.name.clone().ok_or_else(|| HELP_PREVIEW.error("`preview` needs a SCREEN or `list`"))?;
    if name == "list" {
        for n in screens::NAMES {
            let states: Vec<String> = screens::states(n)
                .unwrap_or_default()
                .into_iter()
                .map(|s| s.0)
                .collect();
            println!("{n}: {}", states.join(", "));
        }
        return Ok(());
    }
    let mut states = screens::states(&name)
        .with_context(|| format!("no screen {name:?}; one of {:?}", screens::NAMES))?;
    if let Some(presses) = &a.press {
        use boot::ui_kit::input::Input;
        let mut live = screens::live(&name).context("no page")?;
        let start = a
            .state
            .clone()
            .filter(|s| s != "all")
            .unwrap_or_else(|| live.state_names()[0].clone());
        if !live.go(&start) {
            bail!(
                "{name} has no state {start:?}; one of {:?}",
                live.state_names()
            );
        }
        println!("{start}: {}", live.summary());
        for p in presses.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            let input = Input::named(p).with_context(|| format!("no input {p:?}"))?;
            let effect = live.press(input);
            println!("{input:?}: {effect}; {}", live.summary());
        }
        states = vec![(format!("{start}-pressed"), live.spec())];
    } else if let Some(f) = a.focus {
        let mut s = screens::sample(&name).context("no sample")?;
        s.focus = f;
        states = vec![(format!("focus-{f}"), s)];
    } else if let Some(want) = a.state.as_deref().filter(|w| *w != "all") {
        states.retain(|(n, _)| n == want);
        if states.is_empty() {
            let known: Vec<String> = screens::states(&name)
                .unwrap_or_default()
                .into_iter()
                .map(|s| s.0)
                .collect();
            bail!("{name} has no state {want:?}; one of {known:?}");
        }
    }
    let disc = if a.synthetic {
        None
    } else {
        let iso = a.disc.map(Ok).unwrap_or_else(super::default_disc)?;
        Some(preview::Disc::open(&iso)?)
    };
    let from = match &disc {
        Some(d) => preview::From::Disc(d),
        None => preview::From::Synthetic,
    };
    let dir = a.out.unwrap_or_else(std::env::temp_dir);
    let mut reports = Vec::new();
    for (state, spec) in &states {
        println!("{state}: {}", spec.log_line());
        let view = from.view(spec, state)?;
        let r = boot::ui_kit::findings::of_state(&from, spec, &view)?;
        for f in &r.findings {
            println!("{state}: {f}");
        }
        for n in &r.notes {
            println!("{state}: note: {n}");
        }
        if !r.skipped.is_empty() {
            println!(
                "{state}: layout: not checked without art: {}",
                r.skipped.join(", ")
            );
        }
        let drawn = preview::render_traced(&view, from.source()).footprints;
        reports.push((state.clone(), r, drawn));
    }
    let animated = a.animation.is_some();
    let written = if let Some(phases) = a.animation {
        preview::write_animation_states(&from, &dir, &name, &states, &phases)?
    } else {
        preview::write_states(&from, &dir, &name, &states)?
            .into_iter()
            .map(|(label, _)| label)
            .collect()
    };
    for label in written {
        let file = label.replace('/', "-");
        println!("wrote {}", dir.join(format!("{file}.png")).display());
    }
    record_findings(&dir, &name, &reports, animated, a.strict)
}

/// Each state's findings, notes and drawn footprints into its JSON beside
/// the picture, the count printed; `strict` fails on any finding.
fn record_findings(
    dir: &std::path::Path,
    name: &str,
    reports: &[(String, boot::ui_kit::findings::StateReport, Vec<boot::ui_kit::preview::Footprint>)],
    animated: bool,
    strict: bool,
) -> Result<()> {
    let mut found = 0;
    for (state, r, drawn) in reports {
        found += r.findings.len();
        if animated {
            continue;
        }
        let path = dir.join(format!("{name}-{state}.json"));
        let mut json: serde_json::Value = serde_json::from_slice(
            &std::fs::read(&path).with_context(|| path.display().to_string())?,
        )?;
        json["findings"] = serde_json::to_value(&r.findings)?;
        json["notes"] = serde_json::to_value(&r.notes)?;
        json["drawn"] = serde_json::to_value(drawn)?;
        std::fs::write(&path, serde_json::to_string_pretty(&json)?)?;
    }
    println!(
        "{found} finding(s) in {} state(s){}",
        reports.len(),
        if found > 0 && !strict { " (--strict fails on them)" } else { "" }
    );
    if strict && found > 0 {
        bail!("{found} finding(s) in {name}");
    }
    Ok(())
}

/// `h2 ui sheet`: every screen of ours in every state, and one page of all.
fn sheet(args: Vec<String>) -> Result<()> {
    // The leaf features' screens, in the kit's registry.
    boot::registration::register_screens();
    use boot::ui_kit::preview;
    let a = draw_args(args, &HELP_SHEET)?;
    if a.name.is_some()
        || a.state.is_some()
        || a.focus.is_some()
        || a.animation.is_some()
        || a.strict
    {
        return Err(HELP_SHEET.error("`sheet` takes only --synthetic, --disc and --out"));
    }
    let dir = match a.out {
        Some(d) => d,
        None => PathBuf::from(std::env::var_os("RUSH_KEEP").context("no --out and no $RUSH_KEEP")?)
            .join("ui-builder"),
    };
    let disc = if a.synthetic {
        None
    } else {
        let iso = a.disc.map(Ok).unwrap_or_else(super::default_disc)?;
        Some(preview::Disc::open(&iso)?)
    };
    let from = match &disc {
        Some(d) => preview::From::Disc(d),
        None => preview::From::Synthetic,
    };
    let path = preview::write_sheet(&from, &dir)?;
    println!("wrote {}", path.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::FourCC;

    #[test]
    fn help_documents_every_flag() {
        cli_help::assert_help_documented!(
            [super::HELP, super::HELP_PREVIEW, super::HELP_SHEET, super::HELP_INJECT, super::HELP_EXPORT],
            &[]
        );
    }

    #[test]
    fn rectangles_print_in_wire_order() {
        let r = Rect {
            top: 45,
            left: -255,
            bottom: 13,
            right: -191,
        };
        assert_eq!(rect(r), "[45 -255 13 -191]");
        assert_eq!(anim(AnimationRef(0)), "");
        assert_eq!(anim(AnimationRef(31)), " anim 30");
    }

    #[test]
    fn usage_and_bad_arguments() {
        assert!(run(vec!["sheet".into(), "--bogus".into()]).is_err());
        assert!(run(vec!["sheet".into(), "a".into()]).is_err());
        assert!(run(vec!["--bogus".into()]).is_err());
        assert!(run(vec!["only-one".into()]).is_err());
        // --all takes exactly one target.
        assert!(run(vec!["--all".into()]).is_err());
        assert!(run(vec!["--all".into(), "a".into(), "b".into()]).is_err());
    }

    /// `--press` steps the page and draws where it ends; a bad input or
    /// state is an error.
    #[test]
    fn preview_presses_step_the_page() {
        let out = std::env::temp_dir().join(format!("h2-ui-press-{}", std::process::id()));
        let args = |extra: &[&str]| {
            let mut v: Vec<String> = ["preview", "signin-code", "--synthetic", "--out"]
                .iter()
                .map(|s| s.to_string())
                .collect();
            v.push(out.display().to_string());
            v.extend(extra.iter().map(|s| s.to_string()));
            v
        };
        run(args(&["--state", "code", "--press", "up,right,a"])).unwrap();
        assert!(out.join("signin-code-code-pressed.png").exists());
        assert!(run(args(&["--press", "up,jump"])).is_err());
        assert!(run(args(&["--state", "nope", "--press", "a"])).is_err());
        let _ = std::fs::remove_dir_all(&out);
    }

    /// Every finding goes in the state's JSON with the drawn footprints;
    /// `--strict` fails on any, and passes a clean screen.
    #[test]
    fn preview_strict_fails_on_findings_and_writes_them() {
        let out = std::env::temp_dir().join(format!("h2-ui-strict-{}", std::process::id()));
        let args = |screen: &str, extra: &[&str]| {
            let mut v: Vec<String> = ["preview", screen, "--synthetic", "--out"]
                .iter()
                .map(|s| s.to_string())
                .collect();
            v.push(out.display().to_string());
            v.extend(extra.iter().map(|s| s.to_string()));
            v
        };
        // A state with a finding (no screen of ours keeps one): its JSON
        // takes the findings and the footprints, and --strict fails on it.
        use boot::ui_kit::findings::{Found, StateReport};
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(out.join("t-s.json"), "{}").unwrap();
        let faulty = StateReport {
            findings: vec![Found {
                check: "layout",
                kind: "unsafe".into(),
                ids: vec!["stray".into()],
                text: "stray: outside the title-safe area".into(),
                ..Found::default()
            }],
            ..StateReport::default()
        };
        let reports = vec![("s".to_string(), faulty, Vec::new())];
        assert!(record_findings(&out, "t", &reports, false, true).is_err());
        record_findings(&out, "t", &reports, false, false).unwrap();
        let json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(out.join("t-s.json")).unwrap()).unwrap();
        assert_eq!(json["findings"][0]["check"], "layout");
        assert_eq!(json["findings"][0]["kind"], "unsafe");
        assert!(json["drawn"].as_array().unwrap().is_empty());
        let clean = vec![("s".to_string(), StateReport::default(), Vec::new())];
        record_findings(&out, "t", &clean, false, true).unwrap();
        assert!(run(args("kit.example", &["--strict"])).is_ok());
        assert!(run(vec!["sheet".into(), "--strict".into()]).is_err());
        let _ = std::fs::remove_dir_all(&out);
    }

    #[test]
    fn preview_exports_reusable_transition_samples_for_playback() {
        let out = std::env::temp_dir().join(format!("h2-ui-motion-{}", std::process::id()));
        let args = |phase: &str| {
            [
                "preview",
                boot::theater_ui::OVERLAY,
                "--state",
                "playing",
                "--synthetic",
                "--out",
                out.to_str().unwrap(),
                "--animation",
                phase,
            ]
            .into_iter()
            .map(str::to_owned)
            .collect()
        };
        run(args("all")).unwrap();
        let stem = |phase| format!("{}-playing-{phase}", boot::theater_ui::OVERLAY);
        for phase in boot::ui_kit::animation::SAMPLES {
            assert!(out.join(format!("{}.png", stem(phase))).is_file());
        }
        let opening = stem(boot::ui_kit::animation::Phase::In(6));
        let json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(out.join(format!("{opening}.json"))).unwrap())
                .unwrap();
        assert_eq!(json["animation"]["in"], 6);
        assert!(
            json["widgets"]
                .as_array()
                .unwrap()
                .iter()
                .any(|w| w["id"] == "transport.time"
                    && w["alpha"].as_u64().is_some_and(|alpha| (1..255).contains(&alpha)))
        );
        assert!(run(args("in:2")).is_ok());
        assert!(run(args("out:nope")).is_err());
        let _ = std::fs::remove_dir_all(&out);
    }

    #[test]
    fn missing_map_file_is_an_error() {
        let missing = std::env::temp_dir().join("h2-ui-test-missing.map");
        let arg = missing.to_string_lossy().into_owned();
        // Not a file, so it is looked up on a disc that does not exist.
        let disc = vec!["--disc".into(), arg.clone() + ".iso"];
        let mut a = vec!["--all".into(), arg];
        a.extend(disc);
        assert!(run(a).is_err());
    }

    #[test]
    fn image_dimensions_that_overflow_i16_are_dropped() {
        assert_eq!(image_size([64, 32, 1]), Some((64, 32)));
        assert_eq!(image_size([40_000, 32, 1]), None);
        assert_eq!(image_size([64, u16::MAX, 1]), None);
    }

    #[test]
    fn report_lists_failures_count() {
        let mut c = MapCheck::default();
        c.failures
            .push("x: map has 0 wigl tags, expected exactly 1".into());
        let r = report(1, &c);
        assert!(r.starts_with("1 maps\n"));
        assert!(r.ends_with("1 failures\n"));
        assert_eq!(
            prefixed("m", c).failures[0],
            "m: x: map has 0 wigl tags, expected exactly 1"
        );
    }

    #[test]
    fn screen_group_is_wgit() {
        assert_eq!(ui::SCREEN, FourCC(*b"wgit"));
    }
}
