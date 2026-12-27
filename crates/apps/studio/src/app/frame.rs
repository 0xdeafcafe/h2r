//! The frame (docs/apps/studio/frame.md): the chain of hops from Here
//! outward, the chip every reference shows, and the peek and edit strip read
//! before a click or an edit. `chain.*` and `node.peek` (`api/chain.rs`,
//! `api/nodes.rs`) read and move it.
//!
//! Everything here is derived from an [`Address`], the [`Index`] (when it is
//! built) and the chain; nothing reads a tag. A chip built while the Index is
//! still building has no reach, and says so.
use serde_json::{Value, json};
use tags::defs::fourcc_text;

use super::graph::{Address, Index};

/// What a node is, for the chip's mark and colour and the bench it opens in
/// (the concept's "Types and destinations").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NodeType {
    /// The letter in the chip's brackets.
    pub mark: char,
    pub name: &'static str,
    /// The bench's primary lens.
    pub destination: &'static str,
}

const fn nt(mark: char, name: &'static str, destination: &'static str) -> NodeType {
    NodeType { mark, name, destination }
}

impl NodeType {
    pub const LEVEL: NodeType = nt('L', "Level", "World");
    pub const PLACEMENT: NodeType = nt('P', "Placement", "World");
    pub const TAG: NodeType = nt('T', "Tag data", "Tag data");
    pub const MODEL: NodeType = nt('M', "Model", "Model");
    pub const MATERIAL: NodeType = nt('H', "Material", "Material");
    pub const BITMAP: NodeType = nt('B', "Bitmap", "Pixels");
    pub const SOUND: NodeType = nt('S', "Sound", "Wave");
    pub const ANIMATION: NodeType = nt('A', "Animation", "Motion");
    pub const EFFECT: NodeType = nt('F', "Effect", "Effect");
    pub const CINEMATIC: NodeType = nt('C', "Cinematic", "Timeline");
    /// `U` has two destinations: a HUD and a Screen.
    pub const HUD: NodeType = nt('U', "HUD", "HUD");
    pub const SCREEN: NodeType = nt('U', "Screen", "Screen");
    /// A light source or the lighting of a level; `L` as the Level's mark.
    pub const LIGHT: NodeType = nt('L', "Light", "Light");
    pub const SCRIPT: NodeType = nt('R', "Script, rules", "Script");
    pub const PACKAGE: NodeType = nt('K', "Package, patch", "Packages");
    /// A block-out brush: `brush:<package>/<id>` (`app::blockout_bench`).
    pub const BRUSH: NodeType = nt('D', "Brush", "Brush");
    /// A reference card of the art bible, `reference:<id>`, or an encyclopedia
    /// article, `article:<slug>` (`app::reference`).
    pub const REFERENCE: NodeType = nt('V', "Reference card", "Card");
    pub const GAME: NodeType = nt('G', "Game, live object", "Engine");
    /// A raw resource has no row in the concept's table; it opens in Bytes.
    /// A string table (`unic`): the Text bench.
    pub const TEXT: NodeType = nt('N', "Text", "Strings");
    pub const RAW: NodeType = nt('X', "Raw resource", "Bytes");

    /// The type of a tag group; a group the table does not list is Tag data.
    /// `group` is the four characters of the group, or the eight hex digits
    /// a group with a space or a control byte is written in
    /// ([`tags::defs::fourcc_text`], so `sky ` arrives as `736b7920`).
    pub fn of_group(group: &str) -> NodeType {
        match group_name(group).as_str() {
            "scnr" | "sbsp" => Self::LEVEL,
            "ltmp" | "sky " | "fog " | "fpch" | "ligh" => Self::LIGHT,
            "hlmt" | "mode" | "coll" | "phmo" => Self::MODEL,
            "shad" | "stem" | "spas" => Self::MATERIAL,
            "bitm" => Self::BITMAP,
            // A line of dialogue is a sound; its mouth is a lens of it.
            "snd!" | "lsnd" | "udlg" => Self::SOUND,
            "jmad" => Self::ANIMATION,
            "effe" | "prt3" | "prtm" | "pmov" | "cont" | "deca" | "lens" | "mgs2" | "tdtl" | "egor" => {
                Self::EFFECT
            }
            "nhdt" | "hudg" => Self::HUD,
            "wgit" | "wgtz" | "wigl" | "skin" => Self::SCREEN,
            "unic" => Self::TEXT,
            _ => Self::TAG,
        }
    }

    /// The type of an address. A part of a tag opens in the tag's bench.
    pub fn of(a: &Address) -> NodeType {
        match a {
            Address::Map(_) => Self::LEVEL,
            Address::Tag { key, .. } => Self::of_group(&fourcc_text(key.group)),
            Address::Raw(_) => Self::RAW,
            Address::Other { kind, .. } => match kind.as_str() {
                "place" => Self::PLACEMENT,
                "cine" => Self::CINEMATIC,
                "script" | "rules" => Self::SCRIPT,
                "pkg" | "patch" => Self::PACKAGE,
                // Content of a package: `hud:<package>/<name>`, `screen:<package>/<name>`.
                "hud" => Self::HUD,
                "screen" => Self::SCREEN,
                // A package's Plan bench is of the block-out too (blockout.md).
                "brush" | "plan" => Self::BRUSH,
                "reference" | "article" => Self::REFERENCE,
                // The Font editor (`font:Fonts`): fonts are text's.
                "font" => Self::TEXT,
                _ => Self::GAME,
            },
        }
    }

    /// The type's colour, on the mark, the chain link and the bench header.
    pub fn colour(self) -> [f32; 4] {
        crate::theme::type_colour(self.mark)
    }
}

/// A group as four characters, lower-cased: the eight hex digits
/// `fourcc_text` writes for a group with a space in it are read back.
fn group_name(group: &str) -> String {
    match tags::defs::parse_fourcc(group) {
        Some(g) if group.len() == 8 => String::from_utf8_lossy(&g.0).into_owned().to_ascii_lowercase(),
        _ => group.to_ascii_lowercase(),
    }
}

/// The lenses after a tag's primary lens, in order.
pub const TAG_TABS: [&str; 4] = ["data", "bytes", "live", "changes"];

/// The lenses a type has of its own, beside `primary` and a tag's four
/// (docs/apps/studio/benches.md): `mouth` on a sound or a line of dialogue,
/// `rig` on a model or an animation, `light` on a level and on a light's
/// documents, `model` on a thing that opens on its form ([`KindTab::lens`]),
/// `vr` (the VR poses) on a weapon. A scenario's `light`,
/// `scripts`, `cinematics` and `playtest` name the Map home's tools
/// (`app::level_tab`): `chain.open` shows the tool and keeps the lens
/// `primary`.
pub fn own_lenses(a: &Address) -> &'static [&'static str] {
    match a {
        Address::Map(_) => &["light"],
        Address::Tag { key, .. } => {
            let group = fourcc_text(key.group);
            match group_name(&group).as_str() {
                "snd!" | "udlg" => &["mouth"],
                "hlmt" | "mode" | "jmad" => &["rig"],
                "vehi" | "bipd" => &["model"],
                "weap" => &["model", "vr"],
                "scnr" => &["light", "scripts", "cinematics", "playtest"],
                "sbsp" | "ltmp" | "sky " | "fog " | "fpch" | "ligh" => &["light"],
                _ => &[],
            }
        }
        _ => &[],
    }
}

