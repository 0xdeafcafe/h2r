//! Tag and placement glyphs share the marker palette. The shape and adjacent
//! type name carry the same information when the colour cannot be seen.
use super::{DIM, icon};
use map::FourCC;
use scenario_edit::{BlockKind, gameplay_view::family_of_block, marker_view::game_markers::look};

pub type Glyph = (&'static str, [f32; 4]);

fn opaque((shape, [r, g, b]): (&'static str, [f32; 3])) -> Glyph {
    (shape, super::palette::type_ink([r, g, b, 1.0]))
}

/// Ick art key for a tag class, shared by the tree, tab and references.
pub(crate) fn tag_design(group: FourCC) -> &'static str {
    let mut code = group.0;
    code.make_ascii_lowercase();
    match &code {
        b"weap" | b"proj" => "Weapon",
        b"vehi" | b"vehc" => "Vehicle",
        b"bipd" | b"char" | b"crea" => "Players",
        b"scen" => "Scenery",
        b"hlmt" | b"bloc" | b"garb" | b"itmc" | b"eqip" | b"item" => "Crate",
        b"mode" | b"mod2" => "Mesh",
        b"coll" => "Collide",
        b"phmo" | b"phys" | b"pmov" | b"pphy" => "Settings",
        b"jmad" | b"antr" | b"magy" => "Graph",
        b"ant!" => "Film",
        b"trak" => "Camera",
        b"mach" | b"ctrl" | b"devi" => "Device",
        b"sky " | b"weat" => "Sky",
        b"fog " | b"fpch" => "Fog",
        b"snd!" | b"ssce" | b"lsnd" | b"snde" | b"snmx" | b"sncl" | b"sfx+" | b"spk!" | b"ugh!"
        | b"adlg" | b"mdlg" | b"udlg" => "Sound",
        b"bitm" => "Picture",
        b"colo" => "Colour",
        b"shad" | b"stem" | b"spas" | b"vrtx" | b"pixl" => "Paint",
        b"scnr" | b"sbsp" => "Level",
        b"ltmp" | b"gldf" | b"ligh" | b"lens" => "Light",
        b"deca" | b"decr" => "Decal",
        b"unic" | b"hmt " => "Text",
        b"matg" | b"mulg" => "Settings",
        _ => "Label",
    }
}

/// One small Lucide shape per family, case-insensitively (`BIPD` and
/// `bipd` share one). Unknown tags keep their printed FourCC.
pub fn tag(group: FourCC) -> Glyph {
    use look::set;
    let mut code = group.0;
    code.make_ascii_lowercase();
    opaque(match &code {
        b"weap" => (icon::SWORDS, look::WEAPON),
        b"vehi" | b"vehc" => (icon::CAR, look::VEHICLE),
        b"bipd" | b"char" | b"crea" => (icon::USERS, set::VERMILION),
        b"scen" | b"decr" => (icon::MOUNTAIN, look::SCENERY),
        b"bloc" | b"garb" => (icon::BOX, look::SCENERY),
        b"itmc" => (icon::INBOX, look::EQUIPMENT),
        b"eqip" | b"item" => (icon::SHIELD, look::EQUIPMENT),
        b"proj" => (icon::CROSSHAIR, look::WEAPON),
        b"mach" | b"ctrl" | b"devi" => (icon::COG, look::DEVICE),
        b"sky " | b"fog " | b"fpch" | b"weat" => (icon::SPARKLES, set::SKY_BLUE),
        b"snd!" | b"ssce" | b"lsnd" | b"snde" | b"snmx" | b"sncl" | b"sfx+" | b"spk!" | b"ugh!"
        | b"adlg" | b"mdlg" | b"udlg" => (icon::SOUND, look::SOUND),
        b"bitm" | b"colo" => (icon::IMAGE, set::YELLOW),
        b"shad" | b"stem" | b"spas" | b"vrtx" | b"pixl" => (icon::LAYERS, set::BLUISH_GREEN),
        b"mode" | b"hlmt" => (icon::PACKAGE, set::SKY_BLUE),
        b"coll" | b"phmo" | b"phys" | b"pmov" | b"pphy" | b"clwd" | b"bsdt" | b"foot" => {
            (icon::FOCUS, set::REDDISH_PURPLE)
        }
        b"jmad" | b"ant!" | b"trak" => (icon::MOVE, set::ORANGE),
        b"scnr" | b"sbsp" => (icon::MAP, set::BLUISH_GREEN),
        b"ltmp" | b"gldf" | b"ligh" | b"lens" => (icon::EYE, set::YELLOW),
        b"effe" | b"prt3" | b"prtm" | b"cont" | b"mgs2" | b"jpt!" | b"egor" | b"<fx>" => {
            (icon::ZAP, set::VERMILION)
        }
        b"deca" => (icon::PALETTE, look::SOUND),
        b"wgit" | b"wgtz" | b"wigl" | b"skin" | b"hudg" | b"nhdt" | b"goof" | b"sily" | b"styl"
        | b"tdtl" | b"matg" | b"mulg" => (icon::SLIDERS, set::SKY_BLUE),
        b"unic" | b"hmt " => (icon::SCROLL, look::SCENERY),
        _ => return (icon::FILE, DIM),
    })
}

#[cfg(feature = "native")]
pub fn level_tab(tab: crate::app::level_tab::LevelTab) -> Glyph {
    use crate::app::level_tab::LevelTab::*;
    let group = match tab {
        Outliner => *b"scnr",
        Environment => *b"sky ",
        Lighting => *b"ligh",
        Geometry => return opaque((icon::BOX, look::set::BLUISH_GREEN)),
        Playtest => return opaque((icon::PLAY, look::set::VERMILION)),
        Scripts => return opaque((icon::SCROLL, look::SCENERY)),
        Encounters => *b"char",
        Firefight => return opaque((icon::SWORDS, look::set::ORANGE)),
        Siege => return opaque((icon::FLAG, look::set::YELLOW)),
        Cinematics => return opaque((icon::CLAPPERBOARD, look::set::SKY_BLUE)),
        Sky => return opaque((icon::MOUNTAIN, look::set::YELLOW)),
    };
    tag(FourCC(group))
}

/// The Tags home: the library across the maps.
pub fn tags_home() -> Glyph {
    (icon::LAYERS, super::DIM)
}

/// The Fonts page's mark: its strip tab, its header, the menu row that
/// opens it and its empty states.
pub fn fonts_page() -> Glyph {
    (icon::TYPE, DIM)
}

/// The Strings page's mark, everywhere the page is named (as
/// [`fonts_page`]).
pub fn strings_page() -> Glyph {
    (icon::LANGUAGES, DIM)
}

pub fn placement(kind: BlockKind) -> Glyph {
    opaque((super::block_icon(kind), family_of_block(kind).colour()))
}

/// The same mark follows a document through links and the navigation path.
#[cfg(feature = "native")]
pub fn address(address: &crate::app::graph::Address) -> Glyph {
    use crate::app::graph::Address;
    match address {
        Address::Tag { key, .. } => tag(key.group),
        Address::Map(_) => tag(FourCC(*b"scnr")),
        Address::Other { kind, rest } if kind == "place" => {
            use crate::app::places;
            places::parse_rest(rest)
                .ok()
                .and_then(|(_, list, _)| {
                    scenario_edit::layout::BLOCKS
                        .iter()
                        .find(|def| places::slug(def.label) == list)
                })
                .map_or((icon::BOX, DIM), |def| placement(def.kind))
        }
        Address::Other { kind, rest } => (destination(kind, rest), DIM),
        Address::Raw(_) => (icon::FILE, DIM),
    }
}

/// The shape of a page that is not a tag: one silhouette per destination,
/// the same in the strip, the chain and the menus that open it
/// (`app::commands::catalogue`), so a strip of glyphs alone still tells
/// them apart.
#[cfg(feature = "native")]
fn destination(kind: &str, rest: &str) -> &'static str {
    match (kind, rest) {
        ("pkg" | "patch", _) => icon::PACKAGE,
        ("cine", _) => icon::CLAPPERBOARD,
        ("brush", _) => icon::BOX,
        ("plan", _) => icon::MAP,
        ("home", _) => icon::FLAG,
        ("disc", "getting-ready") => icon::INBOX,
        ("disc", _) => icon::LAYERS,
        (crate::app::guide::KIND, _) => icon::INFO,
        ("game", "vr") => icon::GLASSES,
        ("game", "rendering") => icon::GAUGE,
        ("game", "objects") => icon::BOXES,
        ("game", "profiler") => icon::LOG,
        ("game", _) => icon::GAMEPAD,
        ("devices", _) => icon::MONITOR_SMARTPHONE,
        ("imports", _) => icon::DRIVE,
        ("games", _) => icon::DISC,
        ("tool", "controls") => icon::POINTER,
        ("tool", "make") => icon::SPARKLES,
        ("tool", "history") => icon::BOOKMARK,
        ("tool", "git") => icon::DIFF,
        ("tool", "shortcuts") => icon::COMMAND,
        ("tool", "training") => icon::SWORDS,
        ("tool", "settings") => icon::COG,
        ("tool", "kit") => icon::TREE,
        ("tool", "new-asset") => icon::PALETTE,
        ("tool", "generate-lightmaps") => icon::SLIDERS,
        ("tool", "level-checks") => icon::SHIELD_CHECK,
        ("pose", _) => icon::RUN,
        ("mocap", _) => icon::FOCUS,
        ("short-film", _) => icon::PLAY,
        ("extract", _) => icon::PACKAGE_OPEN,
        (crate::app::films::LIBRARY | crate::app::films::FILM, _) => icon::FILM,
        (crate::app::films::SHOT, _) => icon::IMAGE,
        ("text", _) => strings_page().0,
        ("font", _) => fonts_page().0,
        _ => icon::FILE,
    }
}


