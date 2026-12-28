//! A clipped list. Keep the worker's lock only for one snapshot or one
//! visible entry, never while uploading a thumbnail or opening a picture.
use dear_imgui_rs::{Key, ListClipper};
use super::{BUSY, KEY, Page};
use crate::app::{App, tag_api};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Column, Dock, Edge, Len, Pad};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::Row;
use crate::ui::kit::tile::{RowThumb, THUMB_ROW_H, ThumbRow, upscale_row};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::{feedback, field, form, words};
use crate::ui::screens::parts::leaf;
use crate::ui::shell::Cx;
use crate::upscale::{Item, Summary};

pub(super) struct Queue {
    pack: bool,
    rows: bool,
    excluded: bool,
    filter: String,
    follow: bool,
    /// The whole list, and not only what comes next.
    all: bool,
    /// The first of those, while it is not the whole list.
    from: usize,
}

impl Default for Queue {
    fn default() -> Self {
        Self { pack: true, rows: true, excluded: false, filter: String::new(), follow: true, all: false, from: 0 }
    }
}

fn amount(n: u64) -> String {
    if n < 1 << 30 {
        super::super::side::bytes(n)
    } else {
        format!("{:.1} GB", n as f64 / 1e9)
    }
}

/// `31.2 of 50.4 GB`: what is written, and what there is room kept for.
fn written(done: u64, all: u64) -> String {
    if all < 1 << 30 {
        return format!("{} of {}", amount(done), amount(all));
    }
    format!("{:.1} of {}", done as f64 / 1e9, amount(all))
}

/// `About 16 min left`.
fn left(seconds: u64) -> String {
    match seconds.div_ceil(60) {
        0 | 1 => "About a minute left".to_owned(),
        n if n < 90 => format!("About {n} min left"),
        n => format!("About {} hours left", (n + 30) / 60),
    }
}

impl Page {
    pub(in super::super) fn queue(&mut self, cx: &mut Cx<'_, '_>) {
        if !cx.app.upscale.desktop() { return; }
        let ui = cx.ui;
        let state = &mut self.queue;
        let info = cx.app.upscale.summary(&state.filter);
        if info.busy {
            crate::perf::keep_drawing("larger-pictures");
        }
        let count = cx.app.upscale.excluded_pictures().len();
        let mut layout = Dock::new(ui, Area::here(ui, cx.room));
        let height = size::BAND + 2.0 * space::GROUP;
        let exclusions = if count > 0 {
            let open = if state.excluded { size::row() * count.min(6) as f32 } else { 0.0 };
            layout.cut(Edge::Bottom, Len::Is(height + open))
        } else {
            Area::default()
        };
        layout.rest().scroll(ui, "##upscale-queue", |column| {
            let scale = format!("{}× pack", info.scale);
            let note = if info.phase == "idle" { "" } else { &scale };
            column.put(|_| form::band(ui, "upscale-pack", "Halo 2", note, &mut state.pack));
            if state.pack {
                column.inset(Pad::all(space::edge()), |inset| {
                    inset.gap(space::icon());
                    pack(cx, &info, inset);
                });
            }
            if info.count == 0 && state.filter.is_empty() {
                return;
            }
            column.put(|_| form::band(ui, "upscale-pictures", "Pictures", "This disc", &mut state.rows));
            if state.rows {
                pictures(cx, state, column);
            }
        });
        exclusions.scroll(ui, "##upscale-left-out", |column| {
            let count = words::thousands(count);
            column.put(|_| form::band(ui, "upscale-left-out-band", "Left out", &count, &mut state.excluded));
            if state.excluded {
                column.put(|width| left_out(cx, width, info.busy));
            }
        });
    }
}