/// The lens names a bench takes: `primary`, the type's own lenses
/// ([`own_lenses`]) and, on a tag, the four after them.
pub fn lens_ok(a: &Address, lens: &str) -> bool {
    lens == "primary"
        || own_lenses(a).contains(&lens)
        || (matches!(a, Address::Tag { .. }) && TAG_TABS.contains(&lens))
}

/// A tag's kind tab (docs/apps/studio/tag-editing.md, "Tabs"): the one tab
/// that draws the kind its own way. `id` is the tab's id as `tag.view` and
/// `tag.open` say it, and `lens` the link's lens it stands for: `primary`
/// where the tag opens on it, `model` for a vehicle, a weapon and a biped,
/// which open on Tag data. `views` are the switch inside it, each a lens of
/// the link (`lens` the first), and `rich` names the field panel's tag view
/// it draws (`fields::rich`) when it has no editor of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KindTab {
    pub id: &'static str,
    pub label: &'static str,
    pub lens: &'static str,
    pub views: &'static [(&'static str, &'static str)],
    pub rich: Option<&'static str>,
}

const fn kind(id: &'static str, label: &'static str) -> KindTab {
    KindTab { id, label, lens: "primary", views: &[], rich: None }
}
const fn rich(id: &'static str, label: &'static str, view: &'static str) -> KindTab {
    KindTab { id, label, lens: "primary", views: &[], rich: Some(view) }
}
/// A thing with a model, which opens on its form.
const fn thing(id: &'static str, label: &'static str) -> KindTab {
    KindTab { id, label, lens: "model", views: &[], rich: Some("model") }
}

/// The kind tab of a tag of `group`: none for a kind with no view of its
/// own (Tag data is its first tab).
pub fn kind_tab(group: map::FourCC) -> Option<KindTab> {
    Some(match &group.0 {
        b"snd!" => KindTab { views: &[("primary", "Wave"), ("mouth", "Lips")], ..kind("wave", "Wave") },
        b"lsnd" => kind("music", "Music"),
        b"udlg" => kind("lines", "Lines"),
        b"bitm" => kind("bitmap", "Picture"),
        b"hlmt" | b"mode" => rich("model", "Model", "model"),
        b"shad" => rich("shader", "Shader", "shader"),
        b"jmad" => kind("animation", "Animation"),
        b"scnr" | b"sbsp" => kind("scenario", "Scenario"),
        b"weap" => KindTab { views: &[("model", "Overview"), ("vr", "VR poses")], ..thing("weapon", "Weapon") },
        b"vehi" => thing("vehicle", "Vehicle"),
        b"bipd" => thing("biped", "Biped"),
        b"effe" => rich("effect", "Effect", "effect"),
        b"prt3" => rich("effect", "Effect", "particle"),
        b"deca" => rich("effect", "Effect", "decal"),
        b"lens" => rich("effect", "Effect", "flare"),
        b"ligh" => rich("effect", "Effect", "light"),
        b"sky " => rich("sky", "Sky", "sky"),
        b"clds" => rich("sky", "Sky", "clouds"),
        b"nhdt" | b"hudg" => kind("hud", "HUD"),
        b"wgit" | b"wgtz" | b"wigl" | b"skin" => kind("screen", "Screen"),
        b"unic" => kind("strings", "Strings"),
        _ => return None,
    })
}

/// The kind tab of the tag at `a`.
pub fn kind_tab_of(a: &Address) -> Option<KindTab> {
    match a {
        Address::Tag { key, .. } => kind_tab(key.group),
        _ => None,
    }
}

/// The tab a tag opens on: its kind tab where that is the `primary` lens,
/// else Tag data.
pub fn default_tab(a: &Address) -> &'static str {
    tab_of(a, "primary")
}

/// A tag's tabs in order (id, label): the one it opens on, then its kind
/// tab or Tag data, whichever is left, Bytes, Live and Changes. A raw
/// resource has Bytes and Changes only.
pub fn tag_tabs(a: &Address) -> Vec<(&'static str, &'static str)> {
    let mut out = Vec::new();
    match a {
        Address::Raw(_) => return vec![("bytes", "Bytes"), ("changes", "Changes")],
        Address::Tag { .. } => {}
        _ => return out,
    }
    out.push(("data", "Tag data"));
    if let Some(k) = kind_tab_of(a) {
        out.insert(usize::from(k.lens != "primary"), (k.id, k.label));
    }
    out.extend([("bytes", "Bytes"), ("live", "Live"), ("changes", "Changes")]);
    out
}

/// The tab a link's `lens` stands in: the kind tab's own lens and its views
/// (`mouth`, `rig`, `vr`) are the kind tab; `primary` is Tag data where the
/// kind tab is another lens, or there is none.
pub fn tab_of(a: &Address, lens: &str) -> &'static str {
    let kind = kind_tab_of(a);
    if let Some(k) = kind
        && (lens == k.lens || k.views.iter().any(|(v, _)| *v == lens))
    {
        return k.id;
    }
    match lens {
        "primary" | "data" => "data",
        "bytes" => "bytes",
        "live" => "live",
        "changes" => "changes",
        _ => kind.map_or("data", |k| k.id),
    }
}

/// The link lens tab `tab` (and its `view`) of the tag at `a` is: a kind
/// tab is its own lens or its view's. None when the tag has no such tab
/// or view.
pub fn lens_of(a: &Address, tab: &str, view: Option<&str>) -> Option<&'static str> {
    if let Some(k) = kind_tab_of(a)
        && tab == k.id
    {
        return match view {
            None => Some(k.lens),
            Some(v) => k.views.iter().find(|(_, label)| view_word(label) == v).map(|(lens, _)| *lens),
        };
    }
    if view.is_some() {
        return None;
    }
    tag_tabs(a).into_iter().find(|(id, _)| *id == tab).map(|(id, _)| id)
}

/// The view a link's `lens` shows inside its kind tab, by its id
/// (`clip`, `mouth`): none outside a kind tab with views.
pub fn view_of(a: &Address, lens: &str) -> Option<String> {
    let k = kind_tab_of(a)?;
    k.views.iter().find(|(v, _)| *v == lens).map(|(_, label)| view_word(label))
}

/// A view's id: its words, lower case, `_` for a space (`vr_poses`).
pub(crate) fn view_word(label: &str) -> String {
    label.to_ascii_lowercase().replace(' ', "_")
}

