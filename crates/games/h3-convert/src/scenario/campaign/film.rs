//! A campaign level that holds only a film (`h3_map::campaign::Cutscene`).
//! Its own scripts play the film, which is not converted, so none of them
//! is linked. What the level needs to be walked is written here: the
//! startup that hands the camera to the player, and a profile to start with.
use super::*;

/// Halo 2 enters a campaign level faded out until a script fades it in.
const STARTUP: &str = "film_level_start";

pub(super) fn startup(root: &mut Block) -> Result<()> {
    let mut nodes = fade::Syntax::new();
    // The other openings all carry this global, zero without a setter.
    let init = nodes.push(7, 7, 9, u32::MAX, 0);
    let mut globals = Block::zeroed(0x28);
    name32(&mut globals, 0, "g_player_start_pitch")?;
    globals.put_u16(0x20, 7).put_u32(0x24, fade::datum(init));
    let (begin, wait) = fade::player_gate(&mut nodes, &[])?;
    fade::append_handoff(&mut nodes, wait, &fade::Transition::plain());
    let mut script = Block::zeroed(0x28);
    name32(&mut script, 0, STARTUP)?;
    script
        .put_u16(0x20, 0)
        .put_u16(0x22, 4)
        .put_u32(0x24, fade::datum(begin));
    fade::install(root, nodes, script, globals);
    Ok(())
}

/// The level's own starting profiles, each weapon that does not resolve
/// named in `lost` and its profile left unarmed. A level with none gets one
/// unarmed profile, since the starts name it.
pub(super) fn profiles(
    rows: &[Struct],
    source: &[Profile],
    resolve: Items<'_>,
    refs: &mut Refs,
    lost: &mut Vec<String>,
) -> Result<Vec<Block>> {
    let mut out = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let made = match source.get(i) {
            Some(p) => profile(row, p, resolve, refs),
            None => Err(invalid(format!("profile {i} was not read"))),
        };
        out.push(match made {
            Ok(b) => b,
            Err(why) => {
                lost.push(format!("{why}; its player starts unarmed"));
                unarmed()?
            }
        });
    }
    if out.is_empty() {
        out.push(unarmed()?);
    }
    Ok(out)
}

fn unarmed() -> Result<Block> {
    let mut b = Block::zeroed(PROFILE);
    name32(&mut b, 0, "unarmed")?;
    b.tag_ref(0x28, map::TagId::NULL);
    b.tag_ref(0x34, map::TagId::NULL);
    Ok(b)
}

/// The name's part that fits a flag's 32 bytes. No script reads the flags
/// of a film level, so a longer name only loses its tail.
pub(super) fn flag_name(name: &str) -> &str {
    let mut end = name.len().min(32);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    &name[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_startup_waits_for_a_player_then_fades_the_level_in() {
        let mut root = Block::zeroed(0x3e0);
        startup(&mut root).unwrap();
        let scenario = fade::tests::decode(&root);
        assert_eq!(scenario.scripts().len(), 1);
        let script = scenario.script(STARTUP).unwrap();
        assert_eq!((script.kind(), script.return_type()), (0, 4));
        let names = scenario.builtin_names().unwrap();
        let get = |id| scenario.node(id).unwrap();
        let mut next = get(hs::Datum(get(script.root()).data())).next();
        let mut calls = Vec::new();
        while next != hs::Datum::NULL {
            calls.push(names[&get(next).opcode()].to_owned());
            next = get(next).next();
        }
        assert_eq!(
            calls,
            [
                "sleep_until",
                "cinematic_stop",
                "camera_control",
                "sleep",
                "sleep",
                "fade_in",
                "sleep"
            ]
        );
    }

    #[test]
    fn a_level_without_profiles_starts_its_player_unarmed() {
        let (mut refs, mut lost) = (Refs::new(), Vec::new());
        let made = profiles(&[], &[], &|_| Err("no weapons".into()), &mut refs, &mut lost).unwrap();
        assert_eq!(made.len(), 1);
        assert!(lost.is_empty());
        assert!(made[0].bytes.starts_with(b"unarmed\0"));
    }

    #[test]
    fn a_flag_name_is_cut_to_its_field() {
        assert_eq!(flag_name("short"), "short");
        assert_eq!(flag_name(&"a".repeat(40)).len(), 32);
        assert_eq!(flag_name(&"é".repeat(17)).len(), 32);
        assert_eq!(flag_name(&format!("a{}", "é".repeat(17))).len(), 31);
    }
}
