//! Commands under the comparison and the destination of a drop.
use super::{App, Ask, Bound, Changes, Cx, Icon, MOVE, OUT, Picked, TAKE_OUT, Tool, bar, counted, size, space};
use crate::ui::kit::button::Button;
use crate::ui::kit::layout::Dock;

impl Changes {
    pub(super) fn redirect(&mut self, cx: &mut Cx<'_, '_>) {
        if let Some((_, keys, _)) = self.drop_to.take() {
            self.answer(cx, Ask::Move(keys));
        }
    }

    pub(super) fn land(&mut self, app: &mut App) {
        let Some((from, keys, to)) = self.drop_to.take() else { return };
        match app.move_rows(&from, &to, &keys) {
            Ok(moved) => {
                let name = app.changes_name(&to);
                app.info(format!("Moved {} to {name}", counted(moved.rows, "change")));
                for (key, why) in moved.left {
                    app.error(format!("{} stays in the original package. {why}", key.word()));
                }
            }
            Err(why) => app.error(why),
        }
    }

    /// Keep a drop reversible until Move is pressed. The standard picker
    /// stays available for changing destination or creating a package.
    pub(super) fn destination(&mut self, cx: &mut Cx<'_, '_>, dock: &mut Dock<'_>) {
        let Some((_, keys, to)) = &self.drop_to else { return };
        let target = cx.app.changes_name(to);
        let label = format!("Move {} to {target}", counted(keys.len(), "change"));
        let ui = cx.ui;
        dock.top(size::toolbar(), |area| {
            bar::ground(ui, area.width(), area.height());
            bar::tools(ui, "changes-drop", area.width(), size::TOOL, |end, _| match end {
            bar::End::Left => {
                if Button::new("changes-drop-confirm", &label, "Moves these changes and records both packages in History")
                    .key(Bound::Own("Return")).show(ui) {
                    self.land(cx.app);
                }
                bar::next(ui);
                if Button::new("changes-drop-other", "Choose another…", "Opens the package picker").key(Bound::Panel(MOVE)).show(ui) {
                    self.redirect(cx);
                }
            }
            bar::End::Right => {
                if Tool::new("changes-drop-cancel", Icon::Close, "Cancel", "Leave the changes where they are").key(Bound::Own("Escape")).show(ui) {
                    self.drop_to = None;
                }
            }
            });
        });
    }

    pub(super) fn subject(&self, cx: &mut Cx<'_, '_>, width: f32) -> Option<Ask> {
        let ui = cx.ui;
        bar::ground(ui, width, size::toolbar());
        let picked = Picked::of(cx);
        let move_to = Button::new("changes-move-to", "Move to…", "Choose another package for the selected changes")
            .icon(Icon::Package).key(Bound::Panel(MOVE)).off(picked.off());
        let out = Button::new("changes-take-out", "Take out", TAKE_OUT).icon(Icon::Delete).key(Bound::Panel(OUT)).off(picked.off());
        let right = move_to.natural(ui) + out.natural(ui) + space::word();
        if width < right + size::TOOL {
            return self.verbs(cx);
        }
        let mut ask = None;
        bar::ends(ui, width, right, |end| match end {
            bar::End::Left => {
                if let Some(n) = cx.app.changes_front() {
                    let held = cx.app.changes_held();
                    let thing = &cx.app.past.holds.things()[n].thing;
                    let subject = cx.app.changes_page.lead().and_then(|key| held.saved(key));
                    let words = if let Some((part, saved)) = subject {
                        let label = saved.row.label.as_deref().filter(|label| *label != part.name.as_str());
                        let field = match saved.lines.as_slice() {
                            [line] if Some(line.words.as_str()) != label => Some(line.words.as_str()),
                            _ => None,
                        };
                        let context = label.into_iter().chain(field).filter(|words| !words.is_empty()).collect::<Vec<_>>().join(" / ");
                        if context.is_empty() { part.name.clone() } else { format!("{} · {context}", part.name) }
                    } else {
                        thing.name.clone()
                    };
                    bar::said(ui, &crate::ui::kit::words::fit(ui, &words, width - right - 2.0 * space::edge()));
                }
            }
            bar::End::Right => {
                if move_to.show(ui) {
                    ask = Some(Ask::Move(picked.keys.clone()));
                }
                bar::next(ui);
                if out.show(ui) {
                    ask = Some(Ask::TakeOut(picked.keys.clone()));
                }
            }
        });
        ask
    }
}