/// The groups a placement can be made of (the peek's **P place**).
pub const PLACEABLE: [&str; 11] = [
    "weap", "vehi", "bipd", "bloc", "eqip", "scen", "mach", "ctrl", "ssce", "lifi", "crea",
];

/// The name a chip shows: a tag's last path segment, a map's stem.
pub fn short_name(a: &Address) -> String {
    match a {
        Address::Map(m) => m.clone(),
        Address::Tag { key, .. } => key.path.rsplit('\\').next().unwrap_or(&key.path).to_owned(),
        Address::Raw(h) => h.chars().take(8).collect(),
        Address::Other { kind, rest } => match kind.as_str() {
            // `place:lockout/crates/7` is `crates #7`.
            "place" => {
                let mut parts = rest.rsplitn(3, '/');
                let index = parts.next().unwrap_or("");
                match parts.next() {
                    Some(list) => format!("{list} #{index}"),
                    None => rest.clone(),
                }
            }
            "cine" | "hud" | "screen" | "brush" => rest.rsplit('/').next().unwrap_or(rest).to_owned(),
            // A film or a screenshot by its file's name; the browser by its title.
            "film" | "shot" => rest.rsplit(['/', '\\']).next().unwrap_or(rest).to_owned(),
            "films" => "Films & Screenshots".to_owned(),
            _ => rest.clone(),
        },
    }
}

/// What a node is called to the user: [`short_name`], except that the
/// open level's scenario is the level, named as Here names it (the map's
/// name), so one level has one name everywhere.
pub fn display_name(a: &Address, level: Option<&str>) -> String {
    match (a, level) {
        (Address::Tag { key, .. }, Some(map)) if key.group.0 == *b"scnr" => map.to_owned(),
        _ => short_name(a),
    }
}

pub fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// A variant's letter in a list: A, B, ... Z, then AA.
pub fn variant_label(i: usize) -> String {
    let mut n = i;
    let mut s = String::new();
    loop {
        s.insert(0, (b'A' + (n % 26) as u8) as char);
        if n < 26 {
            return s;
        }
        n = n / 26 - 1;
    }
}

/// Where a link's edits land: opened from a level, that level only; opened
/// from the repository, every map that has the tag (concept decision 1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scope {
    /// The map the link was reached from.
    Level(String),
    Everywhere,
}

impl Scope {
    pub fn json(&self) -> Value {
        match self {
            Scope::Level(m) => json!({"kind": "level", "map": m}),
            Scope::Everywhere => json!({"kind": "everywhere"}),
        }
    }

    /// The scope chip's words on a tag's tab and the Bench head
    /// (docs/apps/studio/tag-editing.md, "The tag sheet").
    pub fn label(&self) -> &'static str {
        match self {
            Scope::Level(_) => "This scenario",
            Scope::Everywhere => "All scenarios",
        }
    }

    /// The scope's id in `shell.tabs`: `map` or `all`.
    pub fn id(&self) -> &'static str {
        match self {
            Scope::Level(_) => "map",
            Scope::Everywhere => "all",
        }
    }
}

/// How the next tag a tag list opens gets its tab
/// (docs/apps/studio/frame.md, "Opening tags"): a single click previews it
/// in the one preview tab, the next preview replaces; a double-click, or a
/// call that names no preview, keeps it open. `App::sync_bench` puts it
/// back to `Keep` once the frame's open has run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TabOpen {
    #[default]
    Keep,
    Preview,
}

/// One hop of the chain, with the bench's state when it was left.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub address: Address,
    /// `primary`, or `data`, `bytes`, `live`, `changes` on a tag.
    pub lens: String,
    pub selection: Option<String>,
    pub scope: Scope,
}

/// The path walked from Here outward. `cursor` is the link whose bench is
/// shown; `None` is Here alone. Links past the cursor stay for `forward`
/// until a hop drops them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Chain {
    pub links: Vec<Link>,
    pub cursor: Option<usize>,
}

impl Chain {
    pub fn current(&self) -> Option<&Link> {
        self.cursor.and_then(|i| self.links.get(i))
    }

    /// Links kept; the oldest drops past this.
    pub const CAP: usize = 12;

    /// Follow `link` from the bench in front (a click inside the bench: a
    /// reference's Open, a Links chip, a Where used row). An address
    /// already at or before the cursor moves the cursor back to it, its
    /// lens updated, and adds nothing; any other drops what lay past the
    /// cursor and adds a link, the oldest dropping past [`Self::CAP`].
    /// Returns whether the chain grew.
    pub fn hop(&mut self, link: Link) -> bool {
        if let Some(c) = self.cursor
            && let Some(i) = self.links[..=c].iter().rposition(|l| l.address == link.address)
        {
            if i != c {
                self.links.truncate(i + 1);
            }
            self.links[i] = link;
            self.cursor = Some(i);
            return false;
        }
        self.links.truncate(self.cursor.map_or(0, |i| i + 1));
        self.links.push(link);
        if self.links.len() > Self::CAP {
            self.links.remove(0);
        }
        self.cursor = Some(self.links.len() - 1);
        true
    }

    /// Open `link` fresh (the Library, Map tags, Cmd+K, Go to, a Problems
    /// row): the chain is `[link]`.
    pub fn open(&mut self, link: Link) -> bool {
        self.links = vec![link];
        self.cursor = Some(0);
        true
    }

    pub fn can_back(&self) -> bool {
        self.cursor.is_some()
    }

    pub fn can_forward(&self) -> bool {
        self.links.len() > self.cursor.map_or(0, |i| i + 1)
    }

    /// One link back, or to link `to` (`Some(None)` is Here). Nothing
    /// closes: the links stay for `forward`. `Err` says why it did not move.
    pub fn back(&mut self, to: Option<Option<usize>>) -> Result<(), String> {
        let Some(at) = self.cursor else {
            return Err("the chain is at Here: there is nothing behind it".into());
        };
        let target = match to {
            None => at.checked_sub(1),
            Some(t) => t,
        };
        if let Some(t) = target
            && t >= at
        {
            return Err(format!("link {t} is not behind link {at}"));
        }
        self.cursor = target;
        Ok(())
    }

    pub fn forward(&mut self) -> Result<(), String> {
        if !self.can_forward() {
            return Err("there is no link ahead".into());
        }
        self.cursor = Some(self.cursor.map_or(0, |i| i + 1));
        Ok(())
    }

