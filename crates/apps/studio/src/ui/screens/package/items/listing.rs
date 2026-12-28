//! The manifest stays in its own order. A displayed row carries its original
//! index through filtering and sorting, including files with the same name.
use serde_json::Value;

use super::super::share;
use super::{Cards, grouped, is, levels, name, open, take_out};
use crate::ui::kit::button::Tool;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::{self, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::kit::{bar, feedback, row, tabs};
use crate::ui::shell::Cx;
use dear_imgui_rs::Key;

#[derive(Default)]
pub(super) struct Listing {
    pub(super) group: Option<&'static str>,
    pictures: Option<bool>,
    sorted: Option<(usize, bool)>,
}

struct File<'a> {
    index: usize,
    item: &'a Value,
    cells: [String; 4],
    icon: Icon,
    reason: Option<String>,
}

impl<'a> File<'a> {
    fn new(index: usize, item: &'a Value, check: &share::Check) -> Self {
        let kind = is(item["kind"].as_str().unwrap_or_default());
        let file = item["source"].as_str().and_then(|s| s.rsplit(['/', '\\']).next()).filter(|s| !s.is_empty());
        let (status, reason) = share::file_status(check, item);
        let cells = [file.map_or_else(|| name(item), str::to_owned), kind.words.to_owned(), levels(&item["maps"]), status.to_owned()];
        Self { index, item, cells, icon: kind.icon, reason }
    }

    fn draw(&self, cx: &mut Cx<'_, '_>, read: &Value, cols: &[row::Column<'_>]) {
        let ui = cx.ui;
        let id = format!("share-file-{}", self.index);
        let selected = cx.app.package_document.picked_item.as_deref().is_some_and(|s| self.item["asset"] == s);
        let cells = self.cells.each_ref().map(String::as_str);
        let status = match cells[3] {
            "Original game file" | "Blocked" => Some(Icon::Error),
            "Note" => Some(Icon::Info),
            _ => None,
        };
        let on = row::TableRow::Standard.show_with_icons(ui, &id, [Some(self.icon), status], cols, &cells, selected, cx.focused, None);
        let path = self.item["source"].as_str().unwrap_or_default();
        let why = self.reason.as_deref().unwrap_or(cells[3]);
        let detail = format!("{} on {}. {why}", cells[1], cells[2]);
        tips::last(ui, &Tip::new(cells[0], &detail).note(path));
        if on.clicked {
            open(cx, self.item);
        }
        let mut remove = on.key(ui, Key::Delete);
        if let Some(_menu) = menu::context(ui, &id, &on) {
            if MenuRow::new("share-open", "Open").icon(Icon::Open).does("Opens it where it is edited").show(ui) {
                open(cx, self.item);
            }
            menu::rule(ui);
            remove |= MenuRow::new("share-out", "Take out").icon(Icon::Remove).does("Leaves the file in its folder").danger().show(ui);
        }
        if remove {
            take_out(cx, read, self.index);
        }
    }
}

impl Cards {
    pub(in crate::ui::screens::package) fn sharing(&mut self, cx: &mut Cx<'_, '_>, read: &Value, check: &share::Check) {
        let ui = cx.ui;
        let mut pane = Dock::new(ui, Area::here(ui, cx.room));
        self.find.clone_from(&cx.app.changes_page.find);
        let items = read["items"].as_array().map_or(&[][..], Vec::as_slice);
        let groups = grouped(items, &self.find);
        let list = &mut self.listing;
        let pictures = list.pictures.unwrap_or_else(|| share::count(check) == 0 && share::export_off(check).is_none());
        let current = groups.iter().position(|(g, _)| Some(*g) == list.group).map_or(0, |n| n + 1);
        if current == 0 {
            list.group = None;
        }
        let total: usize = groups.iter().map(|(_, rows)| rows.len()).sum();
        let mut labels = vec![format!("All {total}")];
        labels.extend(groups.iter().map(|(g, rows)| format!("{g} {}", rows.len())));
        let options: Vec<_> = labels.iter().map(String::as_str).collect();
        pane.top(size::PANE_TOOLS, |area| bar::pane_bar(ui, "share-filter", area.width(), size::TOOL, |end, room| match end {
            bar::End::Left => {
                let hints = vec!["Show files of this kind"; options.len()];
                if let Some(n) = tabs::choice(ui, "Kind", &options, &hints, "share-kind", current, room) {
                    list.group = n.checked_sub(1).map(|i| groups[i].0);
                }
            }
            bar::End::Right => {
                let (icon, label) = if pictures { (Icon::List, "As a list") } else { (Icon::Picture, "As pictures") };
                if Tool::new("share-mode", icon, label, "Switch between pictures and file checks").show(ui) {
                    list.pictures = Some(!pictures);
                }
            }
        }));
        if groups.is_empty() {
            let (title, hint) = if items.is_empty() {
                ("No files yet", "Save an edit in this package first")
            } else {
                ("No files match", "Try another name or kind")
            };
            pane.fill(|area| feedback::empty(ui, "share-empty", Icon::Package, title, hint, None, area.size()));
            return;
        }
        if list.pictures.unwrap_or(pictures) {
            pane.rest().scroll(ui, "##sharing-pictures", |column| column.put(|_| self.draw(cx, read)));
            return;
        }
        let [item, kind, levels] = size::SHARING_COLUMNS;
        // Keep the status readable when the pane is docked at the side.
        let scale = (cx.room[0] / (item + kind + 2.0 * levels)).clamp(0.0, 1.0);
        let columns = [
            row::Column { title: "Item", width: (item * scale).floor(), right: false },
            row::Column { title: "Kind", width: (kind * scale).floor(), right: false },
            row::Column { title: "Levels", width: (levels * scale).floor(), right: false },
            row::Column { title: "Sharing", width: 0.0, right: false },
        ];
        if let Some(Some(by)) = pane.top(size::BAND, |_| row::table_head(ui, "share-head", &columns, list.sorted)) {
            row::sort_by(&mut list.sorted, by);
        }
        let mut rows: Vec<_> = groups.into_iter()
            .filter(|(g, _)| list.group.is_none_or(|group| group == *g))
            .flat_map(|(_, rows)| rows)
            .map(|(i, item)| File::new(i, item, check))
            .collect();
        if let Some((by, ascending)) = list.sorted {
            rows.sort_by_cached_key(|row| row.cells[by].to_lowercase());
            if !ascending {
                rows.reverse();
            }
        } else {
            rows.sort_by_key(|row| !matches!(row.cells[3].as_str(), "Original game file" | "Blocked"));
        }
        pane.rest().scroll(ui, "##sharing-files", |column| {
            for file in rows {
                column.put(|_| file.draw(cx, read, &columns));
            }
        });
    }
}
