//! One chase camera per map. Only map load and edit notices read the tag.
//! The camera copies the validated settings once per frame.
use crate::map_tags::{Entry, Read, select};
use map::{FourCC, build::Block};
use std::sync::{LazyLock, Mutex};
use tags::defs::{self, Defs, StructDef, Val};

pub(crate) const GROUP: u32 = u32::from_be_bytes(pogo::CAMERA_GROUP);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraSettings {
    pub boom: f32,
    pub rise: f32,
    pub ease_out: f32,
    pub pull: f32,
    pub small_pull: f32,
    pub reach_rate: f32,
    pub dip: f32,
    pub dip_recover: f32,
}

fn definition() -> &'static StructDef {
    Defs::builtin()
        .group(FourCC(GROUP.to_be_bytes()))
        .expect("pgcm definition")
}

impl CameraSettings {
    fn from_record(record: &defs::Record) -> Result<Self, String> {
        let field = |name: &str| {
            let Some(Val::Float(value)) = record.get(name) else {
                return Err(format!("pgcm: missing float {name}"));
            };
            let range = definition()
                .field(name)
                .and_then(|f| f.range.as_ref())
                .expect("bounded pgcm field");
            // Compare in the tag's precision, including a stored minimum of 0.01.
            if !value.is_finite()
                || range.min.is_some_and(|min| *value < min as f32)
                || range.max.is_some_and(|max| *value > max as f32)
            {
                return Err(format!("pgcm: {name} is out of range ({value})"));
            }
            Ok(*value)
        };
        Ok(Self {
            boom: field("boom")?,
            rise: field("rise")?,
            ease_out: field("ease_out")?,
            pull: field("pull")?,
            small_pull: field("small_pull")?,
            reach_rate: field("reach_rate")?,
            dip: field("dip")?,
            dip_recover: field("dip_recover")?,
        })
    }

    fn read(read: Read<'_>, entry: Entry) -> Result<Self, String> {
        let def = definition();
        let mut bytes = vec![0; def.size as usize];
        if entry.size < def.size || !read(entry.address, &mut bytes) {
            return Err(format!(
                "pgcm {:#010x}: expected {} readable bytes",
                entry.datum, def.size
            ));
        }
        let record = defs::from_built(def, &Block::new(bytes)).map_err(|e| e.to_string())?;
        Self::from_record(&record)
    }

    pub fn max_reach(self) -> f32 {
        1.0 + self.pull
    }
}

impl Default for CameraSettings {
    fn default() -> Self {
        static DEFAULT: LazyLock<CameraSettings> = LazyLock::new(|| {
            CameraSettings::from_record(&defs::default_record(definition()))
                .expect("valid pgcm defaults")
        });
        *DEFAULT
    }
}

#[derive(Default)]
struct Profile {
    selected: Option<u32>,
    settings: Option<CameraSettings>,
}

impl Profile {
    fn load(read: Read<'_>, entry: Option<Entry>) -> Self {
        let mut profile = Self {
            selected: entry.map(|e| e.datum),
            settings: None,
        };
        if let Some(tag) = entry {
            profile.update(read, tag);
        }
        profile
    }

    fn update(&mut self, read: Read<'_>, tag: Entry) {
        if self.selected != Some(tag.datum) {
            return;
        }
        match CameraSettings::read(read, tag) {
            Ok(settings) => self.settings = Some(settings),
            Err(e) => logging::warn!(target: "pogo", "camera tag {:#010x} ignored: {e}", tag.datum),
        }
    }
}

static ACTIVE: Mutex<Profile> = Mutex::new(Profile {
    selected: None,
    settings: None,
});

pub fn current() -> CameraSettings {
    ACTIVE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .settings
        .unwrap_or_default()
}

pub(crate) fn install(mem: &dyn guest_layout::GuestMemory) {
    let read = |at, out: &mut [u8]| mem.read(at, out).is_ok();
    let next = match select(&read, [GROUP]) {
        Ok(([tag], problems)) => {
            for problem in problems {
                logging::warn!(target: "pogo", "{problem}");
            }
            Profile::load(&read, tag)
        }
        Err(e) => {
            logging::warn!(target: "pogo", "camera tag lookup: {e}");
            Profile::default()
        }
    };
    *ACTIVE.lock().unwrap_or_else(|e| e.into_inner()) = next;
}

pub(crate) fn written(read: Read<'_>, tag: Entry) {
    ACTIVE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .update(read, tag);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_definition_is_the_layout() {
        let def = definition();
        assert_eq!(def.size, 32);
        assert_eq!(def.fields.len(), 8);
        let mut bytes = Vec::new();
        for (i, (name, value)) in [
            ("boom", 1.85f32),
            ("rise", 0.13),
            ("ease_out", 1.6),
            ("pull", 0.45),
            ("small_pull", 0.4),
            ("reach_rate", 1.2),
            ("dip", 0.09),
            ("dip_recover", 0.3),
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(def.field(name).unwrap().offset as usize, 4 * i);
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        let record = defs::from_built(def, &Block::new(bytes)).unwrap();
        assert_eq!(
            CameraSettings::from_record(&record).unwrap(),
            CameraSettings::default()
        );
        for f in &def.fields {
            let range = f.range.as_ref().unwrap();
            for bound in [range.min.unwrap(), range.max.unwrap()] {
                let mut edge = record.clone();
                *edge.get_mut(&f.name).unwrap() = Val::Float(bound as f32);
                CameraSettings::from_record(&edge).unwrap();
            }
            for bad in [f32::INFINITY, f32::NAN, -1.0, 1000.0] {
                let mut invalid = record.clone();
                *invalid.get_mut(&f.name).unwrap() = Val::Float(bad);
                assert!(
                    CameraSettings::from_record(&invalid)
                        .unwrap_err()
                        .contains(&f.name)
                );
            }
        }
    }

    #[test]
    fn edits_keep_the_selected_camera_and_a_new_map_resets_it() {
        let entry = Entry {
            datum: 7,
            address: 0x4000,
            size: 32,
        };
        let read = |boom: f32| {
            move |addr, out: &mut [u8]| {
                assert_eq!(addr, 0x4000);
                for (dst, f) in out
                    .chunks_exact_mut(4)
                    .zip([boom, 0.13, 1.6, 0.45, 0.4, 1.2, 0.09, 0.3])
                {
                    dst.copy_from_slice(&f.to_le_bytes());
                }
                true
            }
        };
        let mut p = Profile::load(&read(0.0), Some(entry));
        assert_eq!(p.settings, None);
        p.update(&read(2.1), entry);
        assert_eq!(p.settings.unwrap().boom, 2.1);
        p.update(&read(1.0), Entry { datum: 8, ..entry });
        p.update(&read(f32::NAN), entry);
        p.update(&read(3.0), Entry { size: 31, ..entry });
        assert_eq!(p.settings.unwrap().boom, 2.1);
        p.update(&read(1.85), entry);
        assert_eq!(p.settings.unwrap(), CameraSettings::default());
        let mut empty = Profile::load(&read(2.1), None);
        empty.update(&read(2.1), entry);
        assert_eq!(empty.settings, None);
    }
}
