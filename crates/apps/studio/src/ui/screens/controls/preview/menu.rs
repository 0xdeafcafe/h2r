//! An independent instance of the same live Quick options page that the
//! Menus editor walks. Hit testing uses the drawn widgets, including edits.

use dear_imgui_rs::Key;

use crate::app::App;
use crate::app::screen_kit::ui_kit::{input::Input, picker};
use crate::app::ui_screens::{Pick, UiScreens};

#[derive(Default)]
pub(crate) struct Menu {
    screens: UiScreens,
    values: Option<(picker::Pick, Box<UiScreens>)>,
    focus: Option<[f32; 2]>,
}

fn row(id: &str) -> Option<usize> {
    id.strip_prefix("row.")?.split('.').next()?.parse().ok()
}

fn point(page: &mut UiScreens, at: [f32; 2]) -> Option<usize> {
    let to = row(&page.widget_at(at)?)?;
    let from = row(page.shot()?.view.as_ref()?.focus.as_deref()?)?;
    let direction = if to > from { Input::Down } else { Input::Up };
    for _ in 0..from.abs_diff(to) {
        page.press(direction);
    }
    Some(to)
}

impl Menu {
    pub(crate) fn focus(&self) -> Option<[f32; 2]> {
        self.focus
    }

    pub(crate) fn draw(&mut self, app: &mut App, aim: Option<[f32; 2]>, input: Option<Key>) -> Result<(u64, &[u8]), String> {
        if self.screens.pick.is_none() {
            app.sync_ui_disc();
        }
        self.screens.use_source_of(&app.ui_screens);
        self.frame(aim, input)
    }

    fn frame(&mut self, aim: Option<[f32; 2]>, input: Option<Key>) -> Result<(u64, &[u8]), String> {
        if self.screens.pick.is_none() {
            let pick = Pick::Native { screen: "variant-quick".into(), state: "focus-0".into() };
            self.screens.select(pick).map_err(|_| "Quick options could not open.")?;
        }
        // The game's picker has a single offer. Leave any open offer on
        // the Menus page intact across the sample's input and drawing.
        let restore = (self.values.is_some() || input.is_some()).then(picker::current).flatten();
        if let Some((pick, _)) = &self.values {
            picker::offer_list(pick.clone());
        }
        let result = self.present(aim, input);
        if let Some(pick) = restore {
            picker::offer_list(pick);
        }
        result
    }

    fn present(&mut self, aim: Option<[f32; 2]>, input: Option<Key>) -> Result<(u64, &[u8]), String> {
        let open = self.values.is_some();
        let page = self.values.as_mut().map_or(&mut self.screens, |(_, page)| page.as_mut());
        let hit = aim.and_then(|at| point(page, at));
        match input {
            Some(Key::DownArrow) => { page.press(Input::Down); }
            Some(Key::UpArrow) => { page.press(Input::Up); }
            Some(Key::Escape) => self.values = None,
            Some(Key::LeftArrow | Key::RightArrow) if open => {
                page.press(if input == Some(Key::LeftArrow) { Input::Up } else { Input::Down });
            }
            Some(Key::Space | Key::Enter | Key::LeftArrow | Key::RightArrow) if aim.is_none() || hit.is_some() => {
                if let Some((pick, page)) = self.values.take() {
                    if let Some(i) = page.spec().map(|s| s.focus).filter(|i| *i < pick.values.len()) {
                        (pick.set)(i);
                        self.screens.redraw_edits();
                    }
                } else if self.screens.press(Input::A).is_some_and(|s| s.contains(picker::NAME))
                    && let Some(pick) = picker::current()
                {
                    if matches!(input, Some(Key::LeftArrow | Key::RightArrow)) {
                        let n = pick.values.len();
                        let step = if input == Some(Key::LeftArrow) { n - 1 } else { 1 };
                        (pick.set)((pick.current + step) % n);
                        self.screens.redraw_edits();
                    } else {
                        let mut page = Box::<UiScreens>::default();
                        page.use_source_of(&self.screens);
                        page.offer = Some((pick.title.clone(), pick.values.clone()));
                        let selected = Pick::Native { screen: picker::NAME.into(), state: "focus-0".into() };
                        page.select(selected).map_err(|_| "The choices could not open.")?;
                        picker::offer_list(pick.clone());
                        for _ in 0..pick.current {
                            page.press(Input::Down);
                        }
                        self.values = Some((pick, page));
                    }
                }
            }
            _ => {}
        }
        let picker = u64::from(self.values.is_some());
        let page = self.values.as_mut().map_or(&mut self.screens, |(_, page)| page.as_mut());
        let why = if page.waiting() { "Reading Quick options…" } else { "Quick options could not be drawn." };
        let shot = page.shot().ok_or(why)?;
        self.focus = shot.view.as_ref().and_then(|view| {
            let widget = view.widget(&format!("{}.label", view.focus.as_deref()?))?;
            let [x, y, w, h] = widget.pixels().map(|n| n as f32);
            Some([x + w * 0.5, y + h * 0.5])
        });
        Ok((shot.rev * 2 + picker, &shot.canvas.rgba))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_options_follows_the_keyboard_and_the_pointer_on_the_same_page() {
        let mut menu = Menu::default();
        let first = menu.frame(None, None).unwrap().1.to_vec();
        let aim = menu.focus().unwrap();
        let second = menu.frame(None, Some(Key::DownArrow)).unwrap().1.to_vec();
        assert_ne!(first, second);
        assert!(menu.focus().unwrap()[1] > aim[1]);
        assert_eq!(menu.frame(Some(aim), None).unwrap().1, first.as_slice());
        assert_eq!(menu.focus(), Some(aim));
        menu.frame(Some(aim), Some(Key::Enter)).unwrap();
        assert!(menu.values.is_some());
        menu.frame(None, Some(Key::Escape)).unwrap();
        assert!(menu.values.is_none());
        assert_eq!(menu.frame(None, None).unwrap().1, first.as_slice());
    }
}
