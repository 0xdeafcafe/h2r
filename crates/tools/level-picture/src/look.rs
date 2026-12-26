//! How a level looks: the values a client gives and a frame is drawn
//! by. Its JSON is `level.look`'s params (docs/apps/studio/level-view.md).

use level_frame::Sun;
use scenario_edit::native_view::Lighting as View;
use serde::{Deserialize, Serialize};
use sky_clouds::SkyClouds;

/// A field left out is its default: the game's picture with every layer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LevelLook {
    #[serde(with = "SunJson")]
    pub sun: Sun,
    /// The sun's strength, 1 the tag's.
    pub sun_scale: f32,
    /// Toward an edited sky tag's sun; the open map's without it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tag_sun: Option<[f32; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clouds: Option<SkyClouds>,
    /// The Lighting row: Dynamic, or Retail.
    pub dynamic: bool,
    /// The Lighting look, by its id.
    #[serde(with = "view_id")]
    pub view: View,
    /// The layers drawn.
    pub world: bool,
    pub transparent: bool,
    pub objects: bool,
    pub fog: bool,
    /// The sky model, for a caller that has it among its layers, and the sky
    /// a dressing has ([`crate::dress`]).
    #[serde(skip_serializing_if = "Clone::clone")]
    pub sky: bool,
}

impl Default for LevelLook {
    fn default() -> Self {
        Self {
            sun: Sun::Own,
            sun_scale: 1.0,
            tag_sun: None,
            clouds: None,
            dynamic: true,
            view: View::Game,
            world: true,
            transparent: true,
            objects: true,
            fog: true,
            sky: true,
        }
    }
}

impl LevelLook {
    /// Whether a frame can be drawn by it, or why not.
    pub fn check(&self) -> Result<(), String> {
        let sun = match self.sun {
            Sun::Own => [0.0, 0.0],
            Sun::Hour(h) => [h, 0.0],
            Sun::Angles(a) => a,
        };
        let finite = sun
            .iter()
            .chain([&self.sun_scale])
            .chain(self.tag_sun.iter().flatten())
            .all(|v| v.is_finite());
        if !finite {
            return Err("the sun is not finite".into());
        }
        match &self.clouds {
            Some(clouds) => clouds.check().map_err(|e| format!("clouds: {e}")),
            None => Ok(()),
        }
    }

    pub(crate) fn lighting(&self) -> native_render::Lighting {
        if self.dynamic {
            native_render::Lighting::Dynamic
        } else {
            native_render::Lighting::Retail
        }
    }
}

/// [`Sun`] as JSON: `"own"`, `{"hour": 12.0}` (noon 12) or
/// `{"angles": [yaw, pitch]}` in degrees.
#[derive(Serialize, Deserialize)]
#[serde(remote = "Sun", rename_all = "snake_case")]
enum SunJson {
    Own,
    Hour(f32),
    Angles([f32; 2]),
}

mod view_id {
    use serde::{Deserialize as _, Deserializer, Serializer, de::Error as _};

    use super::View;

    pub fn serialize<S: Serializer>(view: &View, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(view.id())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<View, D::Error> {
        let id = String::deserialize(d)?;
        View::from_id(&id)
            .ok_or_else(|| D::Error::custom(format!("no Lighting look is named {id:?}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_look_left_out_is_the_games_picture_with_every_layer() {
        let look: LevelLook = serde_json::from_str("{}").unwrap();
        assert_eq!(look, LevelLook::default());
        assert!(look.world && look.objects && look.sky && look.dynamic);
        assert_eq!((look.sun, look.view), (Sun::Own, View::Game));
    }

    #[test]
    fn a_look_crosses_the_wire_whole() {
        for sun in [Sun::Own, Sun::Hour(6.5), Sun::Angles([30.0, 10.0])] {
            let look = LevelLook {
                sun,
                tag_sun: Some([0.0, 0.0, 1.0]),
                view: View::Flat,
                objects: false,
                sky: false,
                ..Default::default()
            };
            let sent = serde_json::to_string(&look).unwrap();
            assert_eq!(serde_json::from_str::<LevelLook>(&sent).unwrap(), look);
        }
        let look: LevelLook =
            serde_json::from_str(r#"{"sun":{"hour":6.5},"view":"lightmap"}"#).unwrap();
        assert_eq!((look.sun, look.view), (Sun::Hour(6.5), View::LightmapOnly));
    }

    #[test]
    fn a_look_no_renderer_has_is_refused() {
        for bad in [r#"{"view":"sepia"}"#, r#"{"suns":1}"#] {
            assert!(serde_json::from_str::<LevelLook>(bad).is_err(), "{bad}");
        }
        assert!(LevelLook::default().check().is_ok());
        for bad in [
            LevelLook { sun_scale: f32::NAN, ..Default::default() },
            LevelLook { sun: Sun::Hour(f32::INFINITY), ..Default::default() },
            LevelLook { tag_sun: Some([f32::NAN; 3]), ..Default::default() },
        ] {
            assert!(bad.check().is_err(), "{bad:?}");
        }
    }
}
