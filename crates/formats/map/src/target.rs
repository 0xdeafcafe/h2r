//! The engine a cache file is built for, and what that engine accepts
//! (docs/formats/map/cache-targets.md).
//!
//! The builder ([`crate::build`]) writes one container, retail Xbox's v8.
//! This engine reads that container with more in it than retail does: tag
//! groups of its own, larger files, more tag memory, more netgame
//! equipment. A [`CacheTarget`] names which engine a file is for, and gives
//! the bounds that engine holds a file to.
use crate::limits::Limits;
use crate::writer::{cache_size_limit, max_metadata_size, retail_max_metadata_size};
use crate::{CacheType, Error, FourCC, Result, TagGroup};

/// The engine a cache file is built for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum CacheTarget {
    /// Retail Halo 2 on the Xbox (build `02.09.27.09809`): only the tag
    /// groups retail has, within retail's file size, tag memory and entry
    /// counts.
    Xbox,
    /// This engine: the same container with everything it adds.
    Port,
    /// Halo 2 for Windows Vista. Its container and some tag layouts are
    /// not the Xbox ones; `vista_mcc_tags::export` writes it
    /// (docs/formats/map/cache-targets.md, "Vista and MCC").
    Vista,
    /// Halo 2 in The Master Chief Collection on PC: Vista's container
    /// grown again, written by the same exporter
    /// (docs/formats/map/cache-targets.md, "MCC").
    Mcc,
}

impl CacheTarget {
    /// Every target, in the order help and reports list them.
    pub const ALL: [Self; 4] = [Self::Xbox, Self::Port, Self::Vista, Self::Mcc];

    /// The word a command line names the target by.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Xbox => "xbox",
            Self::Port => "port",
            Self::Vista => "vista",
            Self::Mcc => "mcc",
        }
    }

    /// The target's name for a person.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Xbox => "Halo 2 (Xbox)",
            Self::Port => "this engine",
            Self::Vista => "Halo 2 (Vista)",
            Self::Mcc => "Halo 2 (MCC, PC)",
        }
    }

    /// Whether the target is a Vista/MCC game, whose cache is another container
    /// with other tag layouts.
    pub const fn is_vista_mcc(self) -> bool {
        matches!(self, Self::Vista | Self::Mcc)
    }

    /// Whether the target reads what this engine adds to a cache: its own
    /// tag groups, the engine extension areas and the raised bounds.
    pub const fn keeps_engine_content(self) -> bool {
        matches!(self, Self::Port)
    }

    /// The largest file of `cache_type` the target loads.
    pub fn file_size_limit(self, cache_type: CacheType) -> Result<u64> {
        match self {
            Self::Port => cache_size_limit(cache_type),
            Self::Xbox => retail_cache_size_limit(cache_type),
            Self::Vista | Self::Mcc => Err(Error::Unsupported("no bounds are known for a Vista/MCC cache".into())),
        }
    }

    /// The largest tag memory (header `+0x1c`) of `cache_type` the target
    /// is known to load: for retail, the largest map of the type that
    /// shipped for it.
    pub fn metadata_limit(self, cache_type: CacheType) -> Result<u32> {
        match self {
            Self::Port => max_metadata_size(cache_type),
            Self::Xbox => {
                let disc = retail_max_metadata_size(cache_type)?;
                Ok(match cache_type {
                    CacheType::Multiplayer => disc.max(XBOX_SHIPPED_MULTIPLAYER_METADATA),
                    _ => disc,
                })
            }
            Self::Vista | Self::Mcc => Err(Error::Unsupported("no bounds are known for a Vista/MCC cache".into())),
        }
    }

    /// The scenario entry counts the target keeps state for.
    pub const fn limits(self) -> Limits {
        match self {
            Self::Port => Limits::ENGINE,
            Self::Xbox | Self::Vista | Self::Mcc => Limits::RETAIL,
        }
    }
}

impl std::fmt::Display for CacheTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.word())
    }
}

impl std::str::FromStr for CacheTarget {
    type Err = Error;
    fn from_str(s: &str) -> Result<Self> {
        Self::ALL
            .into_iter()
            .find(|t| t.word().eq_ignore_ascii_case(s))
            .ok_or_else(|| Error::Unsupported(format!("cache target {s:?}; one of xbox, port, vista, mcc")))
    }
}

/// The largest tag memory (header `+0x1c`) of a multiplayer map shipped for
/// the Xbox among the owner's files: `highplains2` of `h2x/` (V), above the
/// disc's largest (`writer::retail_max_metadata_size`) and the Map Pack's
/// `turf`. Retail loads it, so retail's arena holds it.
pub const XBOX_SHIPPED_MULTIPLAYER_METADATA: u32 = 0x006f_d000;

