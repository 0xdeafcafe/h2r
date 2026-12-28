//! A clipped list. Keep the worker's lock only for one snapshot or one
//! visible entry, never while uploading a thumbnail or opening a picture.
use dear_imgui_rs::{Key, ListClipper};
use super::{BUSY, KEY, Page};
use crate::app::{App, tag_api};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tile::{RowThumb, THUMB_ROW_H, ThumbRow, thumb_row_with};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::{bar, feedback, field, form, touch, words};
use crate::ui::screens::parts::leaf;
use crate::ui::shell::Cx;
use crate::upscale::{Item, Summary};

pub(super) struct Queue {
    pack: bool,
    rows: bool,
    filter: String,
    follow: bool,
}

impl Default for Queue {
    fn default() -> Self {
        Self { pack: true, rows: true, filter: String::new(), follow: true }
    }
}

fn amount(n: u64) -> String {
    if n < 1 << 30 {
        super::super::side::bytes(n)
    } else {
        format!("{:.1} GiB", n as f64 / (1 << 30) as f64)
    }
}

impl Page {
    pub(in super::super) fn queue(&mut self, cx: &mut Cx<'_, '_>) {
        if !cx.app.upscale.desktop() { return; }
        let ui = cx.ui;
        touch::scroll(ui, "##upscale-queue", cx.room, || {
            let state = &mut self.queue;
            let info = cx.app.upscale.summary(&state.filter);
            let name = if info.phase == "idle" { "This disc".into() } else { format!("{}× pack", info.scale) };
            let phase = match info.phase {
                "checking" => "Checking",
                "estimated" => "Checked",
                "building" => "Building",
                "done" => "Finished",
                "stopped" => "Stopped",
                "failed" => "Could not finish",
                _ => "",
            };
            form::band(ui, "upscale-pack", &name, phase, &mut state.pack);
            if info.busy { crate::perf::keep_drawing("larger-pictures"); }
            if state.pack {
                pack(cx, &info);
            }
            if info.count == 0 && state.filter.is_empty() { return; }
            let count = words::thousands(info.count);
            form::band(ui, "upscale-pictures", "Pictures", &count, &mut state.rows);
            if !state.rows { return; }
            let tip = Tip::new("Filter the queue", "Find a picture by name, path or level");
            let room = ui.content_region_avail();
            if field::search(ui, "upscale-filter", tip, "Filter the queue", &mut state.filter, room[0]) {
                state.follow = true;
            }
            let info = cx.app.upscale.summary(&state.filter);
            if info.count == 0 {
                words::muted(ui, "No pictures match this search");
                return;
            }
            let [w, h] = ui.content_region_avail();
            let h = h.max(THUMB_ROW_H * 2.0);
            touch::scroll(ui, "##upscale-rows", [w, h], || {
                if state.follow {
                    let pos = cx.app.upscale.position(
                        cx.app.shown_map_name().unwrap_or_default(),
                        cx.app.pixels.tag.as_deref().unwrap_or_default(),
                        cx.app.pixels.at.image,
                    ).or(info.active).unwrap_or_default();
                    ui.set_scroll_y((pos as f32 * THUMB_ROW_H - h * 0.3).max(0.0));
                    state.follow = false;
                }
                let visible = ListClipper::new(info.count).items_height(THUMB_ROW_H).begin(ui);
                for n in visible.iter() {
                    let Some(item) = cx.app.upscale.item(n) else { continue };
                    entry(cx, n, item, info.busy);
                }
            });
        });
    }
}

