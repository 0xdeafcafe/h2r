//! The scenario entry counts the engine sizes its state by
//! (docs/engine/sim-rewrite.md, "Headroom";
//! docs/engine/engine/netgame-equipment.md;
//! docs/tools/scenario-edit/scenario-editor.md section 6, "Add"): a value the
//! code takes, with retail's numbers in [`Limits::RETAIL`] and this engine's
//! in [`Limits::ENGINE`]. The editors refuse an entry past
//! [`Limits::ENGINE`] ([`crate::scenario_layout::BlockDef::max_count`]),
//! and the game allocates its state for the same count. An Xbox export
//! refuses a count past [`Limits::RETAIL`] (`tags::cache_export`).

/// How many object types retail's type table holds (`0x00468630`, 13
/// descriptor pointers): biped, vehicle, weapon, equipment, garbage,
/// projectile, scenery, machine, control, light fixture, sound scenery,
/// crate, creature, in that order. A placement block's object type is its
/// index here.
pub const OBJECT_TYPES: usize = 13;

/// The object types' names, by type, for messages.
pub const OBJECT_TYPE_NAMES: [&str; OBJECT_TYPES] = [
    "biped",
    "vehicle",
    "weapon",
    "equipment",
    "garbage",
    "projectile",
    "scenery",
    "machine",
    "control",
    "light fixture",
    "sound scenery",
    "crate",
    "creature",
];

/// The offset in the `scnr` root of each type's placement block (the
/// descriptor's `+0xa` word), or `None` for a type with none: garbage and
/// projectiles hold -1 there (E: the 13 descriptors at `0x00468630`).
pub const PLACEMENT_BLOCKS: [Option<u32>; OBJECT_TYPES] = [
    Some(0x60),
    Some(0x70),
    Some(0x90),
    Some(0x80),
    None,
    None,
    Some(0x50),
    Some(0xa8),
    Some(0xb8),
    Some(0xc8),
    Some(0xd8),
    Some(0x328),
    Some(0x368),
];

/// The most placements of one type any [`Limits`] may hold: the placement
/// index is a signed word in the object (`+0x1a`, `mov [edi+1Ah],cx` at
/// `0x000b7c87`) and in a scenario object name (`+0x22`), and the create
/// pass `0x000d5560` counts placements in a word (`inc eax; movsx ebx,ax`
/// at `0x000d5616`), which would turn negative at 32768.
pub const PLACEMENT_INDEX_MAX: usize = i16::MAX as usize;

/// The types whose objects keep their placement index (`0x000d5060` writes
/// it into the placement data only for the types in `0x1883`: biped,
/// vehicle, machine, crate, creature) and so send it in a network object
/// creation.
pub const NETWORK_INDEXED_TYPES: u32 = 0x1883;

/// The most placements of a [`NETWORK_INDEXED_TYPES`] type any [`Limits`]
/// may hold: the network object creation writes the placement index in 13
/// bits (`push 0Dh` at `0x000a66e0`, with a log past `0x2000` at
/// `0x000a66bc`; read back in 13 bits at `0x000a6862`), so a higher index
/// arrives as another placement on every client.
pub const NETWORK_PLACEMENT_MAX: usize = 1 << 13;

/// How many entries of a scenario block the engine keeps state for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Netgame equipment entries (`scnr+0x120`): one 8-byte state slot
    /// each, the entry index stored in its object's byte `+0xaf`.
    pub netgame_equipment: usize,
    /// Placements of each object type, by type ([`OBJECT_TYPES`]): the
    /// slots the placed-object mask of the re-create pass `0x000d5640`
    /// gives each type before the scenario's own count raises it
    /// (`sim_objects::placement_respawn`).
    pub placements: [usize; OBJECT_TYPES],
    /// Object names (`scnr+0x48`): one handle each in the table at
    /// `[0x4de2d0]`, by name (`sim_objects::object_names`).
    pub object_names: usize,
}

/// The most netgame equipment entries any [`Limits`] may hold: an object
/// keeps its entry's index in one byte (`+0xaf`, written `mov [ecx+0AFh],bl`
/// at `0x0015ac15`) and `0xff` there means none (`0x000b7db1`,
/// `0x00159bb9`), so indices run 0 to 254.
pub const NETGAME_EQUIPMENT_MAX: usize = 255;

/// The most placements of `object_type` any [`Limits`] may hold: none for
/// a type with no placement block, [`NETWORK_PLACEMENT_MAX`] for a type
/// whose objects carry their index over the network, else
/// [`PLACEMENT_INDEX_MAX`].
pub const fn placement_max(object_type: usize) -> usize {
    if object_type >= OBJECT_TYPES || PLACEMENT_BLOCKS[object_type].is_none() {
        0
    } else if NETWORK_INDEXED_TYPES & (1 << object_type) != 0 {
        NETWORK_PLACEMENT_MAX
    } else {
        PLACEMENT_INDEX_MAX
    }
}

