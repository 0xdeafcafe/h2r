//! The HUD editor's working state: one map open, its HUDs listed, the HUDs
//! edited so far, undo and redo, and the save as a patched `.map`.
//!
//! An edit changes a widget's bytes in memory; the save streams the source
//! map through `map::writer::MapEditor` with one patch per run of changed
//! bytes at the widget's metadata address, so the output is the source
//! byte for byte except for the edited fields (and the header checksum,
//! which the writer repairs).

use std::collections::BTreeMap;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use hostfs::PathExt;
use map::{Map, TagId};
use scenario_edit::MapSource;
use scenario_edit::save::MapReader;
use tags::localization::{Language, Localization};
use tags::say::Say;

use crate::layout::{Field, Mode, offset_keys};
use crate::model::{self, Hud, HudEntry, Value, Widget, WidgetKey, WidgetKind};
use crate::render::{self, Answers, Art, Fonts, Picture};
use crate::state::HudState;

/// One undo step: a widget's bytes before and after.
#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    pub hud: TagId,
    pub key: WidgetKey,
    pub label: String,
    pub before: Vec<u8>,
    pub after: Vec<u8>,
    /// What the step changed (widget and field): a step asked to merge
    /// joins the last one when this matches (a drag, typing in a field).
    merge: String,
    serial: u64,
}

pub struct HudSession {
    pub source: MapSource,
    /// The map's name, for titles.
    pub name: String,
    map: Map<MapReader>,
    pub huds: Vec<HudEntry>,
    /// HUDs read so far, edited or not, by datum.
    open: BTreeMap<u32, Hud>,
    /// The low thresholds of each warning they have, by HUD.
    lows: BTreeMap<u32, Vec<(WidgetKey, [i16; 4])>>,
    /// The HUD shown and edited.
    pub current: Option<TagId>,
    /// HUDs drawn with it (a weapon held, a vehicle seat), read-only.
    pub with: Vec<TagId>,
    art: Art,
    fonts: Option<Fonts>,
    undo: Vec<Edit>,
    redo: Vec<Edit>,
    serial: u64,
    /// The serial of the top undo step at the last save (0: none).
    saved: u64,
    /// The widgets the last save kept with changes, as it kept them, by HUD.
    kept: BTreeMap<u32, Vec<(WidgetKey, Vec<u8>)>>,
    pub saved_path: Option<PathBuf>,
    /// The strings of the document last taken ([`HudSession::adopt`]) that
    /// the map has none of, by string ID.
    strings: BTreeMap<u32, String>,
    /// Which words its texts are drawn with, and the map's tables of them,
    /// read when they are first drawn.
    say: Say,
    tables: Option<Localization>,
    /// Words typed over those of the tables, by string and language.
    typed: Typed,
}

/// The words of strings in each language, in the order of `Language::ALL`.
pub type Typed = BTreeMap<u32, [Option<String>; 9]>;

/// The texts of strings the map does not have, over what it does.
struct Added<'a> {
    strings: &'a BTreeMap<u32, String>,
    st: &'a HudState,
    said: BTreeMap<u32, String>,
    weapons: Vec<bool>,
}

/// Whether the game puts a value where the string `name` stands.
fn is_value(name: &str) -> bool {
    name.is_empty() || name.starts_with("hud_input") || name.starts_with("scoreboard_")
}

impl Answers for Added<'_> {
    fn weapon(&self, hud: usize) -> bool {
        self.weapons[hud]
    }

    fn text(&self, _hud: usize, w: &Widget) -> Option<String> {
        // A number and the player's name are not its string's.
        if w.flags() & 9 == 0
            && let Some(words) = self.said.get(&w.string())
        {
            return Some(words.clone());
        }
        let name = self.strings.get(&w.string())?;
        Some(render::widget_text(w, Some(name), self.st))
    }
}