/// A map file's size limit by cache type on retail: the per-type limits of
/// the header validator's switch at `0x214ed0` (E,
/// docs/formats/map/map-format.md, "Header signatures and acceptance
/// boundaries"). [`cache_size_limit`] is this engine's.
pub fn retail_cache_size_limit(cache_type: CacheType) -> Result<u64> {
    Ok(match cache_type {
        CacheType::Campaign => 0x1180_0000,
        CacheType::Multiplayer => crate::writer::RETAIL_MULTIPLAYER_FILE_LIMIT.into(),
        CacheType::MainMenu => 0x0500_0000,
        CacheType::Shared => 0x0b40_0000,
        CacheType::SinglePlayerShared => 0x2080_0000,
        CacheType::Unknown(_) => return Err(Error::Invalid("unknown cache type for editing")),
    })
}

/// A retail group: its class, parent and grandparent.
type Row = ([u8; 4], Option<[u8; 4]>, Option<[u8; 4]>);

/// The group table of a retail Xbox cache, in the file's order (V: the same
/// 119 records in `derelict.map` and `highplains2.map`; every map of the
/// build carries the whole table, whichever groups it has tags of). A group
/// outside it is one this engine added.
const RETAIL_GROUP_ROWS: [Row; 119] = [
    (*b"$#!+", None, None),
    (*b"*cen", None, None),
    (*b"*eap", None, None),
    (*b"*ehi", None, None),
    (*b"*igh", None, None),
    (*b"*ipd", None, None),
    (*b"*qip", None, None),
    (*b"*rea", None, None),
    (*b"*sce", None, None),
    (*b"/**/", None, None),
    (*b"<fx>", None, None),
    (*b"BooM", None, None),
    (*b"DECP", None, None),
    (*b"DECR", None, None),
    (*b"MGS2", None, None),
    (*b"PRTM", None, None),
    (*b"adlg", None, None),
    (*b"ai**", None, None),
    (*b"ant!", None, None),
    (*b"bipd", Some(*b"unit"), Some(*b"obje")),
    (*b"bitm", None, None),
    (*b"bloc", Some(*b"obje"), None),
    (*b"bsdt", None, None),
    (*b"char", None, None),
    (*b"cin*", None, None),
    (*b"clu*", None, None),
    (*b"clwd", None, None),
    (*b"coll", None, None),
    (*b"coln", None, None),
    (*b"colo", None, None),
    (*b"cont", None, None),
    (*b"crea", Some(*b"obje"), None),
    (*b"ctrl", Some(*b"devi"), Some(*b"obje")),
    (*b"dc*s", None, None),
    (*b"dec*", None, None),
    (*b"deca", None, None),
    (*b"devi", Some(*b"obje"), None),
    (*b"devo", None, None),
    (*b"dgr*", None, None),
    (*b"dobc", None, None),
    (*b"effe", None, None),
    (*b"egor", None, None),
    (*b"eqip", Some(*b"item"), Some(*b"obje")),
    (*b"fkcu", None, None),
    (*b"fog ", None, None),
    (*b"foot", None, None),
    (*b"fpch", None, None),
    (*b"garb", Some(*b"item"), Some(*b"obje")),
    (*b"gldf", None, None),
    (*b"goof", None, None),
    (*b"grhi", None, None),
    (*b"hlmt", None, None),
    (*b"hmt ", None, None),
    (*b"hsc*", None, None),
    (*b"hud#", None, None),
    (*b"hudg", None, None),
    (*b"item", Some(*b"obje"), None),
    (*b"itmc", None, None),
    (*b"jmad", None, None),
    (*b"jpt!", None, None),
    (*b"lens", None, None),
    (*b"lifi", Some(*b"devi"), Some(*b"obje")),
    (*b"ligh", None, None),
    (*b"lsnd", None, None),
    (*b"ltmp", None, None),
    (*b"mach", Some(*b"devi"), Some(*b"obje")),
    (*b"matg", None, None),
    (*b"mdlg", None, None),
    (*b"metr", None, None),
    (*b"mode", None, None),
    (*b"mpdt", None, None),
    (*b"mply", None, None),
    (*b"mulg", None, None),
    (*b"nhdt", None, None),
    (*b"obje", None, None),
    (*b"phmo", None, None),
    (*b"phys", None, None),
    (*b"pmov", None, None),
    (*b"pphy", None, None),
    (*b"proj", Some(*b"obje"), None),
    (*b"prt3", None, None),
    (*b"sbsp", None, None),
    (*b"scen", Some(*b"obje"), None),
    (*b"scnr", None, None),
    (*b"sfx+", None, None),
    (*b"shad", None, None),
    (*b"sily", None, None),
    (*b"skin", None, None),
    (*b"sky ", None, None),
    (*b"slit", None, None),
    (*b"sncl", None, None),
    (*b"snd!", None, None),
    (*b"snde", None, None),
    (*b"snmx", None, None),
    (*b"spas", None, None),
    (*b"spk!", None, None),
    (*b"ssce", Some(*b"obje"), None),
    (*b"sslt", None, None),
    (*b"stem", None, None),
    (*b"styl", None, None),
    (*b"tdtl", None, None),
    (*b"trak", None, None),
    (*b"trg*", None, None),
    (*b"udlg", None, None),
    (*b"ugh!", None, None),
    (*b"unhi", None, None),
    (*b"unic", None, None),
    (*b"unit", Some(*b"obje"), None),
    (*b"vehc", None, None),
    (*b"vehi", Some(*b"unit"), Some(*b"obje")),
    (*b"vrtx", None, None),
    (*b"weap", Some(*b"item"), Some(*b"obje")),
    (*b"weat", None, None),
    (*b"wgit", None, None),
    (*b"wgtz", None, None),
    (*b"whip", None, None),
    (*b"wigl", None, None),
    (*b"wind", None, None),
    (*b"wphi", None, None),
];