    /// A close truncates the chain. Check the whole suffix before touching
    /// it, including a pinned link that may be further along the chain.
    pub fn close_off(&self, i: usize) -> Option<&'static str> {
        use super::shell::LinkPage;
        self.links.get(i..)?.iter().find_map(|link| LinkPage::of(&link.address)?.close_off())
    }

    /// Close link `i` and the links past it (they were hopped to from it).
    /// A cursor on or past it moves to the link before, or to Here.
    /// Refused for a missing link or a pinned page.
    pub fn close(&mut self, i: usize) -> Result<(), String> {
        if i >= self.links.len() {
            return Err(format!("there is no link {i}: the chain has {}", self.links.len()));
        }
        if let Some(why) = self.close_off(i) {
            return Err(why.to_owned());
        }
        self.links.truncate(i);
        if self.cursor.is_some_and(|c| c >= i) {
            self.cursor = i.checked_sub(1);
        }
        Ok(())
    }

    /// Forget where the editor has been: only the link in front stays.
    pub fn clear(&mut self) {
        let current = self.current().cloned();
        self.cursor = current.as_ref().map(|_| 0);
        self.links = current.into_iter().collect();
    }

    /// Go to link `i` (a click on a chain link), keeping the others.
    pub fn restore(&mut self, i: Option<usize>) {
        self.cursor = i.filter(|i| *i < self.links.len());
    }
}

/// The tag library sidebar's scope: the open level's tags, every tag
/// across the maps and packages, the changed ones or the favourites.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LibraryScope {
    /// The open level's tags.
    #[default]
    Scenario,
    /// Every tag of the library (**All tags**).
    Everything,
    /// The tags a package or an edit of the open level changes (**Changed**).
    Changed,
    /// The open level's tags the user marked (**Favourites**).
    Favourites,
}

impl LibraryScope {
    /// The id `chain.layout` answers and takes.
    pub fn id(self) -> &'static str {
        match self {
            LibraryScope::Scenario => "scenario",
            LibraryScope::Everything => "all",
            LibraryScope::Changed => "changed",
            LibraryScope::Favourites => "favourites",
        }
    }

    pub fn parse(text: &str) -> Option<LibraryScope> {
        match text.trim().to_ascii_lowercase().as_str() {
            "scenario" => Some(LibraryScope::Scenario),
            "all" | "everything" => Some(LibraryScope::Everything),
            "changed" => Some(LibraryScope::Changed),
            "favourites" => Some(LibraryScope::Favourites),
            _ => None,
        }
    }
}

/// The tag library sidebar (docs/apps/studio/frame.md, "The tag library
/// sidebar"): a fixed region at the window's left edge, from the strip down to
/// the drawer, beside the document's pages and the tag tools
/// ([`LinkPage::library_beside`](super::LinkPage::library_beside)). Wide
/// windows dock it; under [`LibraryState::NARROW`] it is a strip that opens
/// over the page. On any other page it lies over the page's left edge when it
/// is asked and takes nothing from the page.
#[derive(Clone, Debug, PartialEq)]
pub struct LibraryState {
    /// Docked open. Folded, it is a strip of [`Self::STRIP`] points.
    pub open: bool,
    /// The width a drag set, points; `None` is [`Self::WIDTH`].
    pub width: Option<f32>,
    pub scope: LibraryScope,
    /// Open over the page: in a window narrower than [`Self::NARROW`], or on
    /// a page the library does not stand beside.
    pub overlay: bool,
    /// The sidebar's search takes the keys at the next draw (Cmd+L, `shell.open {page: "tags"}`).
    pub focus: bool,
    /// The sidebar held keyboard focus on the last frame.
    pub inside: bool,
    /// The window's width as the last frame saw it, points.
    pub window: f32,
    /// Whether it shows, where the page in front has it as a pane of its
    /// own, whatever the window's width. `None` on a page that has not.
    pub pane: Option<bool>,
    /// Show or shut that pane at the next draw.
    pub ask: Option<bool>,
}

impl Default for LibraryState {
    fn default() -> Self {
        Self {
            open: true,
            width: None,
            scope: LibraryScope::default(),
            overlay: false,
            focus: false,
            inside: false,
            window: 1440.0,
            pane: None,
            ask: None,
        }
    }
}

impl LibraryState {
    /// The width it opens at, and its bounds, points.
    pub const WIDTH: f32 = 280.0;
    pub const MIN: f32 = 220.0;
    pub const MAX: f32 = 420.0;
    /// The folded strip's width: a rail's, with room for the Tags icon as
    /// a rail tab.
    pub const STRIP: f32 = 40.0;
    /// The window width under which it starts folded and opens over the page.
    pub const NARROW: f32 = 1200.0;

    /// What the session keeps: the width, whether it is docked open and the
    /// scope. The overlay and the focus ask are not kept.
    pub fn snapshot(&self) -> Value {
        json!({"open": self.open, "width": self.width, "scope": self.scope.id()})
    }

    /// The state a snapshot kept; anything else gives the default.
    pub fn restore(value: &Value) -> Self {
        Self {
            open: value["open"].as_bool().unwrap_or(true),
            width: value["width"].as_f64().map(|w| w as f32).filter(|w| w.is_finite() && *w > 0.0),
            scope: value["scope"].as_str().and_then(LibraryScope::parse).unwrap_or_default(),
            ..Self::default()
        }
    }

    /// The width it opens at: a dragged width, kept in its bounds.
    pub fn open_width(&self) -> f32 {
        self.width.unwrap_or(Self::WIDTH).clamp(Self::MIN, Self::MAX).round()
    }

    /// Set the width by hand: kept finite and in bounds.
    pub fn set_width(&mut self, points: f32) {
        if points.is_finite() && points > 0.0 {
            self.width = Some(points.clamp(Self::MIN, Self::MAX).round());
        }
    }

    /// The window is narrower than [`Self::NARROW`].
    pub fn narrow(&self) -> bool {
        self.window < Self::NARROW
    }

    /// How it shows in the window as the last frame saw it.
    pub fn mode(&self) -> LibraryMode {
        if self.overlay {
            LibraryMode::Overlay(self.open_width())
        } else if self.narrow() || !self.open {
            LibraryMode::Strip
        } else {
            LibraryMode::Docked(self.open_width())
        }
    }

    /// Whether the library's body shows: the page's own pane of it, or the
    /// sidebar's.
    pub fn showing(&self) -> bool {
        self.pane.unwrap_or(!matches!(self.mode(), LibraryMode::Strip))
    }

    fn ask_pane(&mut self, shown: bool) {
        self.ask = Some(shown);
        self.pane = self.pane.map(|_| shown);
    }

    /// Show the sidebar's body: docked in a wide window, over the page in a
    /// narrow one.
    pub fn show(&mut self) {
        self.ask_pane(true);
        if self.narrow() {
            self.overlay = true;
        } else {
            self.open = true;
        }
    }

    /// Show it over the page's left edge, whatever the window's width: a
    /// page it does not stand beside keeps the whole width
    /// (`App::show_library`).
    pub fn float(&mut self) {
        self.ask_pane(true);
        self.overlay = true;
    }

    /// [`Self::show`] on a page the library stands beside (`beside`),
    /// [`Self::float`] on any other.
    pub fn show_beside(&mut self, beside: bool) {
        if beside {
            self.show();
        } else {
            self.float();
        }
    }