impl HudSession {
    /// Opens the map `source` (named `name`) and lists its HUDs.
    pub fn open(source: MapSource, name: &str) -> Result<Self> {
        let fonts = Fonts::find(&source.path, source.region.is_some()).or_else(|| {
            let shared = source.shared.as_ref()?;
            if shared.fs_is_dir() {
                // Fonts::find reads the sibling fonts/ folder; the shared map
                // itself need not be opened a second time for that lookup.
                Fonts::find(&shared.join("shared.map"), false)
            } else {
                Fonts::find(shared, true)
            }
        });
        Self::open_with(source, name, fonts)
    }

    /// [`HudSession::open`] with the fonts of its texts.
    pub fn open_with(source: MapSource, name: &str, fonts: Option<Fonts>) -> Result<Self> {
        let mut map = source.open().with_context(|| format!("open {name}"))?;
        let huds = model::list(&mut map)?;
        let files = scenario_edit::scene::resource_files(&source);
        Ok(HudSession {
            name: name.to_owned(),
            map,
            huds,
            open: BTreeMap::new(),
            lows: BTreeMap::new(),
            current: None,
            with: Vec::new(),
            art: Art::new(files),
            fonts,
            undo: Vec::new(),
            redo: Vec::new(),
            serial: 0,
            saved: 0,
            kept: BTreeMap::new(),
            saved_path: None,
            strings: BTreeMap::new(),
            say: Say::default(),
            tables: None,
            typed: Typed::new(),
            source,
        })
    }

    pub fn say(&self) -> Say {
        self.say
    }

    /// Draw its texts with other words from now on. Whether that changed
    /// anything.
    pub fn set_say(&mut self, say: Say) -> bool {
        std::mem::replace(&mut self.say, say) != say
    }

    /// The words of string `id` in each language, in the order of
    /// `Language::ALL`, as the map's tables have them.
    pub fn words(&mut self, id: u32) -> [Option<String>; 9] {
        if self.tables.is_none() {
            self.tables = Localization::read(&mut self.map).ok();
        }
        let typed = |l: Language| self.typed.get(&id)?[l as usize].clone();
        Language::ALL.map(|l| typed(l).or_else(|| self.tables.as_ref()?.first_text(tags::StringId(id), l)))
    }

    /// Its words as the map's tables have them, whatever is typed over them.
    pub fn own_words(&mut self, id: u32) -> [Option<String>; 9] {
        let typed = std::mem::take(&mut self.typed);
        let words = self.words(id);
        self.typed = typed;
        words
    }

    /// Draw `typed` in place of what the tables have. Whether that changed
    /// anything.
    pub fn set_typed(&mut self, typed: Typed) -> bool {
        let changed = self.typed != typed;
        self.typed = typed;
        changed
    }

    pub fn fonts_found(&self) -> bool {
        self.fonts.is_some()
    }

    /// Lets go of what a read made that lacked bytes of the disc: the
    /// pictures drawn with, and HUD `id`.
    pub fn forget_read(&mut self, id: Option<TagId>) {
        self.art.forget();
        self.tables = None;
        let Some(id) = id else { return };
        self.open.remove(&id.0);
        self.with.retain(|with| *with != id);
        if self.current == Some(id) {
            self.current = None;
        }
    }

    fn load(&mut self, id: TagId) -> Result<()> {
        if !self.open.contains_key(&id.0) {
            let hud = model::read(&mut self.map, id)?;
            let mut lows = Vec::new();
            for w in hud.widgets.iter().filter(|w| w.inputs()[0] == tags::weapon_hud::WARNING) {
                // One whose thresholds do not read is hidden, as it is drawn.
                if let Ok(low) = crate::effects::warning_lows(&mut self.map, w) {
                    lows.push((w.key, low));
                }
            }
            self.lows.insert(id.0, lows);
            self.open.insert(id.0, hud);
        }
        Ok(())
    }

    /// Shows and edits HUD `id`.
    pub fn select(&mut self, id: TagId) -> Result<()> {
        self.load(id)?;
        self.current = Some(id);
        self.with.retain(|w| *w != id);
        Ok(())
    }