/// The retail group table as the builder takes it
/// ([`crate::build::TagSet::groups`]): what a cache built from nothing
/// starts from.
pub fn retail_groups() -> Vec<TagGroup> {
    RETAIL_GROUP_ROWS
        .iter()
        .map(|&(class, parent, grandparent)| TagGroup {
            class: FourCC(class),
            parent: parent.map(FourCC),
            grandparent: grandparent.map(FourCC),
        })
        .collect()
}

/// Whether retail Halo 2 has the group `class`. A tag of any other group is
/// this engine's own (`clds`, `wrld`, `wgeo`, a converter's store entry),
/// and no retail build reads it.
pub fn is_retail_group(class: FourCC) -> bool {
    RETAIL_GROUP_ROWS.binary_search_by(|row| row.0.cmp(&class.0)).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_retail_group_table_is_sorted_whole_and_closed() {
        assert!(RETAIL_GROUP_ROWS.windows(2).all(|w| w[0].0 < w[1].0), "sorted, no repeats");
        for (class, parent, grandparent) in RETAIL_GROUP_ROWS {
            for up in [parent, grandparent].into_iter().flatten() {
                assert!(is_retail_group(FourCC(up)), "{} names a parent outside the table", FourCC(class));
            }
            assert!(grandparent.is_none() || parent.is_some(), "{}", FourCC(class));
        }
        assert_eq!(retail_groups().len(), 119);
    }

    #[test]
    fn this_engines_groups_are_not_retail() {
        for class in [*b"scnr", *b"matg", *b"sky ", *b"hmt ", *b"$#!+", *b"wphi"] {
            assert!(is_retail_group(FourCC(class)), "{}", FourCC(class));
        }
        for class in [*b"clds", *b"wrld", *b"wgeo", *b"h1mv", *b"rmsh", *b"pixl", *b"wthr"] {
            assert!(!is_retail_group(FourCC(class)), "{}", FourCC(class));
        }
    }

    #[test]
    fn a_target_is_named_by_its_word() {
        for t in CacheTarget::ALL {
            assert_eq!(t.word().parse::<CacheTarget>().unwrap(), t);
            assert_eq!(t.to_string(), t.word());
        }
        assert_eq!("XBOX".parse::<CacheTarget>().unwrap(), CacheTarget::Xbox);
        assert!("ps2".parse::<CacheTarget>().is_err());
    }

    #[test]
    fn retail_is_never_looser_than_this_engine() {
        let types = [
            CacheType::Campaign,
            CacheType::Multiplayer,
            CacheType::MainMenu,
            CacheType::Shared,
            CacheType::SinglePlayerShared,
        ];
        for ty in types {
            let (x, p) = (CacheTarget::Xbox, CacheTarget::Port);
            assert!(x.file_size_limit(ty).unwrap() <= p.file_size_limit(ty).unwrap(), "{ty:?}");
            assert!(x.metadata_limit(ty).unwrap() <= p.metadata_limit(ty).unwrap(), "{ty:?}");
        }
        assert_eq!(CacheTarget::Xbox.file_size_limit(CacheType::Multiplayer).unwrap(), 0x0500_0000);
        assert_eq!(CacheTarget::Xbox.metadata_limit(CacheType::Multiplayer).unwrap(), 0x006f_d000);
        assert_eq!(
            CacheTarget::Xbox.metadata_limit(CacheType::Campaign).unwrap(),
            retail_max_metadata_size(CacheType::Campaign).unwrap()
        );
        assert!(CacheTarget::Xbox.limits().netgame_equipment < CacheTarget::Port.limits().netgame_equipment);
        assert!(CacheTarget::Mcc.file_size_limit(CacheType::Multiplayer).is_err());
        assert!(!CacheTarget::Xbox.keeps_engine_content() && CacheTarget::Port.keeps_engine_content());
    }
}
