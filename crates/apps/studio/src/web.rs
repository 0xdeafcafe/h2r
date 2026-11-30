//! Studio in the browser (docs/apps/studio-web/web-editor.md): the `web` feature's
//! build of the editor, run by `crates/apps/studio-web` on
//! wasm32-unknown-unknown at /editor/.
//!
//! It is the native shell's look (the theme, the docking layout, the menu
//! bar) over the web editor's tag document (`h2_web::doc::WebDoc`): open a
//! `.map` the page reads into memory, browse its tags as a tree, read and
//! write their fields, and download a patched copy. Every native part it
//! does not have is listed in [`gated::GATED`], and the shell names it
//! where the native editor would offer it.
//!
//! - `shell`: the window's panels and menus, platform-independent, so the
//!   host tests cover its logic.
//! - `tree`: the tag tree.
//! - `gated`: what is not in the browser, and why.
//! - `page` and `run` (wasm32 only): the page's file picker, drop target
//!   and downloads, and the winit + wgpu + Dear ImGui loop on its canvas.

// On a native target (the `web` feature unified into a workspace build)
// only the host tests reach the shell.
#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

pub mod gated;
pub mod shell;
pub mod tree;

#[cfg(target_arch = "wasm32")]
mod page;
#[cfg(target_arch = "wasm32")]
mod run;

#[cfg(target_arch = "wasm32")]
pub use run::start;
pub use shell::{Incoming, MAX_MAP_BYTES, Request, WebStudio};

#[cfg(test)]
mod tests {
    use super::gated::{GATED, find};
    use super::shell::{MAX_MAP_BYTES, edited_name, parse_typed, refusal, show};
    use super::tree::{TagTree, matching};
    use h2_web::doc::{Access, TagEntry};
    use map::{FourCC, TagId};
    use serde_json::json;

    fn entry(i: u32, group: &[u8; 4], name: &str) -> TagEntry {
        TagEntry {
            id: TagId(0xE000_0000 | i),
            group: FourCC(*group),
            name: name.to_owned(),
            address: 0,
            size: 0,
            access: Access::Edit,
        }
    }

    #[test]
    fn disc_images_are_refused() {
        for name in ["halo2.iso", "HALO2.XISO", "default.xbe", "maps.zip"] {
            let why = refusal(name, 1).expect(name);
            assert!(why.contains("Disc images are not read"), "{why}");
        }
        assert_eq!(refusal("zanzibar.map", 40 << 20), None);
    }

    #[test]
    fn maps_over_the_cap_are_refused() {
        assert_eq!(refusal("big.map", MAX_MAP_BYTES), None);
        let why = refusal("big.map", MAX_MAP_BYTES + 1).expect("over the cap");
        assert!(why.contains("80 MiB"), "{why}");
    }

    #[test]
    fn the_patched_copy_has_its_own_name() {
        assert_eq!(edited_name("zanzibar.map"), "zanzibar.edited.map");
        assert_eq!(edited_name("lockout"), "lockout.edited.map");
    }

    #[test]
    fn typed_values_take_the_old_value_form() {
        assert_eq!(parse_typed(" hello ", &json!("x")), Ok(json!("hello")));
        assert_eq!(parse_typed("", &json!("x")), Ok(json!(null)));
        assert_eq!(parse_typed("none", &json!(null)), Ok(json!(null)));
        assert_eq!(parse_typed("1, 2, 3", &json!([0, 0, 0])), Ok(json!([1, 2, 3])));
        assert_eq!(parse_typed("[4,5]", &json!([0, 0])), Ok(json!([4, 5])));
        assert_eq!(parse_typed("2.5", &json!(1.0)), Ok(json!(2.5)));
        assert!(parse_typed("abc", &json!(1)).is_err());
    }

    #[test]
    fn values_show_bare() {
        assert_eq!(show(&json!("text")), "text");
        assert_eq!(show(&json!(null)), "none");
        assert_eq!(show(&json!(3)), "3");
        assert_eq!(show(&json!([1, 2])), "[1,2]");
    }

    #[test]
    fn the_tree_groups_then_folders() {
        let entries = vec![
            entry(0, b"weap", "objects\\weapons\\rifle\\battle_rifle"),
            entry(1, b"bitm", "objects/weapons/rifle/br_diffuse"),
            entry(2, b"weap", "objects\\weapons\\pistol\\magnum"),
            entry(3, b"weap", "#3"),
        ];
        let tree = TagTree::build(&entries);
        let groups: Vec<_> = tree.groups.iter().map(|g| (g.group.as_str(), g.count)).collect();
        assert_eq!(groups, [("bitm", 1), ("weap", 3)]);
        let weap = &tree.groups[1].root;
        assert_eq!(weap.tags, [("#3".to_owned(), 3)]);
        let weapons = &weap.folders[0].folders[0];
        assert_eq!(weapons.name, "weapons");
        let names: Vec<_> = weapons.folders.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["pistol", "rifle"]);
        assert_eq!(weapons.folders[1].tags, [("battle_rifle".to_owned(), 0)]);
    }

    #[test]
    fn the_filter_matches_group_and_path() {
        let entries = vec![
            entry(0, b"weap", "objects\\weapons\\rifle\\battle_rifle"),
            entry(1, b"bitm", "objects\\weapons\\rifle\\br_diffuse"),
        ];
        assert_eq!(matching(&entries, "WEAP:"), [0]);
        assert_eq!(matching(&entries, "rifle"), [0, 1]);
        assert!(matching(&entries, "  ").is_empty());
    }

    #[test]
    fn every_gated_part_says_why_and_what_instead() {
        assert!(!GATED.is_empty());
        for g in GATED {
            assert!(!g.why.is_empty() && !g.instead.is_empty(), "{}", g.name);
            assert_eq!(find(g.name).map(|f| f.name), Some(g.name));
        }
    }
}
