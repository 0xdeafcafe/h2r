//! Preferences belong to the person. The palette belongs to a complete frame.
//! A click during a frame cannot change the ink underneath its remaining controls.
use std::cell::Cell;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Theme {
    #[default]
    Dark,
    Light,
    System,
}

impl Theme {
    pub const ALL: [Self; 3] = [Self::Dark, Self::Light, Self::System];

    pub const fn key(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
            Self::System => "system",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Dark => "Dark",
            Self::Light => "Light",
            Self::System => "As the computer is set",
        }
    }

    pub(crate) const fn command(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Dark => ("theme-dark", "Dark theme", "Use dark panels and light text in ick"),
            Self::Light => ("theme-light", "Light theme", "Use light panels and dark text in ick"),
            Self::System => ("theme-system", "As the computer is set", "Follow the system theme as it changes"),
        }
    }

    pub fn parse(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.key() == key)
    }

    pub(crate) fn light(self) -> bool {
        self == Self::Light || (self == Self::System && SYSTEM_LIGHT.get())
    }
}

type Save = fn(Theme) -> Result<(), String>;

thread_local! {
    static CHOICE: Cell<Theme> = const { Cell::new(Theme::Dark) };
    static SYSTEM_LIGHT: Cell<bool> = const { Cell::new(false) };
    static LIGHT: Cell<bool> = const { Cell::new(false) };
    static SAVE: Cell<Option<Save>> = const { Cell::new(None) };
    static CAPTURE: Cell<Option<Theme>> = const { Cell::new(None) };
}

pub fn init_theme(choice: Theme, system_light: bool, save: Save) {
    SAVE.set(Some(save));
    CHOICE.set(choice);
    SYSTEM_LIGHT.set(system_light);
    LIGHT.set(choice.light());
}

pub fn choice() -> Theme {
    CHOICE.get()
}

pub fn choose(theme: Theme) -> Result<(), String> {
    if theme != choice() {
        if let Some(save) = SAVE.get() {
            save(theme)?;
        }
        CHOICE.set(theme);
    }
    Ok(())
}

pub fn system_changed(light: bool) {
    SYSTEM_LIGHT.set(light);
}

pub fn is_light() -> bool {
    LIGHT.get()
}

/// A photograph shows the requested choice in the controls, while API
/// reads and saves continue to refer to the person's own preference.
pub(crate) fn shown_choice() -> Theme {
    CAPTURE.get().unwrap_or_else(choice)
}

fn requested() -> bool {
    shown_choice().light()
}

/// Apply changes before NewFrame, never while ImGui has colours pushed.
pub fn refresh(style: &mut dear_imgui_rs::Style) -> bool {
    let light = requested();
    if LIGHT.replace(light) == light {
        return false;
    }
    super::apply(style);
    true
}

/// Set the palette before creating the offscreen context. Restore it on
/// every return path, including a renderer error.
pub(crate) struct Photograph(Option<Theme>, bool);

pub(crate) fn photograph(theme: Theme) -> Photograph {
    Photograph(CAPTURE.replace(Some(theme)), LIGHT.replace(theme.light()))
}

impl Drop for Photograph {
    fn drop(&mut self) {
        CAPTURE.set(self.0);
        LIGHT.set(self.1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_the_computer_only_when_requested() {
        for theme in Theme::ALL {
            assert_eq!(Theme::parse(theme.key()), Some(theme));
        }
        assert_eq!(Theme::parse("blue"), None);
        init_theme(Theme::System, true, |_| Ok(()));
        assert!(is_light());
        system_changed(false);
        assert!(is_light());
        assert!(!requested());
        choose(Theme::Light).unwrap();
        assert!(requested());
        {
            let _shot = photograph(Theme::Dark);
            assert!(!is_light() && !requested());
            assert_eq!(choice(), Theme::Light);
        }
        assert!(is_light());
        init_theme(Theme::Dark, false, |_| Err("disk full".into()));
        assert!(choose(Theme::Light).is_err());
        assert_eq!(choice(), Theme::Dark);
        SAVE.set(None);
    }
}