    /// Draws HUD `id` with the current one (or stops), read-only.
    pub fn set_with(&mut self, id: TagId, on: bool) -> Result<()> {
        self.with.retain(|w| *w != id);
        if on && Some(id) != self.current {
            self.load(id)?;
            self.with.push(id);
        }
        Ok(())
    }

    /// Whether `widget` of HUD `hud` is shown at `st`, as the preview draws
    /// it: its show and hide conditions, and what a warning waits for.
    pub fn shows(&self, hud: TagId, widget: &Widget, st: &HudState) -> bool {
        if !st.gate {
            return true;
        }
        if !crate::state::shown(widget.state(), st.masks()) {
            return false;
        }
        let [input, kind, ..] = widget.inputs();
        if input != tags::weapon_hud::WARNING {
            return true;
        }
        self.lows.get(&hud.0).and_then(|lows| lows.iter().find(|(key, _)| *key == widget.key)).is_some_and(|(_, low)| st.warns(kind, *low))
    }

    pub fn hud(&self) -> Option<&Hud> {
        self.open.get(&self.current?.0)
    }
    pub fn hud_by(&self, id: TagId) -> Option<&Hud> {
        self.open.get(&id.0)
    }
    pub fn entry(&self, id: TagId) -> Option<&HudEntry> {
        self.huds.iter().find(|e| e.id == id)
    }