    /// Fold it to the strip, or close what lies over a page. Closing an
    /// overlay leaves whether it stands open beside the page as it was.
    pub fn fold(&mut self) {
        self.ask_pane(false);
        self.focus = false;
        self.inside = false;
        if self.overlay {
            self.overlay = false;
            // It goes with the page it lies over, and shuts no other page's.
            self.ask = None;
        } else if !self.narrow() {
            self.open = false;
        }
    }
}

/// How the sidebar shows at a window width ([`LibraryState::mode`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LibraryMode {
    /// The folded strip.
    Strip,
    /// Beside the page, taking its width off the page.
    Docked(f32),
    /// Over the page's left edge, taking nothing from it.
    Overlay(f32),
}

/// The frame's state in the App.
#[derive(Default)]
pub struct Frame {
    /// Last evaluated gameplay overlay, shared by the Level view and snapshots.
    #[cfg(feature = "native")]
    gameplay: std::cell::RefCell<gameplay::LastFrame>,
    /// The tag library sidebar (`ui/frame.rs`, `sidebar`): fixed at the
    /// window's left edge, beside the document's pages and the tag tools.
    pub library: LibraryState,
    pub chain: Chain,
    pub level_tabs: std::collections::BTreeMap<String, super::level_tab::LevelTab>,
    /// The tool that was in front before Geometry came to the front: where
    /// Done and Esc go back to (`App::leave_geometry`).
    pub level_tab_before: Option<super::level_tab::LevelTab>,
    /// The node a click would open, shown as a card (Space on a chip);
    /// the chain does not move.
    pub peek: Option<Address>,
    /// The chip the mouse is over, as the last frame drew it (what Space
    /// peeks).
    pub hovered: Option<Address>,
    /// [`Self::hovered`] as the frame before this one left it, taken before
    /// the bar and the strip clear it: what an open peek checks the pointer
    /// against (`peek_stays`).
    pub hovered_before: Option<Address>,
    /// Where the pointer was when the peek opened: the card stands beside
    /// it (`peek_corner`).
    pub peek_at: Option<[f32; 2]>,
    /// What the World is asked to draw (`app::world`).
    #[cfg(feature = "native")]
    pub world: super::world::World,
    /// The panel layout: whether it is locked.
    pub panel: PanelLayout,
    /// The drawer's open tab; `None` shows only its tab row.
    pub drawer: Option<Drawer>,
    /// The link the app was last brought to (`App::sync_bench`): a tag
    /// shown in the field panel, a placement selected.
    pub synced: Option<Address>,
    /// The level's selection as `sync_bench` last saw it.
    pub selection_seen: Option<(scenario_edit::BlockKind, usize)>,
    /// The front document as `sync_bench` last saw it.
    pub front_seen: Option<super::Doc>,
    /// The open level as `sync_bench` last saw it: a level newly open
    /// starts the chain at its scenario.
    pub level_seen: Option<String>,
    /// The World has been framed on the open level's content (its
    /// placements or structure, which load after the level opens).
    pub level_framed: bool,
    /// The camera the last framing set and the picture's aspect it fitted,
    /// kept while the user has not moved the camera: the structure loads
    /// after the placements, and a resize changes the aspect, so either
    /// fits again (docs/apps/studio/frame-world.md, "One World").
    pub level_fit: Option<(scenario_edit::geometry::Camera, f32, bool)>,
    /// The World picture's aspect as the last frame drew it.
    pub picture_aspect: Option<f32>,
    /// The World's viewport or its Outliner had the keys at the last
    /// frame (`ui.rs` `shortcuts` sets it from the keys' context): the
    /// keys' and the Edit menu's placement edits need it
    /// (`App::placement_edit_refusal`).
    pub placement_keys: bool,
    /// The open level whose scenario the chain has started at.
    pub level_started: Option<String>,
    /// The picked block-out brush as `sync_bench` last saw it.
    pub blockout_seen: Option<String>,
    /// The Map tags list's filters (`app::map_tags`).
    pub map_tags: super::map_tags::MapTags,
    /// The tab the next tag opened from a tag list gets.
    pub tab_open: TabOpen,
    /// The tag head's **World beside** switch (`ui/frame.rs`
    /// `parks_home`): unset or on keeps the World beside a tag; off parks it.
    pub world_beside: Option<bool>,
    /// The widths the user dragged (the Map home's tool panel, the tag
    /// sheet's Links), kept by the session.
    pub widths: Widths,
    /// The panes beside a tag (its preview, its changes, its links and its
    /// history) are put away (`screens::tag`): the user's, saved in the
    /// layout's file ([`Frame::ini`]), not per tag.
    pub aside_folded: bool,
    /// How the Tag Explorer arranges and narrows its tags (`ui/library.rs`).
    pub tags_home: TagsHome,
    /// The command pane's Clear tag filters asked the Tags home to show
    /// everything: its next draw clears the search, type, origin and map
    /// filters (and the Art bible mode) once.
    pub tags_show_all: bool,
    /// The Start Page asks for the disc next, to read its tags
    /// (`ui::screens::start`, which takes it once).
    pub home_extract: bool,
    /// The Start Page asks for the disc now, so a disc or a folder of maps
    /// dropped on the window is its answer ([`super::App::take_file`]).
    pub disc_asked: bool,
    /// The answer dropped on it, until it is read.
    pub disc_dropped: Option<std::path::PathBuf>,
    /// The user's: ick opens on the last level, not on the Start Page
    /// ([`super::App::open_last_session`]).
    pub start_hidden: bool,
    /// What fills the Tags home beside the tree (`app::tags_side`).
    pub side: super::tags_side::TagsSide,
    /// The layout of the fixed regions (the side panel's edge, whether it
    /// shows, its width), kept by the session (`app::dock`).
    #[cfg(feature = "native")]
    pub dock: super::dock::Dock,
    /// The rectangles of the panels the last frame drew, for `layout.get`.
    #[cfg(feature = "native")]
    pub dock_seen: Vec<(super::dock::Panel, super::dock::Area)>,
    /// Where the panes round the document are (`app::panes`), kept by the
    /// session.
    pub panes: super::panes::Panes,
    /// The body the last frame drew under the bar: `page:home`,
    /// `scripts`, `cinematics`, `bench` or `dock`; `None` before any frame
    /// (`shell.tabs` reports it).
    pub body_drawn: Option<&'static str>,
    /// A safe start on offer after a run that did not end
    /// (`App::begin_run`); Home shows it.
    #[cfg(feature = "native")]
    pub safe_start: Option<super::restore::SafeStart>,
    /// The last session, held at an ordinary start for Home's
    /// Continue (`App::load_session_snapshot`, `App::continue_session`).
    #[cfg(feature = "native")]
    pub held_session: Option<super::restore::HeldSession>,
}

