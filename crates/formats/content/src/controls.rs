//! Package-owned pointer pictures and controller prompts. Original Xbox
//! units remain in strings. Indices below follow U+E100 through U+E111.
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub mod bake;

pub const CURSORS: [&str; 2] = ["Human", "Covenant"];
pub const BUTTONS: [&str; 6] = [
    "Xbox", "Xbox 360", "PlayStation", "Keyboard and mouse", "Apple TV remote", "Steam Controller",
];
pub const SOURCES: [&str; 6] = ["xbox", "xbox360", "playstation", "keyboard", "remote", "steam"];

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sets {
    pub cursors: Vec<CursorSet>,
    pub buttons: Vec<ButtonSet>,
    pub headset: Option<Headset>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CursorSet {
    pub name: String,
    /// Two 128 by 128 PNGs. Never store a disc texture here.
    pub rest: Vec<u8>,
    pub pressed: Vec<u8>,
    pub size: u32,
    pub hot: [[u32; 2]; 2],
    pub same: bool,
    pub spartan: bool,
    pub elite: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ButtonSet {
    pub name: String,
    /// An empty name keeps the set available for editing without activating it.
    pub device: String,
    pub mapping: [u8; 18],
    pub pictures: [Option<Vec<u8>>; 18],
    /// Inherited pictures refer to a built-in set, never to another package.
    pub copied: [Option<String>; 18],
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Headset {
    pub picture: bool,
    pub colour: [u8; 3],
    pub cursor_deg: f32,
    pub dominant_left: bool,
    pub ray_width_m: f32,
    pub distance_m: f32,
    pub width_m: f32,
}

impl Default for Headset {
    fn default() -> Self {
        Self {
            picture: true, colour: [115, 217, 255], cursor_deg: 0.8, dominant_left: false,
            ray_width_m: 0.004, distance_m: 2.0, width_m: 1.6,
        }
    }
}

impl Headset {
    pub fn validate(&self) -> Result<(), String> {
        for (v, min, max, label) in [
            (self.cursor_deg, 0.1, 10.0, "Cursor size in degrees"),
            (self.ray_width_m, 0.0005, 0.03, "Laser thickness in metres"),
            (self.distance_m, 0.5, 6.0, "Panel distance in metres"),
            (self.width_m, 0.4, 6.0, "Panel width in metres"),
        ] {
            if !(min..=max).contains(&v) {
                return Err(format!("{label} must be between {min} and {max}."));
            }
        }
        Ok(())
    }
}

pub fn compatible(a: usize, b: usize) -> bool {
    a < 18 && b < 18 && matches!(a, 14 | 15) == matches!(b, 14 | 15)
}

impl ButtonSet {
    pub fn assign(&mut self, unit: usize, physical: u8) -> Result<(), String> {
        if !compatible(unit, physical as usize) {
            return Err("Pair a stick with the other stick. Its click can swap with a button or trigger.".into());
        }
        let other = self.mapping.iter().position(|v| *v == physical)
            .ok_or("Reset the controller layout before assigning a button.")?;
        self.mapping.swap(unit, other);
        Ok(())
    }

    pub fn validate(&self) -> Result<(), String> {
        let mut used = [false; 18];
        for (i, &p) in self.mapping.iter().enumerate() {
            if !compatible(i, p as usize) || std::mem::replace(&mut used[p as usize], true) {
                return Err("Give each control one different, compatible button, trigger or stick.".into());
            }
            if let Some(source) = &self.copied[i] {
                if self.pictures[i].is_some() || !SOURCES.contains(&source.as_str()) {
                    return Err("Choose either a picture or one of the built-in sets for each control.".into());
                }
            }
            if let Some(bytes) = &self.pictures[i] {
                check_button(bytes)?;
            }
        }
        if self.device.len() > 256 || self.device.chars().any(char::is_control) || self.device.trim() != self.device {
            return Err("Use the controller name as it appears in the device list.".into());
        }
        Ok(())
    }
}

fn check_button(bytes: &[u8]) -> Result<(), String> {
    let bad = "Choose a readable colour PNG with transparency.";
    if bytes.len() > 1024 * 1024 {
        return Err("Choose a button picture smaller than 1 MB.".into());
    }
    let mut r = png::Decoder::new(std::io::Cursor::new(bytes)).read_info().map_err(|_| bad)?;
    let info = r.info();
    if info.width > 512 || info.height > 512 {
        return Err("Use a picture up to 512 pixels wide and high.".into());
    }
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return Err(bad.into());
    }
    let mut pixels = vec![0; r.output_buffer_size().ok_or(bad)?];
    r.next_frame(&mut pixels).map_err(|_| bad)?;
    if pixels.chunks_exact(4).all(|p| p[3] == 0) {
        return Err("The button picture is completely transparent.".into());
    }
    Ok(())
}

pub fn check_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name.trim() != name || name.chars().count() > 64
        || name.chars().any(char::is_control) {
        return Err("Give the set a name of 1 to 64 characters without spaces at either end.".into());
    }
    Ok(())
}

impl Sets {
    pub fn validate(&self) -> Result<(), String> {
        for (built, names) in [
            (&CURSORS[..], self.cursors.iter().map(|s| &s.name).collect::<Vec<_>>()),
            (&BUTTONS[..], self.buttons.iter().map(|s| &s.name).collect::<Vec<_>>()),
        ] {
            let mut used: BTreeSet<_> = built.iter().map(|s| s.to_lowercase()).collect();
            for name in names {
                check_name(name)?;
                if !used.insert(name.to_lowercase()) {
                    return Err(format!("A set called {name} already exists. Choose another name."));
                }
            }
        }
        let mut taken = [false; 2];
        for set in &self.cursors {
            for (slot, assigned) in taken.iter_mut().zip([set.spartan, set.elite]) {
                if *slot && assigned {
                    return Err("Choose one cursor set per character.".into());
                }
                *slot |= assigned;
            }
            for pressed in [false, true] {
                bake::check(set, pressed)?;
            }
        }
        let mut devices = BTreeSet::new();
        let mut files = 0;
        for set in &self.buttons {
            set.validate()?;
            if !set.device.is_empty() && !devices.insert(set.device.to_lowercase()) {
                return Err(format!("Choose just one button set for {}.", set.device));
            }
            files += set.pictures.iter().flatten().count();
        }
        if files > 255 {
            return Err("Use at most 255 custom button pictures in the package.".into());
        }
        if let Some(headset) = self.headset {
            headset.validate()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn assignment_swaps_a_pair_and_rejects_an_axis_without_changing_it() {
        let mut pad = ButtonSet {
            name: "Arcade".into(), device: "Test Pad".into(),
            mapping: std::array::from_fn(|i| i as u8),
            pictures: Default::default(), copied: Default::default(),
        };
        pad.assign(0, 1).unwrap();
        assert_eq!(&pad.mapping[..2], &[1, 0]);
        assert!(pad.assign(0, 14).is_err());
        pad.assign(1, 7).unwrap();
        assert_eq!(pad.mapping[7], 0);
        let doc = Sets { buttons: vec![pad], ..Default::default() };
        doc.validate().unwrap();
        let bytes = serde_json::to_vec(&doc).unwrap();
        assert_eq!(doc, serde_json::from_slice::<Sets>(&bytes).unwrap());
    }
}
