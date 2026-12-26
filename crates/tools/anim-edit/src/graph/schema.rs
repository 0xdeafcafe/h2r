//! Where a graph's lists and the fields an edit writes are
//! (`tag-defs-data/defs/jmad.txt`, whose names these are).

use tags::anim::{
    ACTION_SIZE, ANIMATION_SIZE, CLASS_SIZE, HEADER_SIZE, INHERITANCE_SIZE, MODE_SIZE,
    REFERENCE_SIZE, TYPE_SIZE, hdr,
};

use self::Store::{Byte, Half, Name};

/// How a field is stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Store {
    Name,
    Half,
    Byte,
}

/// A list's place in its owner and how its entries lie.
#[derive(Debug)]
pub(super) struct Row {
    pub name: &'static str,
    /// Where the owner keeps its count and address.
    pub at: u32,
    pub size: u32,
    /// The game finds an entry by the string ID it starts with, so the
    /// entries are in its order.
    pub by_name: bool,
    pub fields: &'static [(&'static str, u32, Store)],
    pub lists: &'static [Row],
}

impl Row {
    pub fn list(&self, name: &str) -> Result<&'static Row, String> {
        // A `Row` is only ever one of the statics below.
        self.lists
            .iter()
            .find(|l| l.name == name)
            .ok_or_else(|| format!("{} has no list {name}", self.name))
    }

    pub fn field(&self, name: &str) -> Result<(u32, Store), String> {
        let field = self.fields.iter().find(|f| f.0 == name);
        field
            .map(|f| (f.1, f.2))
            .ok_or_else(|| format!("{} has no field {name}", self.name))
    }
}

const fn row(
    name: &'static str,
    at: usize,
    size: usize,
    fields: &'static [(&'static str, u32, Store)],
    lists: &'static [Row],
) -> Row {
    Row {
        name,
        at: at as u32,
        size: size as u32,
        by_name: false,
        fields,
        lists,
    }
}

/// A list the game searches by name (`0x001dd560`).
const fn searched(
    name: &'static str,
    at: usize,
    size: usize,
    fields: &'static [(&'static str, u32, Store)],
    lists: &'static [Row],
) -> Row {
    Row {
        name,
        at: at as u32,
        size: size as u32,
        by_name: true,
        fields,
        lists,
    }
}

const PLAY: &[(&str, u32, Store)] = &[
    ("name", 0, Name),
    ("graph_index", 4, Half),
    ("animation_index", 6, Half),
];
const LABELLED: &[(&str, u32, Store)] = &[
    ("label", 0, Name),
    ("graph_index", 4, Half),
    ("animation_index", 6, Half),
];
const IK: &[(&str, u32, Store)] = &[("marker", 0, Name), ("attach_to_marker", 4, Name)];

pub(super) static GRAPH: Row = row(
    "the graph",
    0,
    HEADER_SIZE,
    &[],
    &[
        row(
            "sound_references",
            hdr::SOUND_REFS,
            REFERENCE_SIZE,
            &[],
            &[],
        ),
        row(
            "effect_references",
            hdr::EFFECT_REFS,
            REFERENCE_SIZE,
            &[],
            &[],
        ),
        row(
            "animations",
            hdr::ANIMATIONS,
            ANIMATION_SIZE,
            &[
                ("name", 0, Name),
                ("animation_type", 0x10, Byte),
                ("frame_count", 0x14, Half),
                ("loop_frame", 0x2e, Half),
                ("linked_animation_a", 0x30, Half),
                ("linked_animation_b", 0x32, Half),
            ],
            &[
                row(
                    "frame_events",
                    0x4c,
                    4,
                    &[("event_type", 0, Half), ("frame", 2, Half)],
                    &[],
                ),
                row(
                    "sound_events",
                    0x54,
                    8,
                    &[
                        ("sound", 0, Half),
                        ("frame", 2, Half),
                        ("marker_name", 4, Name),
                    ],
                    &[],
                ),
                row(
                    "effect_events",
                    0x5c,
                    4,
                    &[("effect", 0, Half), ("frame", 2, Half)],
                    &[],
                ),
            ],
        ),
        searched(
            "modes",
            hdr::MODES,
            MODE_SIZE,
            &[("name", 0, Name)],
            &[
                searched(
                    "classes",
                    4,
                    CLASS_SIZE,
                    &[("name", 0, Name)],
                    &[
                        searched(
                            "types",
                            4,
                            TYPE_SIZE,
                            &[("name", 0, Name)],
                            &[
                                searched("actions", 4, ACTION_SIZE, PLAY, &[]),
                                searched("overlays", 0xc, ACTION_SIZE, LABELLED, &[]),
                                searched(
                                    "death_and_damage",
                                    0x14,
                                    0xc,
                                    &[("label", 0, Name)],
                                    &[row(
                                        "directions",
                                        4,
                                        8,
                                        &[],
                                        &[row(
                                            "regions",
                                            0,
                                            4,
                                            &[
                                                ("graph_index", 0, Half),
                                                ("animation_index", 2, Half),
                                            ],
                                            &[],
                                        )],
                                    )],
                                ),
                                row(
                                    "transitions",
                                    0x1c,
                                    0x14,
                                    &[
                                        ("full_name", 0, Name),
                                        ("state_name", 4, Name),
                                        ("index_a", 0xa, Byte),
                                        ("index_b", 0xb, Byte),
                                    ],
                                    &[row(
                                        "destinations",
                                        0xc,
                                        0x14,
                                        &[
                                            ("full_name", 0, Name),
                                            ("mode_name", 4, Name),
                                            ("state_name", 8, Name),
                                            ("frame_event_link", 0xc, Byte),
                                            ("index_a", 0xe, Byte),
                                            ("index_b", 0xf, Byte),
                                            ("graph_index", 0x10, Half),
                                            ("animation_index", 0x12, Half),
                                        ],
                                        &[],
                                    )],
                                ),
                                row("preloaded_resources_a", 0x24, 4, &[], &[]),
                                row("preloaded_resources_b", 0x2c, 4, &[], &[]),
                            ],
                        ),
                        row("weapon_ik", 0xc, 8, IK, &[]),
                    ],
                ),
                row("mode_ik", 0xc, 8, IK, &[]),
            ],
        ),
        row("vehicle_suspension", hdr::UNMODELLED_A, 0x28, LABELLED, &[]),
        row("object_overlays", hdr::UNMODELLED_B, 0x14, LABELLED, &[]),
        row("inheritance", hdr::INHERITANCE, INHERITANCE_SIZE, &[], &[]),
    ],
);
