//! The checked-in tag definition files (`defs/*.txt`, format in
//! `docs/formats/tags/tag-definitions.md`), as data.
//!
//! `tags` parses them but does not hold them: a binary hands them over at
//! startup with `tags::defs::install(tag_defs_data::FILES)`, and a test
//! binary with [`install_for_tests!`]. An edit to a file then rebuilds this
//! crate and the binaries, not the hundred crates that depend on `tags`.
//! This crate depends on nothing, so `tags` can take it as a
//! dev-dependency without a second copy of itself.

/// The definition files, parsed in this order: a struct is defined before
/// the files that use it.
pub static FILES: &[(&str, &str)] = &[
    ("char.txt", include_str!("../defs/char.txt")),
    ("obje.txt", include_str!("../defs/obje.txt")),
    ("scen.txt", include_str!("../defs/scen.txt")),
    ("bloc.txt", include_str!("../defs/bloc.txt")),
    ("ssce.txt", include_str!("../defs/ssce.txt")),
    ("crea.txt", include_str!("../defs/crea.txt")),
    ("unit.txt", include_str!("../defs/unit.txt")),
    ("item.txt", include_str!("../defs/item.txt")),
    ("devi.txt", include_str!("../defs/devi.txt")),
    ("proj.txt", include_str!("../defs/proj.txt")),
    ("jpt_.txt", include_str!("../defs/jpt_.txt")),
    ("hlmt.txt", include_str!("../defs/hlmt.txt")),
    ("mode.txt", include_str!("../defs/mode.txt")),
    ("coll.txt", include_str!("../defs/coll.txt")),
    ("phmo.txt", include_str!("../defs/phmo.txt")),
    ("shad.txt", include_str!("../defs/shad.txt")),
    ("bitm.txt", include_str!("../defs/bitm.txt")),
    ("jmad.txt", include_str!("../defs/jmad.txt")),
    ("snd_.txt", include_str!("../defs/snd_.txt")),
    ("lsnd.txt", include_str!("../defs/lsnd.txt")),
    ("sky_.txt", include_str!("../defs/sky_.txt")),
    ("effe.txt", include_str!("../defs/effe.txt")),
    ("prt3.txt", include_str!("../defs/prt3.txt")),
    ("clwd.txt", include_str!("../defs/clwd.txt")),
    ("tdtl.txt", include_str!("../defs/tdtl.txt")),
    ("ant_.txt", include_str!("../defs/ant_.txt")),
    ("pphy.txt", include_str!("../defs/pphy.txt")),
    ("cont.txt", include_str!("../defs/cont.txt")),
    ("ligh.txt", include_str!("../defs/ligh.txt")),
    ("deca.txt", include_str!("../defs/deca.txt")),
    ("udlg.txt", include_str!("../defs/udlg.txt")),
    ("foot.txt", include_str!("../defs/foot.txt")),
    ("lens.txt", include_str!("../defs/lens.txt")),
    ("garb.txt", include_str!("../defs/garb.txt")),
    ("itmc.txt", include_str!("../defs/itmc.txt")),
    ("vehc.txt", include_str!("../defs/vehc.txt")),
    ("sily.txt", include_str!("../defs/sily.txt")),
    ("stem.txt", include_str!("../defs/stem.txt")),
    ("spas.txt", include_str!("../defs/spas.txt")),
    ("vrtx.txt", include_str!("../defs/vrtx.txt")),
    ("ugh_.txt", include_str!("../defs/ugh_.txt")),
    ("pmov.txt", include_str!("../defs/pmov.txt")),
    ("MGS2.txt", include_str!("../defs/MGS2.txt")),
    ("skin.txt", include_str!("../defs/skin.txt")),
    ("wigl.txt", include_str!("../defs/wigl.txt")),
    ("wgtz.txt", include_str!("../defs/wgtz.txt")),
    ("wgit.txt", include_str!("../defs/wgit.txt")),
    ("unic.txt", include_str!("../defs/unic.txt")),
    ("hmt_.txt", include_str!("../defs/hmt_.txt")),
    ("goof.txt", include_str!("../defs/goof.txt")),
    ("matg.txt", include_str!("../defs/matg.txt")),
    ("sbsp.txt", include_str!("../defs/sbsp.txt")),
    ("ltmp.txt", include_str!("../defs/ltmp.txt")),
    ("fpch.txt", include_str!("../defs/fpch.txt")),
    ("snde.txt", include_str!("../defs/snde.txt")),
    ("fog_.txt", include_str!("../defs/fog_.txt")),
    ("nhdt.txt", include_str!("../defs/nhdt.txt")),
    ("recorded_animation.txt", include_str!("../defs/recorded_animation.txt")),
    ("scnr.txt", include_str!("../defs/scnr.txt")),
    ("egor.txt", include_str!("../defs/egor.txt")),
    ("trak.txt", include_str!("../defs/trak.txt")),
    ("hudg.txt", include_str!("../defs/hudg.txt")),
    ("DECR.txt", include_str!("../defs/DECR.txt")),
    ("PRTM.txt", include_str!("../defs/PRTM.txt")),
    ("_fx_.txt", include_str!("../defs/_fx_.txt")),
    ("adlg.txt", include_str!("../defs/adlg.txt")),
    ("bsdt.txt", include_str!("../defs/bsdt.txt")),
    ("colo.txt", include_str!("../defs/colo.txt")),
    ("gldf.txt", include_str!("../defs/gldf.txt")),
    ("mdlg.txt", include_str!("../defs/mdlg.txt")),
    ("mulg.txt", include_str!("../defs/mulg.txt")),
    ("phys.txt", include_str!("../defs/phys.txt")),
    ("sfx_.txt", include_str!("../defs/sfx_.txt")),
    ("sncl.txt", include_str!("../defs/sncl.txt")),
    ("snmx.txt", include_str!("../defs/snmx.txt")),
    ("spk_.txt", include_str!("../defs/spk_.txt")),
    ("styl.txt", include_str!("../defs/styl.txt")),
    ("weat.txt", include_str!("../defs/weat.txt")),
    // Our own groups: no retail tag has them
    // (docs/engine/native-render/post/clouds.md, "The cloud tag").
    ("clds.txt", include_str!("../defs/clds.txt")),
    ("pgcm.txt", include_str!("../defs/pgcm.txt")),
    ("wrld.txt", include_str!("../defs/wrld.txt")),
    ("wgeo.txt", include_str!("../defs/wgeo.txt")),
    ("wthr.txt", include_str!("../defs/wthr.txt")),
];