#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn common_tag_kinds_are_distinct_without_colour() {
        let groups = [
            b"bipd", b"scnr", b"hlmt", b"weap", b"vehi", b"scen", b"sky ", b"shad", b"bitm",
            b"snd!",
        ];
        let shapes: HashSet<_> = groups.into_iter().map(|g| tag(FourCC(*g)).0).collect();
        assert_eq!(shapes.len(), groups.len());
        assert!(!shapes.contains(icon::FILE));
        assert_eq!(tag(FourCC(*b"????")), (icon::FILE, DIM));
    }

    /// The strip's destinations keep apart as glyphs alone: no two link
    /// pages, nor World, Scripts, Cinematics or Tags, share a shape, and
    /// none is the blank file; on the World rail Cinematics is not Playtest.
    #[test]
    fn every_destination_has_its_own_silhouette() {
        use crate::app::level_tab::LevelTab;
        use crate::app::shell::LinkPage;
        let mut shapes: Vec<&str> = LinkPage::ALL.iter().map(|l| address(&l.address()).0).collect();
        shapes.extend([LevelTab::Outliner, LevelTab::Scripts, LevelTab::Cinematics].map(|t| level_tab(t).0));
        shapes.push(tags_home().0);
        let distinct: HashSet<_> = shapes.iter().collect();
        assert_eq!(distinct.len(), shapes.len(), "{shapes:?}");
        assert!(!shapes.contains(&icon::FILE));
        let rail: HashSet<_> = LevelTab::ALL.iter().map(|t| level_tab(*t).0).collect();
        assert_eq!(rail.len(), LevelTab::ALL.len());
    }

    #[test]
    fn placement_links_use_the_same_colour_and_shape_as_the_inspector() {
        let link =
            crate::app::frame::sync::place_address("lockout", BlockKind::Vehicles, 2).unwrap();
        assert_eq!(address(&link), placement(BlockKind::Vehicles));
        let unknown = crate::app::graph::Address::parse("place:lockout/unknown/0").unwrap();
        assert_eq!(address(&unknown), (icon::BOX, DIM));
    }

    #[test]
    fn placed_tags_match_their_marker_families() {
        use BlockKind::*;
        for (group, kind) in [
            (b"weap", Weapons),
            (b"vehi", Vehicles),
            (b"eqip", Equipment),
            (b"scen", Scenery),
            (b"ssce", SoundScenery),
            (b"mach", Machines),
            (b"bloc", Crates),
        ] {
            assert_eq!(tag(FourCC(*group)), placement(kind));
        }
    }
}
