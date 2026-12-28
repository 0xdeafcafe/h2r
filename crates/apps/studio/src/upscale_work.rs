//! Only a completed build updates the installed index. The editor may
//! inspect this job's completed frames before then, by checked source hash.
use super::{Copies, Item, Summary, Upscale};
use crate::app::map_pack::Picture;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use texture_upscale::{Frame, Source, Texture, tag_key};

type Key = (String, String, u32);

fn key(map: &str, tag: &str, image: u32) -> Key {
    (map.to_ascii_lowercase().trim_end_matches(".map").to_owned(), tag_key(tag), image)
}

#[derive(Default)]
pub(super) struct Work {
    index: HashMap<Key, usize>,
    rows: Vec<Item>,
    thumbs: HashMap<String, Arc<Picture>>,
    ready: HashMap<usize, (String, String)>,
    preferred: HashMap<String, usize>,
    active: Option<usize>,
    filter: String,
    matches: Vec<usize>,
    /// Bytes this job has written.
    bytes: u64,
    /// When the first picture was begun, and how many were made since.
    began: Option<Instant>,
    made: u64,
}

/// Seconds left for `left` more after `made` took `took`. None until enough
/// are made to go by.
fn time_left(took: Duration, made: u64, left: u64) -> Option<u64> {
    const ENOUGH: u64 = 8;
    (made >= ENOUGH).then(|| (took.as_secs_f64() / made as f64 * left as f64).round() as u64)
}

fn thumb(src: &Source, rgba: &[u8]) -> Option<Picture> {
    const SIDE: u32 = 16;
    let mut small = Vec::with_capacity((4 * SIDE * SIDE) as usize);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let at = (4 * ((y * src.height / SIDE) * src.width + x * src.width / SIDE)) as usize;
            small.extend_from_slice(rgba.get(at..at + 3)?);
            small.push(255);
        }
    }
    Some(Picture { width: SIDE, height: SIDE, rgba: small })
}

fn includes(item: &Item, filter: &str) -> bool {
    filter.is_empty() || item.tag.to_ascii_lowercase().contains(filter)
        || item.map.to_ascii_lowercase().contains(filter)
}

impl Work {
    /// Exercise the ordinary queue's filtering and progress with invented
    /// entries. The comparison's original and enlarged pixels live in its
    /// own cache, independent of the installed pack.
    pub(super) fn tour_rows(&mut self) {
        let names = [
            "launcher_metal_stand_in", "launcher_detail", "rifle_body", "ammo_display",
            "metal_detail", "warthog_body", "tyres", "armour", "base_wall",
            "canyon_grass", "sandstone",
        ];
        for i in 0..8_420 {
            let path = names.get(i).map_or_else(|| format!("stand-in/{i}"), |name| format!("textures\\{name}"));
            let tag = format!("bitm:{path}");
            let status = match i {
                1 => "74%",
                0 | 3_201.. => "Ready",
                _ => "Waiting",
            };
            self.index.insert(key("coagulation", &tag, 0), i);
            self.rows.push(Item { map: "coagulation".into(), tag, image: 0, status, picture: None });
            if status == "Ready" {
                self.ready.insert(i, (String::new(), String::new()));
            }
        }
        self.matches = (0..self.rows.len()).collect();
        self.active = Some(1);
    }

    pub(super) fn observe(&mut self, src: &Source, event: Frame<'_>) {
        let n = *self.index.entry(key(&src.map, &src.tag, src.image)).or_insert_with(|| {
            let n = self.rows.len();
            let item = Item {
                map: src.map.clone(), tag: src.tag.clone(), image: src.image,
                picture: None, status: "Waiting",
            };
            if includes(&item, &self.filter) { self.matches.push(n); }
            self.rows.push(item);
            n
        });
        let item = &mut self.rows[n];
        item.status = match event {
            Frame::Excluded => "Left out",
            Frame::Waiting { hash, rgba } => {
                if let Some(pic) = self.thumbs.get(hash) {
                    item.picture = Some(pic.clone());
                } else if let Some(pic) = thumb(src, rgba).map(Arc::new) {
                    self.thumbs.insert(hash.to_owned(), pic.clone());
                    item.picture = Some(pic);
                }
                "Waiting"
            }
            Frame::Making => {
                self.active = Some(n);
                self.began.get_or_insert_with(Instant::now);
                "Making"
            }
            Frame::Ready { hash, blob, bytes } => {
                self.bytes += bytes;
                self.made += u64::from(self.active.take() == Some(n));
                self.ready.insert(n, (hash.to_owned(), blob.to_owned()));
                if src.kind == texture_upscale::Kind::Colour && src.width == src.height && src.width >= 256 {
                    self.preferred.entry(src.map.trim_end_matches(".map").to_ascii_lowercase()).or_insert(n);
                }
                "Ready"
            }
            Frame::Refused => {
                self.active = None;
                "Skipped"
            }
        };
    }

    pub(super) fn finish(&mut self) {
        if let Some(n) = self.active.take() {
            self.rows[n].status = "Stopped";
        }
    }

    fn result(&self, map: &str, tag: &str, image: u32) -> Option<&(String, String)> {
        self.ready.get(self.index.get(&key(map, tag, image))?)
    }
}

