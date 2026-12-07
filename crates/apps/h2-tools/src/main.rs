//! `h2-tools`: the offline map, tag and script tools. They read and write
//! map, tag, script and disc files. `h2 <tool> ...` runs the separate tool
//! binary with the same words
//! (crates/apps/cli/src/tools.rs, docs/apps/h2-tools/cli-tools.md).

// The tag definitions for this crate's tests (`tags::defs::install`).
#[cfg(test)]
tag_defs_data::install_for_tests!();

use anyhow::{Result, bail};
use cli_common::{default_disc, load_xbe, open_iso, safe_out};

mod anim;
mod anim_usage;
mod collision;
mod effects;
mod extract_shaders;
mod firefight_cmd;
mod forge_cmd;
mod hs_lsp;
mod hud_cmd;
mod lights;
mod map_testbuild;
mod maps;
mod object;
mod package_cmd;
mod rules_cmd;
mod rules_editors;
mod rules_lsp;
mod sandbox_cmd;
mod scripts;
mod shader;
mod siege_cmd;
mod strings;
mod sound;
mod sound_usage;
mod studio_link;
mod superbounce_cmd;
mod tag_project_cmd;
mod tag_repo_cmd;
mod testmap_cmd;
mod variants_cmd;

const USAGE: &str = "usage: h2 <tool> ... (or h2-tools <tool> ...)

The offline map, tag and script tools. `h2 <tool>` runs this binary, which
sits beside h2 (docs/apps/h2-tools/cli-tools.md).

  rules check|build|run|sim|caps|builtin|settings|lsp|editors
                          the scripted game types' compiler, verifier,
                          scenario runner, the record a script makes,
                          language server and editor extensions
                          (docs/formats/rules/rules-engine.md)
  variants port <input>... [--script builtin|FILE] [-o DIR]
                          self-contained .h2variant files from records, saves,
                          hopper slots or old files; --all-builtins from the
                          disc (docs/formats/variants/variants.md)
  variants from-script <file.rules> [--option K=V]... [-o DIR]
                          a script's own .h2variant: the stock record with
                          its settings (docs/formats/variants/variants.md)
  maps [disc.iso]         map headers and tag counts on the disc
  tags <map> [group]      tags in a disc map or local .map; optional --disc <iso>
  tags extract|build ...  the tag repository (h2 tags extract --help)
  tags project|edits ...  the workspace's projects and edit files (h2 tags project --help)
  tag <map> <tag name>    decode one tag; optional group and --disc <iso>
  sound <map> <tag>      export a sound tag to WAV; --all <map> validates all sounds
  anim <map> <tag>       inspect an animation graph; --all [map] validates animations
  firefight kit MAP [--home red|blue] [--probe]  build a Firefight package
                          from a disc map (docs/formats/firefight/firefight.md)
  map testbuild --out DIR builder load-test maps for H2_MAP_DIR (docs/formats/map/map-builder.md)
  testmap <map> <script> --out <new.map>  a test map: a JSON edit script over the
                          placements (docs/extensions/agent/agent-api.md, phase 5)
  forge build|check <doc.h2forge> [--disc <iso>]  materialise or verify a local Forge map
  package check <dir>...  what is wrong with package folders, before any map
  package build <dir>... --base <map> -o <out.map>  apply packages to a map
                          (docs/apps/studio/studio-redesign.md, Packages)
  sandbox explain <sandbox|mix>  the role ladder's facet fills for a sandbox or
                          a mix, and its gaps (docs/dev/cross-game-data.md)
  collision <map> <tag>   summarise a coll/phmo tag; --obj FILE exports geometry
  collision --all <map|all>  validate every coll/phmo tag (all = every disc map)
  siege layout <map>      scaffold a Siege layout from the map's flags and
                          starts; -o, --scenario (docs/formats/rules/rules-engine.md)
  superbounce scan <map>  bounce strips and forced-crouch spots in a map's
                          collision; --bsp N, --json (docs/live/superbounce/superbounce.md)
  hud preview <hud> --out DIR  a HUD kit HUD drawn over the retail player HUD,
                          PNG and JSON per state, and its checks; hud sheet
                          for every HUD (docs/tools/hud-kit/hud-kit.md)
  object <map> <tag>      object-family tag, its hlmt and default variant;
                          --all <map|all> validates every object-family tag
  strings <map>           localized text; --lang en, --tag name, --all, --disc iso
  effect <map> <tag>      print an effects-family tag (effe tree); --all <map|all> validates the family
                          (option --disc <iso>)
  lights <map>            the ligh tags a map defines (shape, colour, shadow flag)
                          and where each comes from; --all <map|all> checks the layout
                          (option --disc <iso>)
  shader <map> <tag>      print the material a shad resolves to (passes, textures,
                          constants, render state); --all <map|all> validates
                          every shad/stem/spas (options --disc <iso>)
  hs <map> [--script name] [--builtins] [--disc iso]
  hs --all [--disc iso]   verify all disc maps (codec symmetry and node counts)
  hs lsp                  the language server for Studio's HaloScript working
                          copies (.hsc; docs/formats/rules/rules-editors.md)
  extract-shaders --out DIR [--disc iso] [--force]
                          write every distinct vertex program (*.xvu) and pixel shader
                          definition (*.psdef) from the disc's maps to DIR, the corpus
                          for the shaders and d3d ignored tests (keep it out of the repo)
  (Output is never written over an existing file without --force, and never
  over the disc being read, a .iso/.xiso or anything holding a disc image.)

<map> is a disc map name (ascension) or a .map file. Without --disc, the
tools use $H2_DISC, then the Halo 2 .iso in the repo's disc/ folder.";

fn main() -> Result<()> {
    // The tag definitions, before any command reads one.
    tags::defs::install(tag_defs_data::FILES);
    let mut args = std::env::args().skip(1);
    let Some(cmd) = args.next() else {
        bail!("{USAGE}")
    };
    let rest: Vec<String> = args.collect();
    match cmd.as_str() {
        "-h" | "--help" | "help" => {
            println!("{USAGE}");
            Ok(())
        }
        "rules" => rules_cmd::run(rest),
        "variants" => variants_cmd::run(rest),
        "firefight" => firefight_cmd::run(rest),
        "forge" => forge_cmd::run(rest),
        "package" => package_cmd::run(rest),
        "sandbox" => sandbox_cmd::run(rest),
        "map" => map_testbuild::run(rest),
        "testmap" => testmap_cmd::run(rest),
        "tags" if tag_repo_cmd::handles(&rest) => tag_repo_cmd::run(rest),
        "tags" if tag_project_cmd::handles(&rest) => tag_project_cmd::run(rest),
        "maps" | "tags" | "tag" => maps::run(&cmd, rest),
        "sound" => sound::run(rest),
        "anim" => anim::run(rest),
        "collision" => collision::run(rest),
        "superbounce" => superbounce_cmd::run(rest),
        "siege" => siege_cmd::run(rest),
        "hud" => hud_cmd::run(rest),
        "object" => object::run(rest),
        "strings" => strings::run(rest),
        "effect" => effects::run(rest),
        "lights" => lights::run(rest),
        "shader" => shader::run(rest),
        "hs" => scripts::run(rest),
        "extract-shaders" => extract_shaders::run(rest),
        _ => bail!("h2-tools has no command {cmd:?}\n\n{USAGE}"),
    }
}