fn pack(cx: &mut Cx<'_, '_>, info: &Summary) {
    let ui = cx.ui;
    let width = ui.content_region_avail()[0];
    if info.total > 0 {
        let all = words::thousands(info.total as usize);
        let done = words::thousands(info.complete as usize);
        let bytes = amount(info.bytes);
        if info.phase == "estimated" {
            words::body(ui, format!("{all} pictures · allow {bytes}"));
        } else {
            words::body(ui, format!("{done} of {all} pictures"));
            let fraction = (info.complete as f32 / info.total as f32).min(1.0);
            feedback::progress(ui, width, Some(fraction));
            if info.phase == "done" {
                words::muted(ui, format!("{bytes} on disk"));
            } else {
                words::muted(ui, format!("Allow {bytes} on disk"));
            }
        }
        if matches!(info.phase, "building" | "estimated") && info.seconds[1] > 0 {
            let [low, high] = info.seconds.map(|s| s.div_ceil(60));
            words::muted(ui, format!("Whole build · about {low} to {high} min"));
        }
    } else if info.phase == "checking" {
        words::body(ui, format!("{} pictures checked", words::thousands(info.seen as usize)));
        feedback::progress(ui, width, None);
    } else if info.phase == "idle" {
        words::wrapped(ui, "Choose a size and check your disc in Pack settings.");
    } else if info.phase == "estimated" {
        words::wrapped(ui, "No pictures match. Change the selection in Pack settings.");
    }
    if info.refused > 0 {
        words::warning(ui, format!("{} could not be enlarged", info.refused));
    }
    if let Some(scale) = info.next {
        words::muted(ui, format!("Next · {scale}× pack"));
    }
    if let Some(item) = info.active.and_then(|i| cx.app.upscale.item(i)) {
        words::body(ui, format!("Making {}", leaf(&item.tag).replace('_', " ")));
    }
    bar::action_group(ui, |group| {
        if info.busy && group.show(Button::new("upscale-stop", "Stop", "Stop the queue and keep finished pictures")
            .icon(Icon::Stop))
        {
            let _ = cx.app.upscale.cancel();
        }
        if !info.busy && matches!(info.phase, "failed" | "stopped") &&
            group.show(Button::new("upscale-retry", "Check again", "Check the disc before resuming the pack"))
        {
            recheck(cx.app);
        }
        if let Some(tag) = cx.app.upscale.last_exclusion() {
            let help = format!("Restore the previous choice for {}", leaf(tag).replace('_', " "));
            if group.show(Button::new("upscale-undo", "Undo", &help).off(info.busy.then_some(BUSY)))
                && cx.app.upscale.undo_exclusion().is_err()
            {
                cx.app.error("Could not save this choice. Check the data folder");
            }
        }
        if group.show(Button::new("upscale-settings", "Pack settings", "Choose sizes and check disk space in Pictures")
            .tone(Tone::Link))
        {
            cx.app.upscale.open_settings = true;
            if cx.app.open_page("settings").is_err() {
                cx.app.upscale.open_settings = false;
                cx.app.error("Open Settings and choose Pictures");
            }
        }
    });
}

fn recheck(app: &mut App) {
    if app.recheck_upscale().is_err() {
        app.error("Check that the disc is open and the previous job has stopped");
    }
}

fn entry(cx: &mut Cx<'_, '_>, n: usize, item: Item, busy: bool) {
    let ui = cx.ui;
    let title = leaf(&item.tag).replace('_', " ");
    let current = cx.app.shown_map_name().is_some_and(|map| {
        map.trim_end_matches(".map").eq_ignore_ascii_case(item.map.trim_end_matches(".map"))
    });
    let tag = format!("bitm:{}", item.tag);
    let selected = current && cx.app.pixels.tag.as_ref() == Some(&tag) && cx.app.pixels.at.image == item.image;
    let off = (!current).then_some("Open this picture’s level first");
    let help = off.unwrap_or("Open this frame to compare its sizes");
    let detail = format!("{} · {} · frame {}", item.map, item.tag, item.image + 1);
    let tip = Tip::new(&title, help).note(&detail).key(Bound::Focused("Return"));
    let meta = format!("{} · {}", item.status, item.map.trim_end_matches(".map").replace('_', " "));
    let image = item.picture.as_ref().and_then(|pic| {
        // Recycle a bounded set of slots while scrolling a disc with many maps.
        let key = format!("{KEY}queue-{}", n % 256);
        cx.studio.map_list.picture(cx.gpu, &key, pic)
    });
    let row = ThumbRow {
        thumb: image.map(RowThumb::Image), title: &title, meta: &meta,
        chips: &[], trailing: None, selected,
    };
    let (hit, on) = thumb_row_with(ui, &format!("upscale-row-{n}"), row, &tip);
    let mut open = hit.row || on.key(ui, Key::Enter);
    if let Some(_menu) = menu::context(ui, &format!("upscale-actions-{n}"), &on) {
        open |= MenuRow::new("upscale-open", "Open").does(help)
            .off(off).key(Bound::Focused("Return")).show(ui);
        let left_out = cx.app.upscale.excluded(&item.tag);
        let label = if left_out { "Include again" } else { "Leave out" };
        if MenuRow::new("upscale-exclude", label).does("Change every frame of this picture in all levels")
            .off(busy.then_some(BUSY)).show(ui)
            && cx.app.upscale.exclude(&item.tag, !left_out).is_err()
        {
            cx.app.error("Could not save this choice. Check the data folder");
        }
        if matches!(item.status, "Skipped" | "Stopped" | "Check again")
            && MenuRow::new("upscale-check", "Retry").does("Check this disc again before rebuilding")
                .off(busy.then_some("Wait for this job to finish")).show(ui)
        {
            recheck(cx.app);
        }
    }
    if open {
        if let Some(why) = off {
            cx.app.info(why);
        } else if let Some(id) = tag_api::find_tag(cx.app.shown_tags(), &tag) {
            if cx.app.open_upscale_picture(id, item.image).is_err() {
                cx.app.error("Finish the current edit or choose another picture");
            }
        } else {
            cx.app.error("This picture is not in the open level");
        }
    }
}
