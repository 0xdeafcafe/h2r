//! Settings read from the level's sound headers and playback rows. No samples
//! are loaded to pick a reference format.
use map::FourCC;
use serde::Serialize;
use sound_edit::{GameFormat, SoundKind, Target};
use tags::repo::TagKey;
use tags::sound::{Compression, Encoding, SoundHeader};

use super::super::App;
use super::edit::Edit;
use super::play::{CLASS_FAR, CLASS_NEAR, class_reach};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct KindDefaults {
    pub kind: SoundKind,
    pub reference: String,
    pub class: String,
    pub distance: Option<[f64; 2]>,
    pub pitch_cents: Option<[i16; 2]>,
    pub volume_db: Option<[f64; 2]>,
    pub rate: Option<u32>,
    pub encoding: String,
    pub compression: String,
    pub format: Option<GameFormat>,
}

fn writable(header: &SoundHeader) -> Option<GameFormat> {
    let channels = match (header.compression, header.encoding) {
        (Compression::XboxAdpcm, Encoding::Mono) => 1,
        (Compression::XboxAdpcm, Encoding::Stereo) => 2,
        _ => return None,
    };
    Some(GameFormat { channels, rate: header.sample_rate.hz()? })
}

fn reference_rank(kind: SoundKind, header: &SoundHeader) -> Option<(bool, usize)> {
    let class = ::workspace::import::class_name(header.class)?;
    let position = kind.classes().iter().position(|name| *name == class)?;
    Some((writable(header).is_none(), position))
}

fn reach(
    class: Option<[f64; 2]>,
    flags: u16,
    own: Option<[f32; 2]>,
) -> Option<[f64; 2]> {
    let distance = |flag, i: usize| {
        if flags & flag != 0 {
            class.map(|c| c[i])
        } else {
            own.map(|value| f64::from(value[i]))
        }
    };
    Some([distance(CLASS_NEAR, 0)?, distance(CLASS_FAR, 1)?])
}

impl App {
    /// Finds a sound in the open level of this kind. An explicit reference
    /// must be one of the kind's classes. Otherwise prefer a writable format,
    /// then the first class listed for the kind and the first path by name.
    pub fn mix_kind_defaults(
        &mut self,
        kind: SoundKind,
        reference: Option<&str>,
    ) -> Result<KindDefaults, String> {
        self.sync_tags();
        let wanted = reference.map(|path| path.strip_prefix("snd!:").unwrap_or(path).replace('/', "\\"));
        let headers = self.sound_headers().map_err(|why| why.to_string())?;
        let (id, name, header) = headers
            .into_iter()
            .filter(|(_, path, _)| wanted.as_ref().is_none_or(|want| path.eq_ignore_ascii_case(want)))
            .filter_map(|row| reference_rank(kind, &row.2).map(|rank| (rank, row)))
            .min_by(|(a, (_, left, _)), (b, (_, right, _))| a.cmp(b).then_with(|| left.cmp(right)))
            .map(|(_, row)| row)
            .ok_or_else(|| format!("This level has no matching reference sound of class {}", kind.classes().join(", ")))?;
        let info = self.sound_info(id).map_err(|why| why.to_string())?;
        let playback = info.playback;
        let volume_db = playback.map(|p| {
            let low = f64::from(p.gain_db);
            [low, low + f64::from(p.gain_range_db)]
        });
        Ok(KindDefaults {
            kind,
            reference: name,
            class: ::workspace::import::class_name(header.class)
                .ok_or("The reference has no named sound class")?.to_owned(),
            distance: reach(
                class_reach(self.shown_tags(), header.class),
                header.flags,
                playback.map(|p| p.distance),
            ),
            pitch_cents: playback.map(|p| p.pitch_cents),
            volume_db,
            rate: header.sample_rate.hz(),
            encoding: info.encoding,
            compression: info.compression,
            format: writable(&header),
        })
    }

    /// Apply a reference's class, distances, variation and writable format
    /// to the current destination in one undoable edit.
    pub fn mix_use_kind(
        &mut self,
        id: u64,
        defaults: &KindDefaults,
        format: Option<GameFormat>,
    ) -> Result<(), String> {
        let mix = self.mixes.get(id)?;
        let mut target = mix.project().target.clone().unwrap_or_else(|| Target::new(&mix.new_path()));
        target.kind = Some(defaults.kind);
        target.class = Some(defaults.class.clone());
        // Equal distances in a class are meaningful, but are left to the
        // class flags rather than written as a custom attenuation ramp.
        target.distance = defaults.distance.filter(|[near, far]| near < far);
        target.pitch_cents = defaults.pitch_cents;
        target.volume_db = defaults.volume_db;
        target.format = Some(format.or(defaults.format).ok_or_else(|| format!(
            "Studio cannot write {} {}. Choose an Xbox ADPCM format or another reference sound",
            defaults.encoding, defaults.compression
        ))?);
        self.mix_edit(id, Edit::Target(Some(target)), None).map(drop)
    }

    /// Set which labels Save writes as takes from the destination take on.
    pub fn mix_game_labels(&mut self, id: u64, labels: Vec<u64>) -> Result<(), String> {
        let mix = self.mixes.get(id)?;
        let mut target = mix.project().target.clone().unwrap_or_else(|| Target::new(&mix.new_path()));
        if !labels.is_empty() {
            if target.looping.is_some() {
                return Err("Choose an individual sound to save label takes".into());
            }
            mix.project().label_spans(&labels)?;
            target.permutation.checked_add(labels.len()).ok_or("There are too many takes")?;
        }
        target.labels = labels;
        self.mix_edit(id, Edit::Target(Some(target)), None).map(drop)
    }

    /// The tags of the disc that play or refer to the destination sound.
    pub fn mix_game_uses(&mut self, id: u64) -> Result<Vec<String>, String> {
        let mix = self.mixes.get(id)?;
        let target = mix.project().target.as_ref().ok_or("Choose the game sound first")?;
        let group = if target.looping.is_some() { *b"lsnd" } else { *b"snd!" };
        let key = TagKey::new(FourCC(group), &target.tag);
        let index = self.index().map_err(|why| {
            #[cfg(feature = "native")]
            {
                why.0["error"].as_str().map(str::to_owned).unwrap_or_else(|| {
                    if why.0["state"] == "building" {
                        "The disc index is still reading the levels".into()
                    } else {
                        "The disc index is unavailable".into()
                    }
                })
            }
            #[cfg(not(feature = "native"))]
            why.to_owned()
        })?;
        Ok(index.users_of(&key).into_iter().map(|key| format!("{}:{}", key.group, key.path)).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reach_obeys_each_class_flag() {
        assert_eq!(reach(Some([3.0, 40.0]), CLASS_NEAR, Some([1.0, 20.0])), Some([3.0, 20.0]));
        assert_eq!(reach(None, CLASS_NEAR, Some([1.0, 20.0])), None);
    }

    #[test]
    fn class_and_codec_come_from_the_header() {
        let mut raw = [0; SoundHeader::SIZE];
        raw[2..6].copy_from_slice(&[4, 2, 1, 1]);
        let header = SoundHeader::decode(&raw).unwrap();
        assert_eq!(reference_rank(SoundKind::Gun, &header), Some((false, 0)));
        assert_eq!(reference_rank(SoundKind::Ui, &header), None);
        assert_eq!(writable(&header), Some(GameFormat { rate: 32_000, channels: 2 }));
        raw[4] = 2;
        let header = SoundHeader::decode(&raw).unwrap();
        assert_eq!(reference_rank(SoundKind::Gun, &header), Some((true, 0)));
    }
}