fn pictures(cx: &mut Cx<'_, '_>, state: &mut Queue, column: &mut Column<'_>) {
    let ui = cx.ui;
    let tip = Tip::new("Filter the queue", "Find a picture by name, path or level");
    if column.put(|width| field::search(ui, "upscale-filter", tip, "Filter the queue", &mut state.filter, width)) {
        state.follow = true;
    }
    let info = cx.app.upscale.summary(&state.filter);
    column.put(|width| {
        if info.count == 0 {
            words::muted(ui, "No pictures match this search");
            return;
        }
        let height = ui.content_region_avail()[1].max(THUMB_ROW_H);
        if !state.all && state.filter.is_empty() && next(cx, state, &info, [width, height]) {
            return;
        }
        Area::here(ui, [width, height]).scroll(ui, "##upscale-rows", |rows| {
            rows.put(|_| {
                if state.follow {
                    let pos = cx.app.upscale.position(
                        cx.app.shown_map_name().unwrap_or_default(),
                        cx.app.pixels.tag.as_deref().unwrap_or_default(),
                        cx.app.pixels.at.image,
                    ).or(info.active).unwrap_or_default();
                    ui.set_scroll_y((pos as f32 * THUMB_ROW_H - height * 0.3).max(0.0));
                    state.follow = false;
                }
                let visible = ListClipper::new(info.count).items_height(THUMB_ROW_H).begin(ui);
                for n in visible.iter() {
                    let Some(item) = cx.app.upscale.item(n) else { continue };
                    entry(cx, n, item, info.busy);
                }
            });
        });
    });
}

/// The ones that come next, as many as there is room for, and how many more
/// there are. Not when all of them have room.
fn next(cx: &mut Cx<'_, '_>, state: &mut Queue, info: &Summary, [width, height]: [f32; 2]) -> bool {
    let ui = cx.ui;
    let fit = (((height - size::row()) / THUMB_ROW_H) as usize).max(1);
    if info.count <= fit {
        return false;
    }
    if state.follow {
        let open = cx.app.upscale.position(
            cx.app.shown_map_name().unwrap_or_default(),
            cx.app.pixels.tag.as_deref().unwrap_or_default(),
            cx.app.pixels.at.image,
        );
        state.from = open.or(info.active).unwrap_or_default();
        state.follow = false;
    }
    let from = state.from.min(info.count - fit);
    for n in from..from + fit {
        if let Some(item) = cx.app.upscale.item(n) {
            entry(cx, n, item, info.busy);
        }
    }
    let more = format!("{} more", words::thousands(info.count - fit));
    let all = Button::new("upscale-all", "Show all", "Shows every picture of the disc in this list").tone(Tone::Link);
    let sizes = [Len::REST, Len::Is(all.natural(ui))];
    layout::across(ui, [width, size::row()], &sizes, space::word(), |n, cell| {
        if n == 0 {
            cell.pad(Pad::sides(space::edge(), 0.0)).draw(ui, |_| words::muted(ui, &more));
        } else if all.show(ui) {
            (state.all, state.follow) = (true, true);
        }
    });
    true
}

fn left_out(cx: &mut Cx<'_, '_>, width: f32, busy: bool) {
    let ui = cx.ui;
    let excluded: Vec<_> = cx.app.upscale.excluded_pictures().collect();
    let mut include = None;
    for n in ListClipper::new(excluded.len()).items_height(size::row()).begin(ui).iter() {
        let path = excluded[n];
        let name = leaf(path).replace('_', " ");
        let id = format!("upscale-excluded-{path}");
        let mut row = Row::new(&id, &name).icon(Icon::Picture).of(path);
        if !busy {
            row = row.trail(Icon::Add, "Include again", "Includes every frame of this picture in all levels");
        }
        let hit = row.off(busy.then_some(BUSY)).show_width(ui, width);
        if !busy && (hit.trail || hit.opened) {
            include = Some(path.to_owned());
        }
    }
    if let Some(path) = include
        && cx.app.upscale.exclude(&path, false).is_err()
    {
        cx.app.error("Could not save this choice. Check the data folder");
    }
}

