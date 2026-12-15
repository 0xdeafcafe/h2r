//! The lightmaps' preview in the World (docs/apps/studio/light-lens.md,
//! "Lightmaps"): the Environment tool's Bake section shows each BSP's atlas
//! thumbnail, read from its bundle on a thread of its own (a bundle is
//! large, and the tool must not wait for it). `ui::light_bake` draws it;
//! Content > Lightmaps and `lighting.view {open}` bring it forward
//! ([`App::show_lightmaps`]).
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use level_packs::lightmap_bundle::{Bundle, rgb9e5_unpack};

use super::App;
use super::level_tab::LevelTab;
use super::map_pack::Picture;

/// The longest side of a thumbnail, in pixels.
const THUMB: usize = 128;

/// The slot a reading thread fills: `None` while it reads, then the picture
/// or `Some(None)` for a bundle that has none to show.
type Slot = Arc<Mutex<Option<Option<Arc<Picture>>>>>;

/// Each BSP's atlas thumbnail, by bundle.
#[derive(Default)]
pub struct LightmapsView {
    thumbs: HashMap<PathBuf, Slot>,
}

impl LightmapsView {
    /// `bundle`'s atlas picture once read: the first call starts a thread,
    /// and every call until it ends answers `None`.
    pub fn thumb(&mut self, bundle: &Path) -> Option<Arc<Picture>> {
        if self.thumbs.len() > 64 && !self.thumbs.contains_key(bundle) {
            self.thumbs.clear();
        }
        let slot = self.thumbs.entry(bundle.to_owned()).or_insert_with(|| {
            let slot: Slot = Arc::default();
            let (fill, path) = (slot.clone(), bundle.to_owned());
            std::thread::spawn(move || {
                let pic = atlas_picture(&path).map(Arc::new);
                if let Ok(mut held) = fill.lock() {
                    *held = Some(pic);
                }
            });
            slot
        });
        slot.lock().ok().and_then(|held| held.clone().flatten())
    }

    /// Whether `bundle`'s read has ended (with a picture or without).
    pub fn thumb_done(&self, bundle: &Path) -> bool {
        self.thumbs.get(bundle).is_some_and(|s| s.lock().is_ok_and(|h| h.is_some()))
    }
}

impl App {
    /// Content > Lightmaps and `lighting.view {open}`: the World's
    /// Environment tool on its lightmaps' section ([`Self::lightmaps_section`]),
    /// with the side panel shown even when the session kept it hidden. A
    /// map that is not custom keeps the lighting it shipped with: the tool
    /// shows its Lightmaps section and the status line says why there is
    /// nothing to bake.
    pub fn show_lightmaps(&mut self) -> Result<(), String> {
        if !self.choose_level_tab(LevelTab::Environment) {
            return Err("Open a level first: its lightmaps belong to it".to_owned());
        }
        let _ = self.env_tab_show(self.lightmaps_section());
        let index = self.dock_index();
        self.frame.docks[index].side_hidden = false;
        if let Some(map) = self.light_bake_map(None)
            && let Err(why) = self.light_bake_verdict(&map)
        {
            self.info(why);
        }
        Ok(())
    }

    /// The section that holds the open map's lightmaps: Bake for a custom
    /// map, the only kind with that section (`ui::light::Tab::shown`), else
    /// Lightmaps (`bounce`), the shipped lightmaps' brightness and set.
    pub fn lightmaps_section(&self) -> &'static str {
        if self.light_bake_custom_map().is_some() { "bake" } else { "bounce" }
    }

    /// The lightmaps' section is what the World's side panel shows.
    pub fn lightmaps_shown(&self) -> bool {
        self.level_tab() == Some(LevelTab::Environment)
            && self.env_tab.now == self.lightmaps_section()
            && self.frame.docks[self.dock_index()].side_open()
    }
}

/// The first page's largest mip as a picture of at most [`THUMB`] pixels a
/// side: the ambient light, tone-mapped. A bundle of the other basis, an
/// unreadable one or one with no page has none.
pub fn atlas_picture(bundle: &Path) -> Option<Picture> {
    let b = Bundle::read(bundle).ok()?;
    let page = b.pages.first()?;
    let level = page.mips.first()?;
    let (w, h) = (page.width as usize, page.height as usize);
    if w == 0 || h == 0 || level.ambient.len() < w * h {
        return None;
    }
    Some(thumbnail(&level.ambient, w, h))
}

/// `ambient` (`w` by `h` rgb9e5 words) sampled down to the thumbnail size.
pub fn thumbnail(ambient: &[u32], w: usize, h: usize) -> Picture {
    let step = w.max(h).div_ceil(THUMB).max(1);
    let (ow, oh) = ((w / step).max(1), (h / step).max(1));
    let mut rgba = Vec::with_capacity(ow * oh * 4);
    for y in 0..oh {
        for x in 0..ow {
            let light = rgb9e5_unpack(ambient[(y * step).min(h - 1) * w + (x * step).min(w - 1)]);
            for c in light {
                let v = if c.is_finite() { c.max(0.0) } else { 0.0 };
                rgba.push(((v / (1.0 + v)).powf(1.0 / 2.2) * 255.0).round() as u8);
            }
            rgba.push(255);
        }
    }
    Picture { width: ow as u32, height: oh as u32, rgba }
}

/// `2026-12-11 14:03` in the machine's time zone.
pub fn local_stamp(ms: u64) -> String {
    let (y, mo, d, h, mi) = super::films::local_time(ms);
    format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}")
}

/// How long ago `then_ms` was: `just now`, `5 min ago`, `3 h ago`, `2 days ago`.
pub fn age(then_ms: u64, now_ms: u64) -> String {
    let s = now_ms.saturating_sub(then_ms) / 1000;
    match s {
        0..60 => "just now".to_owned(),
        60..3600 => format!("{} min ago", s / 60),
        3600..86_400 => format!("{} h ago", s / 3600),
        _ => format!("{} days ago", s / 86_400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_big_atlas_is_sampled_down_to_the_thumbnail() {
        let p = thumbnail(&vec![0; 512 * 256], 512, 256);
        assert_eq!((p.width, p.height), (128, 64));
        assert_eq!(p.rgba.len(), 128 * 64 * 4);
        assert!(p.rgba.chunks(4).all(|px| px == [0, 0, 0, 255]));
    }

    #[test]
    fn a_small_atlas_keeps_its_size() {
        let p = thumbnail(&[0; 4 * 2], 4, 2);
        assert_eq!((p.width, p.height), (4, 2));
    }

    #[test]
    fn ages_read_in_words() {
        assert_eq!(age(1_000, 1_000), "just now");
        assert_eq!(age(0, 5 * 60_000), "5 min ago");
        assert_eq!(age(0, 3 * 3_600_000), "3 h ago");
        assert_eq!(age(0, 2 * 86_400_000), "2 days ago");
    }

    #[test]
    fn a_missing_bundle_has_no_thumbnail() {
        assert!(atlas_picture(Path::new("/nonexistent/x.h2lm")).is_none());
    }
}
