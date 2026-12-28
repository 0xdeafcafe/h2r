//! Shares the game's icon drawing and PNG reduction between the page and
//! the agent. The original controller art comes from the user's font.
use content::controls::{BUTTONS, SOURCES, Sets};
use font::icons::{self, BUTTON_UNITS, IconChoice, IconSet, KeyLabels};
use image::ImageEncoder;

use crate::app::App;
use crate::app::glyph_set::{self, GameGlyphs};
use crate::app::map_pack::Picture;

pub fn name(unit: usize) -> &'static str {
    let name = BUTTON_UNITS.get(unit).and_then(|(code, _)| glyph_set::name_of(*code)).unwrap_or("Button");
    name.strip_suffix(" button").unwrap_or(name)
}

pub fn missing(sets: &Sets, set: usize, unit: usize) -> bool {
    set.checked_sub(BUTTONS.len())
        .and_then(|i| sets.buttons.get(i))
        .is_some_and(|s| unit < BUTTON_UNITS.len() && s.pictures[unit].is_none() && s.copied[unit].is_none())
}

pub fn picture(sets: &Sets, set: usize, unit: usize, font: Option<&GameGlyphs>, menu: bool) -> Result<Picture, String> {
    let &(code, button) = BUTTON_UNITS.get(unit).ok_or("Choose a button in the grid.")?;
    // The usual menu and HUD sizes when the disc is not open. See
    // docs/platform/input/button-icons.md, "How they are stored".
    let retail = font.and_then(|f| f.cell_picture(code));
    let height = retail.as_ref().map(|p| p.height as u16).unwrap_or(if matches!(unit, 6 | 7 | 14..=17) { 19 } else { 18 });
    let custom = match set.checked_sub(BUTTONS.len()) {
        Some(i) => Some(sets.buttons.get(i).ok_or("Choose a controller in the list.")?),
        None => None,
    };
    let icon = if let Some(png) = custom.and_then(|s| s.pictures[unit].as_deref()) {
        let image = image::load_from_memory_with_format(png, image::ImageFormat::Png)
            .map_err(|_| "Choose a readable PNG picture.")?
            .into_rgba8();
        icons::picture(image.as_raw(), image.width(), image.height(), height)
            .ok_or("The picture disappears at button size. Choose one with larger solid areas.")?
    } else {
        let source = custom.and_then(|s| s.copied[unit].as_deref()).or_else(|| SOURCES.get(set).copied()).unwrap_or("xbox");
        let Ok(IconChoice::Set(style)) = source.parse::<IconChoice>() else {
            return Err("Choose a set to copy the picture from.".into());
        };
        let keys =
            if style == IconSet::Keyboard { crate::control_glyphs::keyboard(menu && custom.is_none()) } else { KeyLabels::new() };
        let Some(icon) = icons::icon(style, button, height, &keys) else {
            return retail.ok_or_else(|| "Open a disc or a maps folder with the game's fonts to see the Xbox picture.".into());
        };
        icon
    };
    Ok(Picture {
        width: u32::from(icon.width),
        height: u32::from(icon.height),
        rgba: icon.pixels.into_iter().flat_map(glyph_set::rgba8).collect(),
    })
}

pub fn preview(app: &App, button: usize, unit: usize) -> Result<Vec<u8>, String> {
    let font = app.controls_glyphs().ok();
    let pic = picture(&app.controls.sets, button, unit, font.as_ref(), false)?;
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&pic.rgba, pic.width, pic.height, image::ExtendedColorType::Rgba8)
        .map_err(|_| "Could not make a PNG of this button.".to_owned())?;
    Ok(png)
}

#[cfg(test)]
mod tests {
    use super::*;
    use content::controls::ButtonSet;
    #[test]
    fn a_package_picture_uses_the_games_native_size_and_colour_depth() {
        let mut set = ButtonSet {
            name: "Arcade".into(),
            device: String::new(),
            mapping: std::array::from_fn(|i| i as u8),
            pictures: Default::default(),
            copied: Default::default(),
        };
        set.pictures[2] = Some(bitmap_edit::encode_png(2, 1, &[201, 22, 7, 255, 201, 22, 7, 255]).unwrap());
        let sets = Sets { buttons: vec![set], ..Default::default() };
        let pic = picture(&sets, BUTTONS.len(), 2, None, false).unwrap();
        assert_eq!((pic.width, pic.height), (36, 18));
        assert_eq!(&pic.rgba[..4], &[204, 17, 0, 255]);
    }

    #[test]
    fn copied_glyphs_use_the_original_drawing_and_missing_ones_need_the_disc() {
        let mut set = ButtonSet {
            name: "Arcade".into(),
            device: String::new(),
            mapping: std::array::from_fn(|i| i as u8),
            pictures: Default::default(),
            copied: Default::default(),
        };
        set.copied[2] = Some("playstation".into());
        let sets = Sets { buttons: vec![set], ..Default::default() };
        let custom = BUTTONS.len();
        assert!(missing(&sets, custom, 1));
        assert!(!missing(&sets, custom, 2));
        assert!(picture(&sets, custom, 1, None, false).is_err());
        assert_eq!(picture(&sets, custom, 2, None, false).unwrap().rgba, picture(&sets, 2, 2, None, false).unwrap().rgba);
        assert!(picture(&sets, custom, 18, None, false).is_err());
        assert!(picture(&sets, custom + 1, 0, None, false).is_err());
    }
}