fn pack(cx: &mut Cx<'_, '_>, info: &Summary, column: &mut Column<'_>) {
    let ui = cx.ui;
    if info.total > 0 {
        let all = words::thousands(info.total as usize);
        let done = words::thousands(info.complete as usize);
        let bytes = amount(info.bytes);
        if info.phase == "estimated" {
            column.put(|w| words::paragraph(ui, &format!("{all} pictures · allow {bytes}"), t::TEXT, w));
        } else {
            let fraction = (info.complete as f32 / info.total as f32).min(1.0);
            let percent = format!("{:.0}%", fraction * 100.0);
            let right = ui.calc_text_size(&percent)[0].ceil();
            column.band(size::row(), |row| {
                layout::across(ui, row.size(), &[Len::REST, Len::Is(right)], space::word(), |n, cell| {
                    if n == 0 {
                        let _bold = words::push_bold(ui);
                        words::paragraph(ui, &format!("{done} of {all} pictures"), t::TEXT, cell.width());
                    } else {
                        words::paragraph(ui, &percent, t::TEXT, cell.width());
                    }
                });
            });
            column.put(|w| feedback::progress(ui, w, Some(fraction)));
            let space = match info.phase {
                "done" => format!("{bytes} on disk"),
                "building" => written(info.written, info.bytes),
                _ => format!("Allow {bytes} on disk"),
            };
            let time = info.left.map(left).unwrap_or_default();
            let right = ui.calc_text_size(&time)[0].ceil();
            column.band(size::row(), |row| {
                layout::across(ui, row.size(), &[Len::REST, Len::Is(right)], space::word(), |n, cell| {
                    words::paragraph(ui, if n == 0 { &space } else { &time }, t::DIM, cell.width());
                });
            });
        }
        if matches!(info.phase, "building" | "estimated") && info.left.is_none() && info.seconds[1] > 0 {
            let [low, high] = info.seconds.map(|s| s.div_ceil(60));
            column.put(|w| words::paragraph(ui, &format!("Whole build · about {low} to {high} min"), t::DIM, w));
        }
    } else if info.phase == "checking" {
        column.put(|w| words::paragraph(ui, &format!("{} pictures checked", words::thousands(info.seen as usize)), t::TEXT, w));
        column.put(|w| feedback::progress(ui, w, None));
    } else if info.phase == "idle" {
        column.put(|w| words::paragraph(ui, "Choose a size and check your disc in Pack settings.", t::TEXT, w));
    } else if info.phase == "estimated" {
        column.put(|w| words::paragraph(ui, "No pictures match. Change the selection in Pack settings.", t::TEXT, w));
    }
    if info.refused > 0 {
        column.put(|w| words::paragraph(ui, &format!("{} could not be enlarged", info.refused), t::WARN, w));
    }
    if let Some(scale) = info.next {
        column.put(|w| words::paragraph(ui, &format!("Next · {scale}× pack"), t::DIM, w));
    }
    if let Some(item) = info.active.and_then(|i| cx.app.upscale.item(i)) {
        let name = leaf(&item.tag).replace('_', " ");
        column.put(|w| words::paragraph(ui, &format!("Making {name}"), t::TEXT, w));
    }
    column.put(|width| actions(cx, info, width));
}