/// The Tags home's own filters, shared by its controls and `chain.layout`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TagsHome {
    /// The levels whose tags alone are listed.
    pub maps: Vec<String>,
    /// `shared by` (every picked map holds the tag) rather than `only in`
    /// (the picked maps hold it and no other map does).
    pub shared: bool,
    /// Under their classes rather than their folders.
    pub by_type: bool,
    /// Search results as the folder tree rather than a flat list.
    pub search_tree: bool,
}

/// The dragged widths of the frame's side panels, points; `None` follows
/// the window (docs/apps/studio/frame.md, "The window").
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Widths {
    /// The Map home's tool panel, without its rail.
    pub map_panel: Option<f32>,
    /// The tool panel is folded to its rail of icons.
    pub map_panel_collapsed: bool,
    /// The tag sheet's Links panel.
    pub links: Option<f32>,
    /// How tall the pane at the foot is (Problems, Output, the Console);
    /// `None` is its usual height.
    pub drawer: Option<f32>,
}

impl Widths {
    pub fn snapshot(self) -> Value {
        json!({
            "map_panel": self.map_panel,
            "map_panel_collapsed": self.map_panel_collapsed,
            "links": self.links,
            "drawer": self.drawer,
        })
    }

    pub fn restore(value: &Value) -> Self {
        let width = |key: &str| value[key].as_f64().map(|w| w as f32).filter(|w| w.is_finite() && *w > 0.0);
        Self {
            map_panel: width("map_panel"),
            map_panel_collapsed: value["map_panel_collapsed"].as_bool().unwrap_or_default(),
            links: width("links"),
            drawer: width("drawer"),
        }
    }
}

/// The ini section the frame's own settings are saved in, after the
/// layout's (`main.rs`, `shutdown`).
const FRAME_INI_SECTION: &str = "[Studio][Frame]";

impl Frame {
    /// Its settings as an ini section: `AsideFolded=1` while the tag page's
    /// panes are put away ([`Self::aside_folded`]), `StartHidden=1` while
    /// ick opens on the last level ([`Self::start_hidden`]).
    pub fn ini(&self) -> String {
        let [aside, start] = [self.aside_folded, self.start_hidden].map(u8::from);
        format!("{FRAME_INI_SECTION}\nAsideFolded={aside}\nStartHidden={start}\n")
    }

    /// Take the settings an ini text keeps. One it does not name is off.
    pub fn read_ini(&mut self, text: &str) {
        let mut inside = false;
        (self.aside_folded, self.start_hidden) = (false, false);
        for line in text.lines().map(str::trim) {
            if line.starts_with('[') {
                inside = line == FRAME_INI_SECTION;
            } else if inside && let Some((key, value)) = line.split_once('=') {
                match key {
                    "AsideFolded" => self.aside_folded = value == "1",
                    "StartHidden" => self.start_hidden = value == "1",
                    _ => {}
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PanelLayout {
    pub browser_on_right: bool,
    pub browser_hidden: bool,
    pub editor_hidden: bool,
    pub locked: bool,
}

impl PanelLayout {
    pub fn snapshot(self) -> Value {
        json!({
            "browser_on_right": self.browser_on_right,
            "browser_hidden": self.browser_hidden,
            "editor_hidden": self.editor_hidden,
            "locked": self.locked,
        })
    }

    pub fn restore(value: &Value) -> Self {
        let browser_hidden = value["browser_hidden"].as_bool().unwrap_or_default();
        Self {
            browser_on_right: value["browser_on_right"].as_bool().unwrap_or_default(),
            browser_hidden,
            editor_hidden: !browser_hidden && value["editor_hidden"].as_bool().unwrap_or_default(),
            locked: value["locked"].as_bool().unwrap_or_default(),
        }
    }
}

/// Here's share of the window: the divider's three stops (` cycles them).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Split {
    /// Here at 75 %: placing in the level.
    #[default]
    Wide,
    Half,
    /// Here at 20 %: the bench has the room.
    Narrow,
}

impl Split {
    pub const ALL: [Split; 3] = [Split::Wide, Split::Half, Split::Narrow];

    pub fn percent(self) -> u32 {
        match self {
            Split::Wide => 75,
            Split::Half => 50,
            Split::Narrow => 20,
        }
    }

    pub fn from_percent(p: u64) -> Option<Split> {
        Self::ALL.into_iter().find(|s| u64::from(s.percent()) == p)
    }

    /// The next stop, as ` steps: 75, 50, 20, 75.
    pub fn next(self) -> Split {
        match self {
            Split::Wide => Split::Half,
            Split::Half => Split::Narrow,
            Split::Narrow => Split::Wide,
        }
    }

    /// The stop nearest a share of the width (a drag of the divider).
    pub fn nearest(share: f32) -> Split {
        Self::ALL
            .into_iter()
            .min_by(|a, b| {
                let d = |s: Split| (s.percent() as f32 / 100.0 - share).abs();
                d(*a).total_cmp(&d(*b))
            })
            .unwrap_or_default()
    }
}

/// One of the window's own panes, at the foot of every page
/// (docs/apps/studio/frame.md, "Docking"): what ick says and what it is
/// doing. `Frame::drawer` is the one that is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drawer {
    Console,
    Problems,
    /// Studio tasks and their saved output.
    Jobs,
    Patches,
    /// The work agents left for the owner's verdict (`ui/review.rs`).
    Review,
}

impl Drawer {
    pub const ALL: [Drawer; 5] = [Drawer::Console, Drawer::Problems, Drawer::Jobs, Drawer::Patches, Drawer::Review];

    pub fn id(self) -> &'static str {
        match self {
            Drawer::Console => "console",
            Drawer::Problems => "problems",
            Drawer::Jobs => "jobs",
            Drawer::Patches => "patches",
            Drawer::Review => "review",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Drawer::Console => "Console",
            Drawer::Problems => "Problems",
            Drawer::Jobs => "Output",
            Drawer::Patches => "Changes",
            Drawer::Review => "Review",
        }
    }

    pub fn parse(id: &str) -> Option<Drawer> {
        Self::ALL.into_iter().find(|d| d.id() == id)
    }
}

/// The default scope of a hop: an explicit ask wins, then the scope the
/// bench in front already has (a texture reached from a rifle clicked on a
/// level stays that level's), then the open level when the hop starts at
/// Here, else everywhere.
pub fn scope_for(chain: &Chain, level: Option<&str>, ask: Option<&str>) -> Scope {
    let from_level = || level.map_or(Scope::Everywhere, |m| Scope::Level(m.to_owned()));
    match ask {
        Some("repository") => Scope::Everywhere,
        Some("level") => from_level(),
        _ => match chain.current() {
            Some(l) => l.scope.clone(),
            None => from_level(),
        },
    }
}

/// The chip of a node: type, destination, reach, origin, who changes it.
pub fn chip(a: &Address, ix: Option<&Index>) -> Value {
    chip_with(a, ix, Vec::new())
}

/// [`chip`] with the packages that change the node, each with the maps its
/// patches reach (`br-tuning (lockout)`).
pub fn chip_with(a: &Address, ix: Option<&Index>, changed_by: Vec<String>) -> Value {
    let t = NodeType::of(a);
    let name = short_name(a);
    let reach = ix.and_then(|ix| ix.reach(a).map(|m| (m.len(), ix.maps.len())));
    let reach_text = match (reach, ix) {
        _ if is_level_local(a) => "this level".to_owned(),
        _ if is_live(a) => "live".to_owned(),
        _ if is_host_content(a) => "in its package".to_owned(),
        (Some(_), _) if matches!(a, Address::Map(_)) => "this level".to_owned(),
        (Some((n, _)), _) => plural(n, "map", "maps"),
        (None, Some(_)) => "not in the tree".to_owned(),
        (None, None) => "reach not read yet".to_owned(),
    };
    let origin = origin(a, ix);
    let changed = if changed_by.is_empty() { "none".to_owned() } else { changed_by.join(", ") };
    let text = format!(
        "[{}] {name} > {}  {reach_text}  {origin}  changed by: {changed}",
        t.mark, t.destination
    );
    json!({
        "address": a.to_string(),
        "mark": t.mark.to_string(),
        "type": t.name,
        "name": name,
        "destination": t.destination,
        "reach": reach.map(|(n, total)| json!({"maps": n, "total": total})),
        "reach_text": reach_text,
        "origin": origin,
        "changed_by": changed_by,
        "text": text,
    })
}

/// A placement or a cutscene: in the level it names, not in the Index.
fn is_level_local(a: &Address) -> bool {
    matches!(a, Address::Other { kind, .. } if kind == "place" || kind == "cine" || kind == "brush" || kind == "plan")
}

/// A HUD or a screen of a package's own source (`hud:<package>/<name>`,
/// `screen:<package>/<name>`): the package holds it, the Index does not.
fn is_host_content(a: &Address) -> bool {
    matches!(a, Address::Other { kind, .. } if kind == "hud" || kind == "screen")
}

/// A live object of the running game.
fn is_live(a: &Address) -> bool {
    matches!(a, Address::Other { kind, .. } if kind == "game")
}

/// `disc` for a node only the disc's maps hold, `map pack` for the Map
/// Pack's, both when mixed, `unknown` when the Index cannot say.
fn origin(a: &Address, ix: Option<&Index>) -> String {
    if is_level_local(a) {
        return "level".into();
    }
    if is_live(a) {
        return "game".into();
    }
    if is_host_content(a) {
        return "package".into();
    }
    let Some(ix) = ix else { return "unknown".into() };
    let Some(maps) = ix.reach(a) else { return "unknown".into() };
    let (mut disc, mut pack) = (false, false);
    for m in &maps {
        match ix.maps.get(m).map(|e| e.set.as_str()) {
            Some("mappack") => pack = true,
            Some(_) => disc = true,
            None => {}
        }
    }
    match (disc, pack) {
        (true, true) => "disc, map pack",
        (false, true) => "map pack",
        (true, false) => "disc",
        (false, false) => "unknown",
    }
    .into()
}

/// One patch of a tag as the strip and the chip say it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PatchBrief {
    pub id: String,
    /// `set`, `block`, `raw`, `new` or `take`.
    pub op: &'static str,
    /// The patch's `maps`, in words.
    pub maps: String,
    pub on: bool,
    /// `live` or `reload`.
    pub effect: &'static str,
    /// The count line: `21 of 23, skipped 05a, 05b: was 6.0`.
    pub summary: String,
}

/// The patches the write target holds for a tag.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Edited {
    pub patches: Vec<PatchBrief>,
}

