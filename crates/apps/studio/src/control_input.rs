//! Host services for the Cursors and buttons page.

use std::path::PathBuf;

use crate::App;

pub(crate) const MAKE_OFF: Option<&'static str> = if cfg!(feature = "native") {
    None
} else {
    Some("Open Studio on the desktop to make a picture with AI")
};

#[cfg(feature = "native")]
pub(crate) fn choose(_: &mut App) -> Option<PathBuf> {
    crate::ui::file_dialog::FileDialog::new()
        .set_title("Replace picture")
        .add_filter("Pictures", &crate::app::picture_files::KINDS)
        .pick_file()
}

#[cfg(not(feature = "native"))]
pub(crate) fn choose(app: &mut App) -> Option<PathBuf> {
    app.ask_picture("controls-replace");
    app.pictures.control = Some(Destination::current(app));
    None
}

#[cfg(feature = "native")]
pub(crate) fn picked(_: &mut App) -> Option<Vec<u8>> {
    None
}

#[cfg(not(feature = "native"))]
pub(crate) fn picked(app: &mut App) -> Option<Vec<u8>> {
    let (_, bytes) = app.take_picture("controls-replace")?;
    if app.pictures.control.take() != Some(Destination::current(app)) {
        app.controls.error = Some("The selection changed. Choose the picture again.".into());
        return None;
    }
    Some(bytes)
}

#[cfg(not(feature = "native"))]
pub(crate) fn make(_: &mut App) -> Result<(), String> {
    Err(MAKE_OFF.unwrap_or_default().into())
}

/// Only a matching destination can take a picture back from Make. Keep
/// names rather than row numbers, which change when a set is removed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Destination {
    package: String,
    set: String,
    part: String,
    button: bool,
}

impl Destination {
    fn current(app: &App) -> Self {
        use crate::app::controls::{View, glyphs};

        let desk = &app.controls;
        let button = matches!(desk.view, View::Buttons);
        let (set, part) = if button {
            (desk.button_names().get(desk.button).cloned().unwrap_or_default(), glyphs::name(desk.unit))
        } else {
            (desk.cursor_set().name.clone(), if desk.pressed { "Pressed" } else { "Rest" })
        };
        Self {
            package: app.patch_package(None),
            set,
            part: part.into(),
            button,
        }
    }

    pub(crate) fn label(&self) -> String {
        format!("{} · {}", self.set, self.part)
    }

    #[cfg(feature = "native")]
    pub(crate) fn keep(&self, app: &mut App, png: &[u8]) -> Result<(), String> {
        if *self != Self::current(app) {
            return Err(format!("Select {} in {} again before keeping this picture.", self.label(), self.package));
        }
        app.controls_import(png)?;
        app.open_page("controls")
    }
}

#[cfg(feature = "native")]
pub(crate) fn make(app: &mut App) -> Result<(), String> {
    let target = Destination::current(app);
    let subject = if target.button {
        format!("an original controller button for {}. Use simple shapes and no brand marks", target.part)
    } else {
        format!("an original menu cursor in its {} state. Put its tip near the top left", target.part.to_lowercase())
    };
    // This opens a local draft. No pixels are attached or sent, and only
    // the owner's explicit Make and Keep commands start and import a run.
    app.make_picture_open(None, false)?;
    let draft = app.maker.ui.picture.as_mut().ok_or("Could not open the picture maker")?;
    draft.notes = format!("Draw {subject}. Use a transparent background.");
    draft.size = Some((128, 128));
    draft.control = Some(target);
    Ok(())
}

#[cfg(feature = "native")]
pub(crate) fn sample() -> Result<(), String> {
    // Pads::feed samples the controllers before Dear ImGui sees them.
    Ok(())
}

#[cfg(all(not(feature = "native"), not(target_arch = "wasm32")))]
pub(crate) fn sample() -> Result<(), String> {
    Err("Open Studio in a window to use a controller".into())
}

#[cfg(all(not(feature = "native"), target_arch = "wasm32"))]
pub(crate) fn sample() -> Result<(), String> {
    use input::host::{HostButton, HostPad, HostPadId, HostPadState};
    use wasm_bindgen::JsCast;
    use web_sys::{Gamepad, GamepadButton, GamepadMappingType};

    let pads = web_sys::window()
        .ok_or("Open Studio in a browser window to use a controller")?
        .navigator()
        .get_gamepads()
        .map_err(|_| "Allow access to controllers in this browser")?;
    let mut samples = Vec::new();
    for item in pads.iter() {
        let Some(pad) = item.dyn_ref::<Gamepad>().filter(|p| p.connected()) else { continue };
        if pad.mapping() != GamepadMappingType::Standard {
            continue;
        }
        let buttons = pad.buttons();
        let axes = pad.axes();
        let button = |index| buttons.get(index).dyn_into::<GamepadButton>().ok();
        let trigger = |index| button(index).map_or(0.0, |b| b.value() as f32);
        let axis = |index| axes.get(index).as_f64().unwrap_or_default() as f32;
        let mut state = HostPadState {
            left_trigger: trigger(6),
            right_trigger: trigger(7),
            left_stick: (axis(0), -axis(1)),
            right_stick: (axis(2), -axis(3)),
            ..HostPadState::default()
        };
        // The browser's standard gamepad order has analogue triggers
        // between the bumpers and Back, unlike HostButton.
        for (host, index) in HostButton::ALL.into_iter().zip((0..6).chain(8..16)) {
            state.buttons.set(host, button(index).is_some_and(|b| b.pressed()));
        }
        samples.push(HostPad {
            id: HostPadId(u64::from(pad.index())),
            name: pad.id(),
            state,
            physical: true,
            supports_rumble: false,
        });
    }
    if samples.is_empty() && pads.iter().any(|v| v.dyn_ref::<Gamepad>().is_some_and(|p| p.connected())) {
        return Err("Use a controller with a standard layout or open Studio on the desktop".into());
    }
    input::control_sets::observe(&samples);
    Ok(())
}
