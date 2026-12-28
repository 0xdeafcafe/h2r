use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result, ensure};

use super::{SIZE, Walk};
use crate::{headless::write_png, layout_check, probe, ui::kit::{audit, overlay}};

pub(super) type Rect = [f32; 4]; // left, top, right, bottom in window points

#[derive(Clone)]
pub(super) struct Picture(Arc<[u8]>);

impl Walk<'_> {
    /// Measure in the frame that is written. A separate font-only frame
    /// between two inputs would lose keyboard focus.
    pub(super) fn capture(&mut self, path: &Path) -> Result<()> {
        self.last = None;
        let mut widths = BTreeMap::new();
        let h = &mut self.h;
        let built = h.build(|ui, studio, api, gpu| {
            studio.frame(ui, &mut self.app, api, gpu);
            for item in probe::items() {
                if let Some(text) = layout_check::visible_text(&item.label) {
                    widths.entry(text.to_owned()).or_insert_with(|| ui.calc_text_size(text)[0]);
                }
            }
        });
        let (items, windows) = (&h.scene.items, &h.scene.windows);
        let mut found = layout_check::check(items, windows, SIZE);
        found.extend(layout_check::check_items(items, windows));
        found.extend(layout_check::check_text(items, |t| widths.get(t).copied()));
        self.faults.extend(found.iter().map(layout_check::Finding::line));
        let world = h.scene.find("win:screen-world").ok().map(|(r, _)| r);
        self.faults.extend(overlay::check_overlay(&h.overlay, world));
        self.faults.extend(audit::check_id_conflicts(&std::mem::take(&mut h.id_conflicts)));
        if let Err(e) = built {
            self.faults.push(format!("{e:#}"));
        }
        // Avoid capture()'s optional second copy to a configured shot folder.
        let rgba = h.read(&h.target)?;
        write_png(path, &rgba, SIZE[0] as u32, SIZE[1] as u32)?;
        self.last = Some(Picture(rgba.into()));
        Ok(())
    }

    /// Compare a reference frame with the last one over a common field of view.
    /// The rest of the window can legitimately change (Undo, status, etc).
    pub(super) fn compare(&self, before: &Option<Picture>, field: Rect, edit: Rect, changed: bool) -> Result<()> {
        self.compare_region(before, field, edit, changed, true)
    }

    /// The edit affects the whole picture, such as a change of time of day.
    pub(super) fn compare_global(&self, before: &Option<Picture>, field: Rect, changed: bool) -> Result<()> {
        self.compare_region(before, field, field, changed, false)
    }

    fn compare_region(&self, before: &Option<Picture>, field: Rect, edit: Rect, changed: bool, local: bool) -> Result<()> {
        let a = before.as_ref().context("missing reference picture")?;
        let b = self.last.as_ref().context("missing result picture")?;
        let [l, t, r, d] = field.map(|v| v.round() as usize);
        ensure!(l < r && t < d && r <= SIZE[0] as usize && d <= SIZE[1] as usize, "bad picture bounds {field:?}");
        let mut total = [0usize; 2];
        let mut diff = [0usize; 2];
        let [x0, y0, x1, y1] = edit;
        for y in t..d {
            for x in l..r {
                let inside = !local || (x0..x1).contains(&(x as f32)) && (y0..y1).contains(&(y as f32));
                let k = usize::from(inside);
                total[k] += 1;
                let i = (y * SIZE[0] as usize + x) * 4;
                if (i..i + 3).any(|p| a.0[p].abs_diff(b.0[p]) > 12) {
                    diff[k] += 1;
                }
            }
        }
        // Local comparisons need two genuine samples and a quiet surround.
        let [outside, inside] = diff;
        let enough = total[1] >= 100 && (!local || total[0] >= 100);
        let matched = if changed { inside >= 32 && inside * 100 >= total[1] } else { inside * 100 <= total[1] };
        ensure!(
            enough && matched && outside * 100 <= total[0],
            "expected change={changed} in {edit:?}: {inside}/{} inside, {outside}/{} outside",
            total[1],
            total[0]
        );
        Ok(())
    }
}
