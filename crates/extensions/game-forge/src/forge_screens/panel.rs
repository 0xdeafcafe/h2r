//! A small window into the real list, including nested pickers. Only read
//! the visible rows so scrolling a large palette has constant cost.
use super::{GuestMemory, Kind, Ordering, ReadGm, Sheet, hub, menu, sheet::Act};
use crate::forge_view::{Panel, PanelRow};
use crate::ui_kit::{lifecycle, picker};

const ROWS: usize = 7;

fn window(total: usize, focus: usize) -> (usize, std::ops::Range<usize>) {
    let focus = focus.min(total.saturating_sub(1));
    let start = focus
        .saturating_sub(ROWS / 2)
        .min(total.saturating_sub(ROWS));
    (focus, start..(start + ROWS).min(total))
}

pub(super) fn sheet(s: &Sheet, focus: Option<usize>) -> Panel {
    let (focus, range) = window(s.rows.len(), focus.unwrap_or(s.focus));
    let tab = (s.kind == Kind::Menu).then(|| {
        let t = menu::tab_of(s);
        (t.label(), t.index(), menu::Tab::ALL.len())
    });
    Panel {
        screen: 0,
        title: s.title.clone(),
        tab,
        focus,
        start: range.start,
        total: s.rows.len(),
        rows: s.rows[range]
            .iter()
            .map(|r| PanelRow {
                label: r.label.clone(),
                value: r.value.clone(),
                enabled: !matches!(r.act, Act::Info),
            })
            .collect(),
        help: if tab.is_none() && !s.body.is_empty() {
            s.body.clone()
        } else {
            s.rows
                .get(focus)
                .and_then(|r| r.description.clone())
                .unwrap_or_default()
        },
    }
}

fn choices(p: &picker::Pick, focus: Option<usize>) -> Panel {
    let (focus, range) = window(p.values.len(), focus.unwrap_or(p.current));
    Panel {
        screen: 0,
        title: p.title.clone(),
        tab: None,
        start: range.start,
        focus,
        total: p.values.len(),
        rows: range
            .map(|i| PanelRow {
                label: p.values[i].clone(),
                value: None,
                enabled: !p.is_blocked(i),
            })
            .collect(),
        help: p.line(focus).to_owned(),
    }
}

pub(super) fn focused(m: &dyn GuestMemory) -> Option<Panel> {
    let h = hub();
    if h.typing.load(Ordering::SeqCst) {
        return None;
    }
    let ch = crate::ui_watch::controller_channel(&ReadGm(m), 0)?;
    let screen = m.u32(ch + crate::ui_watch::ACTIVE).ok()?;
    let focus =
        lifecycle::focused_row_handle(m, ch, screen.checked_add(guest_layout::view::ui::LIST)?)
            .map(|row| usize::from(row as u16));
    let mut panel = if picker::screen() == Some(screen) {
        picker::inspect(|p| Kind::of_screen(p.opener.name).map(|_| choices(p, focus)))??
    } else {
        h.screens
            .iter()
            .find(|s| s.is_up() && s.screen() == Some(screen))?
            .panel(focus)
    };
    panel.screen = screen;
    Some(panel)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_rows_and_help_follow_the_cursor_in_the_nested_picker() {
        let values: Vec<_> = (0..20).map(|i| format!("Piece {i}")).collect();
        let mut p = picker::Pick::new(
            "Objects",
            values.clone(),
            0,
            "",
            std::sync::Arc::new(|_| String::new()),
        )
        .details(values);
        p.blocked = (0..20).map(|i| i == 12).collect();
        let panel = choices(&p, Some(12));
        assert_eq!(panel.help, "Piece 12");
        assert_eq!(panel.rows[3].label, panel.help);
        assert!(!panel.rows[3].enabled);
        assert!(panel.rows[4].enabled);
        assert_eq!(panel.rows.len(), ROWS);
        for size in [(640, 480), (1280, 720), (2560, 1080)] {
            let width = Panel::canvas(size)[0] as f32;
            let point = [
                1. - 100. / width,
                (Panel::TOP + Panel::HEADER + 3.5 * Panel::ROW) / 720.,
            ];
            assert_eq!(panel.hit(point, size).unwrap().0, 12);
            assert!(panel.hit([0.5, point[1]], size).is_none());
            assert!(panel.hit([point[0], 0.1], size).is_none());
        }
        let menu = sheet(
            &menu::sheet(menu::Tab::Options, &Default::default()),
            Some(1),
        );
        assert_eq!(menu.tab, Some(("Options", 0, 5)));
        assert_eq!(menu.rows[1].label, "Tool settings...");
        assert!(menu.help.starts_with("Rotation snap"));
    }

    #[test]
    fn focus_stays_in_a_bounded_window_including_after_a_list_shrinks() {
        assert_eq!(window(0, 1), (0, 0..0));
        assert_eq!(window(3, 19), (2, 0..3));
        assert_eq!(window(200, 0), (0, 0..7));
        assert_eq!(window(200, 52), (52, 49..56));
        assert_eq!(window(200, 199), (199, 193..200));
    }
}