const fn engine_placements() -> [usize; OBJECT_TYPES] {
    let mut out = [0; OBJECT_TYPES];
    let mut t = 0;
    while t < OBJECT_TYPES {
        out[t] = placement_max(t);
        t += 1;
    }
    out
}

impl Limits {
    /// Retail: the state array at `[0x4e9ae8]+0x7dc` is cleared for 100
    /// netgame equipment entries (`mov ecx,0C8h; rep stosd`, `0x0015acf4`)
    /// and no loop over it checks the count. The placements are the table
    /// at `0x0044074c` (13 dwords, by type), which `0x000d5640` sums into
    /// one mask of 5,176 bits without checking an index. The object name
    /// table is 640 handles (`0xa00` bytes, `0x000b6881`), a bound every
    /// reader repeats (`cmp ax,280h`, `0x000bb765`).
    pub const RETAIL: Limits = Limits {
        netgame_equipment: 100,
        placements: [128, 256, 128, 256, 0, 0, 2000, 400, 100, 500, 256, 1024, 128],
        object_names: 640,
    };

    /// This engine: as many netgame equipment entries as an object's
    /// index byte can name, as many placements of each type as its index
    /// can name ([`placement_max`]), and 2,048 object names (Halo 3's
    /// `120_halo` has 1,352). A map with retail's counts plays as on
    /// retail.
    pub const ENGINE: Limits =
        Limits { netgame_equipment: NETGAME_EQUIPMENT_MAX, placements: engine_placements(), object_names: 2048 };

    /// Whether `index` names a netgame equipment entry the engine keeps
    /// state for.
    pub const fn has_netgame_equipment(self, index: usize) -> bool {
        index < self.netgame_equipment
    }

    /// The placements of `object_type` these limits hold; 0 for a type
    /// outside the table.
    pub const fn placements_of(self, object_type: usize) -> usize {
        if object_type < OBJECT_TYPES { self.placements[object_type] } else { 0 }
    }
}

const _: () = assert!(Limits::ENGINE.netgame_equipment <= NETGAME_EQUIPMENT_MAX);
const _: () = assert!(Limits::RETAIL.netgame_equipment <= Limits::ENGINE.netgame_equipment);
const _: () = {
    let mut t = 0;
    while t < OBJECT_TYPES {
        assert!(Limits::RETAIL.placements[t] <= Limits::ENGINE.placements[t]);
        assert!(Limits::ENGINE.placements[t] <= placement_max(t));
        t += 1;
    }
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retail_holds_a_hundred_and_the_engine_every_byte_index() {
        assert_eq!(Limits::RETAIL.netgame_equipment, 100);
        assert_eq!(Limits::ENGINE.netgame_equipment, 255);
        assert!(Limits::ENGINE.has_netgame_equipment(254));
        assert!(!Limits::ENGINE.has_netgame_equipment(255), "0xff is no entry");
        assert!(!Limits::RETAIL.has_netgame_equipment(100));
    }

    #[test]
    fn ice_fields_fits_the_engine_and_not_retail() {
        // Halo PC's Ice Fields: 106 item and 24 vehicle spawns.
        let need = 106 + 24;
        assert!(need > Limits::RETAIL.netgame_equipment);
        assert!(need <= Limits::ENGINE.netgame_equipment);
    }

    #[test]
    fn the_placement_limits_follow_retail_and_the_index_widths() {
        // `0x0044074c`, summed: the mask `0x000d5640` clears is 0xa2 dwords.
        assert_eq!(Limits::RETAIL.placements.iter().sum::<usize>(), 5176);
        assert_eq!(Limits::RETAIL.placements_of(6), 2000, "scenery");
        assert_eq!(Limits::RETAIL.placements_of(13), 0);
        // A network-indexed type stops at 13 bits, the rest at a signed word.
        for (t, name) in OBJECT_TYPE_NAMES.iter().enumerate() {
            let want = match t {
                4 | 5 => 0,
                0 | 1 | 7 | 11 | 12 => 8192,
                _ => 32767,
            };
            assert_eq!(Limits::ENGINE.placements_of(t), want, "{name}");
            assert_eq!(PLACEMENT_BLOCKS[t].is_none(), want == 0, "{name}");
        }
    }

    #[test]
    fn the_editors_refuse_past_the_engine_limit_of_each_placement_block() {
        let blocks = crate::scenario_layout::BLOCKS.iter().filter_map(|b| Some((b, b.object_type? as usize)));
        let mut seen = 0;
        for (b, t) in blocks {
            assert_eq!(PLACEMENT_BLOCKS[t], Some(b.offset), "{}", b.label);
            assert_eq!(b.max_count, Some(Limits::ENGINE.placements_of(t)), "{}", b.label);
            assert!(b.max_count > Some(Limits::RETAIL.placements_of(t)), "{}", b.label);
            seen += 1;
        }
        assert_eq!(seen, 9, "the nine placement blocks the editor knows");
    }
}