impl Edited {
    /// The chip's `changed by`: the package with the maps its patches reach.
    pub fn changed_by(&self, package: &str) -> Vec<String> {
        let mut maps: Vec<&str> = Vec::new();
        for p in self.patches.iter().filter(|p| p.on) {
            if !maps.contains(&p.maps.as_str()) {
                maps.push(&p.maps);
            }
        }
        if maps.is_empty() {
            return Vec::new();
        }
        vec![format!("{package} ({})", maps.join("; "))]
    }
}

/// The edit strip of a tag: the package written, the maps it applies to, and
/// the count, computed before anything is written. `None` for a node that is
/// no tag.
pub fn edit_strip(
    a: &Address,
    ix: Option<&Index>,
    scope: &Scope,
    package: Option<&str>,
) -> Option<Value> {
    edit_strip_with(a, ix, scope, package, &Edited::default())
}

/// [`edit_strip`] once the tag has patches in the write target: the second
/// line reads `Edited in`, with the maps of the patches and what they do.
pub fn edit_strip_with(
    a: &Address,
    ix: Option<&Index>,
    scope: &Scope,
    package: Option<&str>,
    edited: &Edited,
) -> Option<Value> {
    let Address::Tag { key, .. } = a else { return None };
    let total = ix
        .and_then(|ix| ix.reach(&Address::tag(key)))
        .map(|m| m.len());
    // No package chosen: edits go to the local `scratch` package, never refused.
    let package = package.unwrap_or("scratch");
    let (maps, applies, level_scoped) = match scope {
        Scope::Level(m) => (format!("This level: {m}"), Some(1usize), true),
        Scope::Everywhere => ("Every map that has it".to_owned(), total, false),
    };
    let words = if level_scoped { "this level only" } else { "every map that uses it" };
    let mut text = match (applies, total) {
        (Some(n), Some(t)) => format!("Edits go to {package} \u{b7} {words} \u{b7} {n} of {t} maps"),
        _ => format!("Edits go to {package} \u{b7} {words}"),
    };
    let live = edited.patches.iter().filter(|p| p.on && p.effect == "live").count();
    let reload = edited.patches.iter().filter(|p| p.on && p.effect == "reload").count();
    if let Some(first) = edited.patches.iter().find(|p| p.on) {
        text = format!(
            "Edited in {package} \u{b7} {} \u{b7} {}\n{} \u{b7} {live} live, {reload} needs reload",
            first.maps,
            first.summary,
            plural(edited.patches.len(), "change", "changes"),
        );
    }
    let rows: Vec<Value> = edited
        .patches
        .iter()
        .map(|p| {
            json!({
                "id": p.id, "op": p.op, "maps": p.maps, "on": p.on,
                "effect": p.effect, "summary": p.summary,
            })
        })
        .collect();
    Some(json!({
        "package": package,
        "maps": maps,
        "scope": scope.json(),
        "level_scoped": level_scoped,
        "applies": applies,
        "of": total,
        "edited": rows,
        "live": live,
        "reload": reload,
        "text": text,
    }))
}