    /// Any HUD has edits not saved.
    pub fn is_dirty(&self) -> bool {
        self.undo.last().map_or(0, |e| e.serial) != self.saved
    }
    /// The edits as they are have been kept: none is unsaved until the
    /// next one. Undo still takes them back.
    pub fn mark_saved(&mut self) {
        self.saved = self.undo.last().map_or(0, |e| e.serial);
        self.kept = self.open.values().filter(|hud| hud.is_dirty()).map(|hud| {
            (hud.id.0, hud.widgets.iter().filter(|w| w.is_dirty()).map(|w| (w.key, w.bytes.clone())).collect())
        }).collect();
    }
    /// `widget` of `hud` is not as the last save, or the map, has it.
    pub fn is_unsaved(&self, hud: TagId, widget: &Widget) -> bool {
        let kept = self.kept.get(&hud.0).and_then(|kept| kept.iter().find(|(key, _)| *key == widget.key));
        widget.bytes != *kept.map_or(&widget.original, |(_, bytes)| bytes)
    }
    /// The HUDs whose widgets differ from the map.
    pub fn edited(&self) -> Vec<TagId> {
        self.open.values().filter(|h| h.is_dirty()).map(|h| h.id).collect()
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    /// The label of each step [`Self::undo`] (`undo`), or [`Self::redo`],
    /// takes, the next one first.
    pub fn labels(&self, undo: bool) -> impl Iterator<Item = &str> {
        let stack = if undo { &self.undo } else { &self.redo };
        stack.iter().rev().map(|e| e.label.as_str())
    }
    pub fn history(&self) -> impl Iterator<Item = &Edit> {
        self.undo.iter()
    }

    /// Sets widget `key`'s field `field` of the current HUD to `v`. With
    /// `merge` the step joins the previous one when that had the same
    /// merge key (one undo for a whole drag).
    pub fn set(&mut self, key: WidgetKey, field: &str, v: Value, merge: bool) -> Result<()> {
        let f = *key
            .kind
            .fields()
            .iter()
            .find(|f| f.key == field)
            .with_context(|| format!("no field {field}"))?;
        let bytes = Widget::encode(&f, v).with_context(|| format!("{field}: {v:?} does not fit"))?;
        self.change(key, &label(&f, v), format!("{key:?}:{field}"), merge, |w| {
            w.bytes[Widget::value_range(&f)].copy_from_slice(&bytes);
        })
    }

    /// Moves widget `key` to `offset` in screen mode `mode` (a drag: with
    /// `merge` the moves of one drag are one undo step).
    pub fn move_to(&mut self, key: WidgetKey, mode: Mode, offset: (i16, i16), merge: bool) -> Result<()> {
        let (x, y) = offset_keys(mode);
        self.change(
            key,
            &format!("move to ({}, {}) {}", offset.0, offset.1, mode.label()),
            format!("{key:?}:move:{x}{y}"),
            merge,
            |w| w.set_offset(mode, offset),
        )
    }

    /// Writes `bytes` at metadata `address` inside one widget of the
    /// current HUD: the entry point for a generic field panel, which knows
    /// addresses, not field keys. `merge` (the panel's merge key) joins
    /// the step to the last one with the same key. Bytes outside one
    /// widget's record (a nested block's elements) are refused: they are
    /// the Tags tool's.
    pub fn write(&mut self, address: u32, bytes: &[u8], label: &str, merge: Option<u64>) -> Result<WidgetKey> {
        let hud = self.hud().context("no HUD open")?;
        let end = address
            .checked_add(u32::try_from(bytes.len())?)
            .context("write past the address space")?;
        let w = hud
            .widgets
            .iter()
            .find(|w| w.address <= address && end <= w.address + w.bytes.len() as u32)
            .with_context(|| {
                format!("{address:#x} is not inside one widget of {}: edit it in the Tags tool", hud.name)
            })?;
        let key = w.key;
        let at = (address - w.address) as usize;
        let merge_key = format!("{key:?}:bytes:{}", merge.unwrap_or(u64::from(address)));
        self.change(key, &format!("set {label}"), merge_key, merge.is_some(), |w| {
            w.bytes[at..at + bytes.len()].copy_from_slice(bytes);
        })?;
        Ok(key)
    }

    /// Every widget of every HUD read so far, with its metadata address
    /// and its bytes edits applied (for a view of the map's bytes, such as
    /// the field panel's document, to mirror).
    pub fn widget_bytes(&self) -> impl Iterator<Item = (u32, &[u8])> {
        self.open
            .values()
            .flat_map(|h| h.widgets.iter().map(|w| (w.address, w.bytes.as_slice())))
    }

    /// The open map, to read more of it (the field panel's document).
    pub fn map_mut(&mut self) -> &mut Map<MapReader> {
        &mut self.map
    }

    fn change(
        &mut self,
        key: WidgetKey,
        what: &str,
        merge_key: String,
        merge: bool,
        f: impl FnOnce(&mut Widget),
    ) -> Result<()> {
        let hud_id = self.current.context("no HUD open")?;
        let hud = self.open.get_mut(&hud_id.0).context("no HUD open")?;
        let w = hud.widget_mut(key).with_context(|| format!("no widget {key:?}"))?;
        let before = w.bytes.clone();
        f(w);
        if w.bytes == before {
            return Ok(());
        }
        let after = w.bytes.clone();
        let label = format!("{}: {what}", w.name);
        self.redo.clear();
        if merge
            && let Some(last) = self.undo.last_mut()
            && last.merge == merge_key
            && last.hud == hud_id
            && last.serial != self.saved
        {
            last.after = after;
            last.label = label;
            return Ok(());
        }
        self.serial += 1;
        self.undo.push(Edit {
            hud: hud_id,
            key,
            label,
            before,
            after,
            merge: merge_key,
            serial: self.serial,
        });
        Ok(())
    }

    fn apply(&mut self, e: &Edit, bytes: &[u8]) {
        if let Some(w) = self.open.get_mut(&e.hud.0).and_then(|h| h.widget_mut(e.key)) {
            w.bytes = bytes.to_vec();
        }
        self.current = Some(e.hud);
    }

    /// Undoes the last step; its label.
    pub fn undo(&mut self) -> Option<String> {
        let e = self.undo.pop()?;
        self.apply(&e, &e.before.clone());
        let l = e.label.clone();
        self.redo.push(e);
        Some(l)
    }
    pub fn redo(&mut self) -> Option<String> {
        let e = self.redo.pop()?;
        self.apply(&e, &e.after.clone());
        let l = e.label.clone();
        self.undo.push(e);
        Some(l)
    }

    /// Shows HUD `id` as an open document has it, `widgets` with their
    /// bytes and addresses there: the document keeps the edits and their
    /// history, so nothing of it is unsaved here. `strings` are the ones
    /// the document added.
    pub fn adopt(&mut self, id: TagId, mut widgets: Vec<Widget>, strings: BTreeMap<u32, String>) -> Result<()> {
        self.load(id)?;
        self.undo.retain(|e| e.hud != id);
        self.redo.retain(|e| e.hud != id);
        self.kept.remove(&id.0);
        for w in &mut widgets {
            w.original.clone_from(&w.bytes);
        }
        if let Some(hud) = self.open.get_mut(&id.0) {
            hud.widgets = widgets;
        }
        self.strings = strings;
        Ok(())
    }

    /// Draws the current HUD (and those drawn with it) at `st`.
    pub fn draw(&mut self, st: &HudState) -> Option<Picture> {
        self.draw_of(st, None, None)
    }

    /// Blend the current HUD and its companions straight onto a clean game
    /// frame fitted to this player's cell. All hit boxes, checks and edits
    /// remain in the plain drawing's 640 by 480 space.
    pub fn draw_on(
        &mut self,
        st: &HudState,
        canvas: render::Canvas,
        window: crate::shapes::Window,
        pinned: bool,
    ) -> Option<render::Canvas> {
        self.draw_against(st, canvas, window, pinned, false)
    }

    /// Blend the unedited HUD onto the same backdrop as the current HUD.
    pub fn draw_before_on(
        &mut self,
        st: &HudState,
        canvas: render::Canvas,
        window: crate::shapes::Window,
        pinned: bool,
    ) -> Option<render::Canvas> {
        self.draw_against(st, canvas, window, pinned, true)
    }

    fn draw_against(
        &mut self,
        st: &HudState,
        canvas: render::Canvas,
        window: crate::shapes::Window,
        pinned: bool,
        before: bool,
    ) -> Option<render::Canvas> {
        let (_, size) = crate::shapes::cells(&[window], &[st.mode]);
        let [w, h] = size.map(|n| n as usize);
        if size != [canvas.width, canvas.height] || w.checked_mul(h)?.checked_mul(4)? != canvas.rgba.len() {
            return None;
        }
        let backdrop = Some(render::Backdrop { canvas, window, pinned });
        let picture = if before { self.draw_original(st, backdrop) } else { self.draw_of(st, None, backdrop) };
        Some(picture?.canvas)
    }

    /// Draw a single player's view, returning placements in the same pixels
    /// as the canvas. Editing still uses offsets relative to the authored anchors.
    pub fn draw_window(
        &mut self,
        st: &HudState,
        window: crate::shapes::Window,
        pinned: bool,
        before: bool,
    ) -> Option<Picture> {
        if window.size[1] != render::H || !(1..=crate::shapes::MOST).contains(&window.size[0]) {
            return None;
        }
        let (_, [width, height]) = crate::shapes::cells(&[window], &[st.mode]);
        let canvas = render::Canvas::matte(width, height);
        let backdrop = Some(render::Backdrop { canvas, window, pinned });
        if before {
            self.draw_original(st, backdrop)
        } else {
            self.draw_of(st, None, backdrop)
        }
    }

    /// Draws of the current HUD the widgets `keep` keeps, and nothing with
    /// it: a layer of it.
    pub fn draw_only(&mut self, st: &HudState, keep: &dyn Fn(WidgetKey) -> bool) -> Option<Picture> {
        let mut some = self.open.get(&self.current?.0)?.clone();
        some.widgets.retain(|w| keep(w.key));
        self.draw_of(st, Some(&some), None)
    }

    fn draw_of(&mut self, st: &HudState, only: Option<&Hud>, backdrop: Option<render::Backdrop>) -> Option<Picture> {
        let id = self.current?;
        if self.tables.is_none() {
            self.tables = Localization::read(&mut self.map).ok();
        }
        let huds = match only {
            Some(hud) => vec![hud],
            None => {
                let mut huds = vec![self.open.get(&id.0)?];
                huds.extend(self.with.iter().filter_map(|w| self.open.get(&w.0)));
                huds
            }
        };
        let said = said(&self.map, &huds, self.tables.as_ref(), &self.typed, &self.strings, self.say);
        let added = Added { strings: &self.strings, st, said, weapons: self.weapons(&huds) };
        Some(render::draw_on(&mut self.map, &mut self.art, self.fonts.as_ref(), &huds, st, &added, backdrop))
    }

    /// The current HUD as the map has it, with no edit.
    pub fn before(&mut self) -> Option<Hud> {
        model::read(&mut self.map, self.current?).ok()
    }

    /// Draws [`HudSession::before`].
    pub fn draw_before(&mut self, st: &HudState) -> Option<Picture> {
        self.draw_original(st, None)
    }

    fn draw_original(&mut self, st: &HudState, backdrop: Option<render::Backdrop>) -> Option<Picture> {
        let before = self.before()?;
        if self.tables.is_none() {
            self.tables = Localization::read(&mut self.map).ok();
        }
        let mut huds = vec![&before];
        huds.extend(self.with.iter().filter_map(|w| self.open.get(&w.0)));
        let none = BTreeMap::new();
        let said = said(&self.map, &huds, self.tables.as_ref(), &Typed::new(), &none, self.say);
        let added = Added { strings: &none, st, said, weapons: self.weapons(&huds) };
        Some(render::draw_on(&mut self.map, &mut self.art, self.fonts.as_ref(), &huds, st, &added, backdrop))
    }

    fn weapons(&self, huds: &[&Hud]) -> Vec<bool> {
        huds.iter().map(|h| {
            self.entry(h.id).is_some_and(|entry| entry.owners.iter().any(|o| &o.group.0 == b"weap"))
        }).collect()
    }

    /// Tag `id`'s name.
    pub fn tag_name(&self, id: TagId) -> String {
        self.map
            .tag(id)
            .ok()
            .and_then(|t| t.name.clone())
            .unwrap_or_else(|| format!("{id}"))
    }
    /// The tags of `group` (for a reference field's picker).
    pub fn tags_of(&self, group: map::FourCC) -> Vec<(TagId, String)> {
        let mut v: Vec<_> = self
            .map
            .tags()
            .iter()
            .filter(|t| t.group == group)
            .map(|t| (t.id, t.name.clone().unwrap_or_else(|| format!("{}", t.id))))
            .collect();
        v.sort_by(|a, b| a.1.cmp(&b.1));
        v
    }
    /// String ID `v`'s name.
    pub fn string(&self, v: u32) -> Option<String> {
        model::string(&self.map, v)
    }
    /// A bitmap's sequence count (for the sequence field).
    pub fn sequences(&mut self, id: TagId) -> Option<usize> {
        tags::DecodedTag::read(&mut self.map, id)
            .ok()
            .and_then(|d| match d.data {
                tags::TagData::Bitmap(b) => Some(b.sequences.len()),
                _ => None,
            })
    }

    /// Where each widget lands at `st` (the edited HUD's, then those
    /// drawn with it): point, rectangle, shown, drawn.
    pub fn placed(&mut self, st: &HudState) -> Vec<crate::render::Placed> {
        self.draw(st).map(|p| p.placed).unwrap_or_default()
    }

    /// The layout checks at `st`.
    pub fn check(&mut self, st: &HudState) -> Vec<crate::checks::Finding> {
        self.draw(st).map(|p| crate::checks::check(&p)).unwrap_or_default()
    }

    /// The HUD drawn at `st` as a PNG at `path`. Refused inside a Git
    /// checkout: the picture is the disc's art.
    pub fn export_png(&mut self, st: &HudState, path: &Path) -> Result<()> {
        let abs = std::path::absolute(path)?;
        if let Some(repo) = abs.ancestors().find(|a| a.join(".git").fs_exists()) {
            bail!(
                "{} is inside the Git checkout {}; pick a folder outside it",
                path.display(),
                repo.display()
            );
        }
        let p = self.draw(st).context("no HUD open")?;
        p.canvas.write_png(path)
    }

    /// The patches the save writes: (metadata address, bytes), one per run
    /// of changed bytes in each edited widget.
    pub fn patches(&self) -> Vec<(u32, Vec<u8>)> {
        let mut out = Vec::new();
        for hud in self.open.values() {
            for w in &hud.widgets {
                let mut i = 0;
                while i < w.bytes.len() {
                    if w.bytes[i] == w.original[i] {
                        i += 1;
                        continue;
                    }
                    let start = i;
                    while i < w.bytes.len() && w.bytes[i] != w.original[i] {
                        i += 1;
                    }
                    out.push((w.address + start as u32, w.bytes[start..i].to_vec()));
                }
            }
        }
        out
    }

    /// Writes the map with the edits to `out` (never over the source): a
    /// sibling temporary file renamed into place. Returns the bytes
    /// written.
    pub fn save_as(&mut self, out: &Path) -> Result<u64> {
        if self.source.bytes.is_none()
            && let (Ok(a), Ok(b)) = (self.source.path.fs_canonicalize(), out.fs_canonicalize())
            && a == b
        {
            bail!("refusing to write over the source map");
        }
        let mut map = self.source.open()?;
        let mut editor = map.edit();
        for (address, bytes) in self.patches() {
            editor.patch_metadata(address, &bytes)?;
        }
        let mut name = out.file_name().context("no file name")?.to_owned();
        name.push(".partial");
        let tmp = out.with_file_name(name);
        let r = (|| -> Result<u64> {
            let mut w = BufWriter::new(hostfs::File::create(&tmp)?);
            let n = editor.write_to(&mut w)?;
            w.flush()?;
            w.into_inner().map_err(|e| e.into_error())?.sync_all()?;
            hostfs::rename(&tmp, out)?;
            Ok(n)
        })();
        if r.is_err() {
            let _ = hostfs::remove_file(&tmp);
        }
        let n = r?;
        self.mark_saved();
        self.saved_path = Some(out.to_path_buf());
        Ok(n)
    }
}

/// What the strings the texts of `huds` have say, by their IDs: in the words
/// `say` asks for. The names of those of `added` are not in `map` yet. A
/// string the tables have nothing for is left out.
fn said(map: &Map<MapReader>, huds: &[&Hud], tables: Option<&Localization>, typed: &Typed, added: &BTreeMap<u32, String>, say: Say) -> BTreeMap<u32, String> {
    let texts = huds.iter().flat_map(|h| &h.widgets).filter(|w| w.key.kind == WidgetKind::Text);
    texts
        .filter_map(|w| {
            let id = w.string();
            let name = added.get(&id).cloned().or_else(|| model::string(map, id)).filter(|name| !is_value(name))?;
            let over = |language: Language| typed.get(&id)?[language as usize].clone();
            let of = |language| over(language).or_else(|| tables?.first_text(tags::StringId(id), language));
            let words = say.words(&of, &|| Some(name.clone()))?;
            Some((id, words))
        })
        .collect()
}

fn label(f: &Field, v: Value) -> String {
    let mode = f.mode.map(|m| format!(" ({})", m.label())).unwrap_or_default();
    let v = match v {
        Value::Int(i) => format!("{i}"),
        Value::Float(x) => format!("{x}"),
        Value::Tag(t) => format!("{t}"),
        Value::String(s) => format!("{s:#x}"),
    };
    format!("{}{mode} = {v}", f.label)
}