/// Installs [`FILES`] into `tags` before a test binary's tests run, so no
/// test has to. Put it once in each test binary: in the crate root under
/// `#[cfg(test)]` for unit tests, and at the top of an integration test
/// binary's root file (`tests/it.rs`). The crate needs `tags` and
/// `tag-defs-data` as dependencies or dev-dependencies.
///
/// `tags`' own unit tests name the installer, as the crate cannot name
/// itself `tags`: `install_for_tests!(crate::defs::install)`.
///
/// It runs before `main` (a constructor in the binary's initialiser
/// section), which only a test binary should rely on: a binary calls
/// `tags::defs::install(tag_defs_data::FILES)` at the top of `main`.
#[macro_export]
macro_rules! install_for_tests {
    () => {
        $crate::install_for_tests!(::tags::defs::install);
    };
    ($install:path) => {
        const _: () = {
            extern "C" fn install_tag_definitions() {
                $install($crate::FILES);
            }
            #[used]
            #[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__mod_init_func"))]
            #[cfg_attr(
                any(target_os = "linux", target_os = "android", target_os = "freebsd"),
                unsafe(link_section = ".init_array")
            )]
            #[cfg_attr(windows, unsafe(link_section = ".CRT$XCU"))]
            static INSTALL_TAG_DEFINITIONS: extern "C" fn() = install_tag_definitions;
        };
    };
}