/// `node.peek`: what a click would open, read without moving the chain.
pub fn peek(
    a: &Address,
    ix: Option<&Index>,
    scope: &Scope,
    package: Option<&str>,
    level: Option<&str>,
) -> Value {
    peek_with(a, ix, scope, package, level, &Edited::default())
}

/// [`peek`] with the patches the write target holds for the node.
pub fn peek_with(
    a: &Address,
    ix: Option<&Index>,
    scope: &Scope,
    package: Option<&str>,
    level: Option<&str>,
    edited: &Edited,
) -> Value {
    let t = NodeType::of(a);
    let c = chip_with(a, ix, edited.changed_by(package.unwrap_or("scratch")));
    let group = match a {
        Address::Tag { key, .. } => Some(fourcc_text(key.group)),
        _ => None,
    };
    let variants = match (a, ix) {
        (Address::Tag { key, .. }, Some(ix)) => Some(ix.variants(key).len()),
        _ => None,
    };
    let in_text = match &c["reach"] {
        Value::Object(r) => {
            let mut s = plural(r["maps"].as_u64().unwrap_or(0) as usize, "map", "maps");
            if let Some(v) = variants.filter(|v| *v > 1) {
                s.push_str(&format!(", {}", plural(v, "variant", "variants")));
            }
            s
        }
        _ => c["reach_text"].as_str().unwrap_or("").to_owned(),
    };
    // Here: whether the open level holds the node.
    let here = level.map(|m| {
        let holds = ix.map(|ix| match a {
            Address::Tag { key, part, .. } => ix.exists(&Address::Tag {
                key: key.clone(),
                map: Some(m.to_owned()),
                part: part.clone(),
            }),
            Address::Map(x) => x == m,
            _ => false,
        });
        json!({"map": m, "holds": holds})
    });
    let mut actions = vec!["open", "pin", "where_used"];
    if group.as_deref().is_some_and(|g| PLACEABLE.contains(&g)) {
        actions.push("place");
    }
    let strip = edit_strip_with(a, ix, scope, package, edited);
    let edit = strip.as_ref().map(|s| {
        let p = s["package"].as_str().unwrap_or("");
        match scope {
            Scope::Level(m) => format!("{p}, {m} only"),
            Scope::Everywhere => format!("{p}, every map that has it"),
        }
    });
    json!({
        "address": a.to_string(),
        "mark": t.mark.to_string(),
        "type": t.name.to_uppercase(),
        "name": c["name"],
        "path": match a { Address::Tag { key, .. } => json!(key.path), _ => Value::Null },
        "group": group,
        "opens_in": t.destination,
        "in": in_text,
        "here": here,
        "origin": c["origin"],
        "changed_by": c["changed_by"],
        "edit": edit,
        "edit_strip": strip,
        "chip": c,
        "actions": actions,
        // The UI draws a bitmap's thumbnail from the bitmap's own render.
        "thumb": t.mark == 'B',
    })
}

/// The peek's head: the name, then its type in words (`all · Tag data`).
/// The card draws the type's glyph before it.
pub fn peek_title(p: &Value) -> String {
    let s = |k: &str| p[k].as_str().unwrap_or("").to_owned();
    let ty = s("type");
    let mut words = ty.to_lowercase();
    if let Some(first) = words.get(..1) {
        words = format!("{}{}", first.to_uppercase(), &words[1..]);
    }
    format!("{} \u{b7} {words}", s("name"))
}

/// The peek's facts as (label, value) rows: where it opens, what reaches
/// it, whether the level holds it, what changed it and where an edit goes.
/// The card draws them as two columns.
pub fn peek_rows(p: &Value) -> Vec<(&'static str, String)> {
    let s = |k: &str| p[k].as_str().unwrap_or("").to_owned();
    let mut rows = vec![("Opens in", s("opens_in"))];
    // Where it is, in words a user reads: no row while the library is not
    // read yet, and a node no map holds says so.
    match s("in").as_str() {
        "" | "reach not read yet" => {}
        "not in the tree" => rows.push(("In", "no map of the library".to_owned())),
        place => rows.push(("In", place.to_owned())),
    }
    if let Some(h) = p["here"].as_object() {
        let holds = match h["holds"].as_bool() {
            Some(true) => "holds it",
            Some(false) => "does not hold it",
            None => "not read yet",
        };
        rows.push(("Here", format!("{}: {holds}", h["map"].as_str().unwrap_or(""))));
    }
    let changed = p["changed_by"].as_array().map_or(Vec::new(), |a| {
        a.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect()
    });
    rows.push(("Changed by", if changed.is_empty() { "nothing".to_owned() } else { changed.join(", ") }));
    if let Some(e) = p["edit"].as_str() {
        rows.push(("An edit goes to", e.to_owned()));
    }
    rows
}

/// The peek as one block of text (a chain link's tooltip): the title, the
/// path, then a `label: value` line a row.
pub fn peek_text(p: &Value) -> String {
    let mut lines = vec![peek_title(p)];
    if let Some(path) = p["path"].as_str() {
        lines.push(path.to_owned());
    }
    lines.extend(peek_rows(p).into_iter().map(|(label, value)| format!("{label}: {value}")));
    lines.join("\n")
}

/// Whether an open peek stays: any click closes it, and so does the
/// pointer on another row or chip than the one peeked (`hovered`, as the
/// last frame drew it). The pointer off every row keeps it.
pub fn peek_stays(peek: &Address, hovered: Option<&Address>, clicked: bool) -> bool {
    !clicked && hovered.is_none_or(|h| h == peek)
}

/// Space where the page under the pointer has no claim on it: the peek
/// card of the chip or row hovered (`hovered`), else of the chain's place
/// (`current`), opening beside `at`. Space again closes it.
pub fn peek_toggle(frame: &mut Frame, hovered: Option<Address>, current: Option<Address>, at: [f32; 2]) {
    frame.peek = match &frame.peek {
        Some(_) => None,
        None => hovered.or(current),
    };
    // The card opens where Space was pressed (`chain_row::peek_card`).
    frame.peek_at = frame.peek.as_ref().map(|_| at);
}

/// Which way the peek card opens from the point it stands at (`at`, the
/// pointer when Space was pressed) inside the area `pos`, `size`: to the
/// left of it in the right half, above it in the bottom half, so the card
/// stays on screen. `(left, above)`.
pub fn peek_corner(at: [f32; 2], pos: [f32; 2], size: [f32; 2]) -> (bool, bool) {
    (at[0] > pos[0] + size[0] * 0.5, at[1] > pos[1] + size[1] * 0.5)
}

#[cfg(test)]
impl super::App {
    /// A level shown as Here, without loading a map.
    pub(crate) fn show_level_for_test(&mut self, map: &str) {
        self.loaded = Some(map.to_owned());
    }
}

#[cfg(feature = "native")]
mod gameplay;
#[cfg(feature = "native")]
pub mod sync;

#[cfg(test)]
mod tests;