fn actions(cx: &mut Cx<'_, '_>, info: &Summary, width: f32) {
    let ui = cx.ui;
    let settings = Button::new("upscale-settings", "Pack settings", "Choose sizes and check disk space in Pictures").tone(Tone::Link);
    let undo = cx.app.upscale.last_exclusion().map(|tag| format!("Restore the previous choice for {}", leaf(tag).replace('_', " ")));
    let stop = Button::new("upscale-stop", "Stop", "Stop the queue and keep finished pictures").icon(Icon::Stop);
    let retry = Button::new("upscale-retry", "Check again", "Check the disc before resuming the pack");
    let primary = if info.busy { Some(("upscale-stop", stop)) } else { matches!(info.phase, "failed" | "stopped").then_some(("upscale-retry", retry)) };
    let other = undo.as_deref().map(|help| ("upscale-undo", Button::new("upscale-undo", "Undo", help).off(info.busy.then_some(BUSY))));
    let mut buttons: Vec<_> = primary.into_iter().chain(other).collect();
    let height = size::button();
    let gap = space::word();
    let setting_w = settings.natural(ui);
    let total = buttons.iter().map(|(_, button)| button.natural(ui) + gap).sum::<f32>();
    let fit = total <= width - setting_w;
    let mut asked = None;
    if fit {
        layout::across(ui, [width, height], &[Len::REST, Len::Is(setting_w)], gap, |n, cell| {
            if n == 0 {
                asked = draw_actions(ui, cell.width(), &buttons);
            } else if settings.width(cell.width()).show(ui) {
                asked = Some("upscale-settings");
            }
        });
    } else {
        buttons.push(("upscale-settings", settings));
        asked = draw_actions(ui, width, &buttons);
    }
    match asked {
        Some("upscale-stop") => { let _ = cx.app.upscale.cancel(); }
        Some("upscale-retry") => recheck(cx.app),
        Some("upscale-undo") => {
            if cx.app.upscale.undo_exclusion().is_err() {
                cx.app.error("Could not save this choice. Check the data folder");
            }
        }
        Some("upscale-settings") => {
            cx.app.upscale.open_settings = true;
            if cx.app.open_page("settings").is_err() {
                cx.app.upscale.open_settings = false;
                cx.app.error("Open Settings and choose Pictures");
            }
        }
        _ => {}
    }
}

fn draw_actions(ui: &dear_imgui_rs::Ui, width: f32, buttons: &[(&'static str, Button<'_>)]) -> Option<&'static str> {
    let sizes: Vec<_> = buttons.iter().map(|(_, button)| [button.natural(ui), size::button()]).collect();
    let mut asked = None;
    layout::flow(ui, width, [space::word(); 2], &sizes, |n, cell| {
        let (id, button) = buttons[n];
        if button.width(cell.width()).show(ui) {
            asked = Some(id);
        }
    });
    asked
}

fn recheck(app: &mut App) {
    if app.recheck_upscale().is_err() {
        app.error("Check that the disc is open and the previous job has stopped");
    }
}

fn entry(cx: &mut Cx<'_, '_>, n: usize, item: Item, busy: bool) {
    let ui = cx.ui;
    let title = leaf(&item.tag);
    let current = cx.app.shown_map_name().is_some_and(|map| {
        map.trim_end_matches(".map").eq_ignore_ascii_case(item.map.trim_end_matches(".map"))
    });
    let tag = format!("bitm:{}", item.tag);
    let selected = current && cx.app.pixels.tag.as_ref() == Some(&tag) && cx.app.pixels.at.image == item.image;
    let off = (!current).then_some("Open this picture’s level first");
    let help = off.unwrap_or("Open this frame to compare its sizes");
    let detail = format!("{} · {} · frame {}", item.map, item.tag, item.image + 1);
    let place = format!("{} · frame {}", item.map, item.image + 1);
    let tip = Tip::new(&title, help).note(&detail).key(Bound::Focused("Return"));
    let image = item.picture.as_ref().and_then(|pic| {
        // Recycle a bounded set of slots while scrolling a disc with many maps.
        let key = format!("{KEY}queue-{}", n % 256);
        cx.studio.map_list.picture(cx.gpu, &key, pic)
    });
    let row = ThumbRow {
        thumb: image.map(RowThumb::Image), title: &title, meta: &place,
        chips: &[], trailing: None, selected,
    };
    let (hit, on) = upscale_row(ui, &format!("upscale-row-{n}"), row, &tip, item.status);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn how_much_is_written_and_how_long_it_takes_are_in_words() {
        assert_eq!(written(31_200_000_000, 50_400_000_000), "31.2 of 50.4 GB");
        assert_eq!([left(30), left(16 * 60), left(3 * 3600)], ["About a minute left", "About 16 min left", "About 3 hours left"]);
    }
}
