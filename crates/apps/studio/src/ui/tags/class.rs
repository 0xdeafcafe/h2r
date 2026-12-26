//! The icon of a tag's class: one picture for each family of classes, in
//! the tree, the form's references and the pickers.
use map::FourCC;

use crate::ui::kit::icon::Icon;

/// The icon of a tag of `group`, case-insensitively (`BIPD` and `bipd`
/// share one). A class with no picture of its own is a label.
pub(crate) fn icon(group: FourCC) -> Icon {
    let mut code = group.0;
    code.make_ascii_lowercase();
    match &code {
        b"weap" | b"proj" => Icon::Weapon,
        b"vehi" | b"vehc" => Icon::Vehicle,
        b"bipd" | b"char" | b"crea" => Icon::Players,
        b"scen" => Icon::Scenery,
        b"bloc" | b"garb" | b"itmc" | b"eqip" | b"item" => Icon::Crate,
        b"mach" | b"ctrl" | b"devi" => Icon::Device,
        b"sky " | b"weat" => Icon::Sky,
        b"fog " | b"fpch" => Icon::Fog,
        b"snd!" | b"ssce" | b"lsnd" | b"snde" | b"snmx" | b"sncl" | b"sfx+" | b"spk!" | b"ugh!" | b"adlg" | b"mdlg" | b"udlg" => Icon::Sound,
        b"bitm" => Icon::Picture,
        b"colo" => Icon::Colour,
        b"shad" | b"stem" | b"spas" | b"vrtx" | b"pixl" => Icon::Paint,
        b"mode" | b"hlmt" => Icon::Volume,
        b"jmad" | b"ant!" | b"trak" => Icon::Film,
        b"scnr" | b"sbsp" => Icon::Level,
        b"ltmp" | b"gldf" | b"ligh" | b"lens" => Icon::Light,
        b"deca" | b"decr" => Icon::Decal,
        b"unic" | b"hmt " => Icon::Text,
        b"matg" | b"mulg" => Icon::Settings,
        _ => Icon::Label,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_class_has_its_familys_icon_in_either_case() {
        assert_eq!(icon(FourCC(*b"vehi")), Icon::Vehicle);
        assert_eq!(icon(FourCC(*b"VEHI")), Icon::Vehicle);
        assert_eq!(icon(FourCC(*b"zzzz")), Icon::Label);
    }
}