impl Upscale {
    pub fn summary(&self, filter: &str) -> Summary {
        let mut job = self.job();
        let work = &mut job.work;
        let filter = filter.trim().to_ascii_lowercase().replace('/', "\\");
        if work.filter != filter {
            work.matches = work.rows.iter().enumerate()
                .filter_map(|(i, item)| includes(item, &filter).then_some(i)).collect();
            work.filter = filter;
        }
        let count = work.matches.len();
        let active = work.active.and_then(|n| work.matches.binary_search(&n).ok());
        let complete = work.ready.len() as u64;
        let mut out = Summary {
            count, active, complete, phase: job.phase, busy: job.running(),
            next: job.proposal.as_ref().filter(|_| job.queued)
                .and_then(|p| p.settings.as_ref()).map(|s| s.scale),
            scale: job.settings.as_ref().unwrap_or(&self.settings).scale,
            seen: job.progress.visited, refused: job.progress.refused,
            written: job.work.bytes,
            ..Default::default()
        };
        let (began, made) = (job.work.began, job.work.made);
        if let Some(r) = &job.report {
            out.total = r.all.images;
            out.bytes = if job.phase == "done" { r.all.stored_bytes } else { r.additional_bytes };
            out.seconds = r.seconds;
            let left = out.total.saturating_sub(complete);
            out.left = began.filter(|_| job.phase == "building").and_then(|at| time_left(at.elapsed(), made, left));
        }
        out
    }

    pub fn item(&self, pos: usize) -> Option<Item> {
        let job = self.job();
        let mut item = job.work.rows.get(*job.work.matches.get(pos)?)?.clone();
        if self.excluded(&item.tag) {
            item.status = "Left out";
        } else if item.status == "Left out" {
            item.status = "Check again";
        }
        Some(item)
    }

    /// Prefer a finished square colour image large enough to examine.
    pub(crate) fn ready_frame(&self, map: &str) -> Option<(String, u32)> {
        let job = self.job();
        if let Some(i) = job.work.preferred.get(&map.trim_end_matches(".map").to_ascii_lowercase()) {
            let item = &job.work.rows[*i];
            if !self.excluded(&item.tag) {
                return Some((item.tag.clone(), item.image));
            }
        }
        let item = job.work.rows.iter().enumerate().find_map(|(n, item)| {
            (item.map.trim_end_matches(".map").eq_ignore_ascii_case(map.trim_end_matches(".map"))
                && job.work.ready.contains_key(&n) && !self.excluded(&item.tag)).then_some(item)
        })?;
        Some((item.tag.clone(), item.image))
    }

    pub fn position(&self, map: &str, tag: &str, image: u32) -> Option<usize> {
        let job = self.job();
        let n = job.work.index.get(&key(map, tag, image))?;
        job.work.matches.binary_search(n).ok()
    }

    pub fn completed(&self, map: &str, tag: &str, image: u32) -> bool {
        self.job().work.result(map, tag, image).is_some()
    }

    pub fn preview(
        &self, map: &str, tag: &str, image: u32, face: u32, source: &[&[u8]], original: [u32; 2],
    ) -> Result<Copies, String> {
        let read = || -> anyhow::Result<_> {
            let hash = texture_upscale::pixel_hash(source);
            let fresh = self.job().work.result(map, tag, image).cloned();
            let tex = if let Some((_, blob)) = fresh.filter(|(h, _)| h == &hash) {
                Texture::read(&self.root, &blob)?
            } else {
                let Some(pack) = texture_upscale::Pack::preview(&self.root)? else {
                    return Ok([None, None]);
                };
                let Some(tex) = pack.lookup_checked(map, tag, image, &hash)? else {
                    return Ok([None, None]);
                };
                tex
            };
            copies(tex, face as usize, original)
        };
        read().map_err(|_| "The pack could not be read. Check the disc and rebuild it".to_owned())
    }
}

/// A fourfold pack usually contains a real 2× level. A sprite chain may
/// end earlier, so never substitute a magnified original for a missing size.
fn copies(tex: Texture, face: usize, original: [u32; 2]) -> anyhow::Result<Copies> {
    let size = [tex.width, tex.height];
    let level = |mip| -> anyhow::Result<_> {
        let rgba = tex.rgba(face, mip)?;
        let [width, height] = size.map(|n| n >> mip);
        anyhow::ensure!(rgba.len() as u64 == u64::from(width) * u64::from(height) * 4, "Bad picture size");
        Ok(Some(Arc::new(Picture { width, height, rgba })))
    };
    if original.map(|n| n.saturating_mul(2)) == size {
        Ok([level(0)?, None])
    } else {
        anyhow::ensure!(original.map(|n| n.saturating_mul(4)) == size, "Pack size differs");
        let half = if tex.faces.get(face).is_some_and(|levels| levels.len() > 1) { level(1)? } else { None };
        Ok([half, level(0)?])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_real_levels_of_the_same_frame_are_shown() {
        let pack = |width, faces| Texture { width, height: width, bc3: false, faces };
        let [half, full] = copies(pack(8, vec![vec![vec![9;256], vec![7;64]]]), 0, [2;2]).unwrap();
        assert_eq!(half.unwrap().rgba[0], 7);
        assert_eq!(full.unwrap().rgba[0], 9);
        let [half, full] = copies(pack(4, vec![vec![vec![8;64]]]), 0, [2;2]).unwrap();
        assert_eq!(half.unwrap().width, 4);
        assert!(full.is_none());
        assert!(copies(pack(6, vec![vec![vec![9;144]]]), 0, [2;2]).is_err());
    }
}

#[cfg(test)]
mod time_tests {
    use super::*;

    #[test]
    fn the_time_left_goes_by_what_was_made() {
        assert_eq!(time_left(Duration::from_secs(3), 2, 100), None, "too few to go by");
        assert_eq!(time_left(Duration::from_secs(20), 10, 90), Some(180));
        assert_eq!(time_left(Duration::from_secs(20), 10, 0), Some(0));
    }
}
