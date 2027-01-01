use crate::{
    Result, Scenario, invalid,
    wire::{short, word},
};
use std::collections::BTreeMap;

/// Addresses verified for the documented retail XBE, not an H2V opcode set.
pub const FUNCTION_TABLE: u32 = 0x0047_44e0;
pub const FUNCTION_COUNT: u32 = 0x0044_f6bc;
pub const TYPE_NAMES: u32 = 0x0046_ff00;
pub const SCRIPT_KIND_NAMES: u32 = 0x0046_fff8;
pub const EXTERNAL_GLOBAL_TABLE: u32 = 0x0047_3468;

/// The builtin count of the retail executable. Host builtins follow it.
pub const RETAIL_BUILTINS: usize = 911;
/// The descriptor address of a host builtin: it has no descriptor in the
/// executable.
pub const HOST_DESCRIPTOR: u32 = u32::MAX;

const VOID: u16 = 4;
const REAL: u16 = 6;
const OBJECT: u16 = 50;

/// A builtin the host adds after retail's table: its name, return type,
/// parameter types and usage. It has no evaluator address; the VM runs it
/// only through a Rust body bound by name (docs/formats/hs/haloscript.md,
/// "Host builtins").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostBuiltin {
    pub name: &'static str,
    pub return_type: u16,
    pub parameters: &'static [u16],
    pub usage: &'static str,
}

/// The host builtins, in index order from [`RETAIL_BUILTINS`]. Append only:
/// a script compiled against one list runs against any longer one.
pub const HOST_BUILTINS: &[HostBuiltin] = &[
    HostBuiltin {
        name: "sun_set",
        return_type: VOID,
        parameters: &[REAL, REAL],
        usage: "(sun_set <yaw> <pitch>): points the render-only live sun, in degrees",
    },
    HostBuiltin {
        name: "sun_sweep",
        return_type: VOID,
        parameters: &[REAL, REAL, REAL],
        usage: "(sun_sweep <from_yaw> <to_yaw> <seconds>): sweeps the live sun's yaw, in degrees",
    },
    HostBuiltin {
        name: "sun_strength",
        return_type: VOID,
        parameters: &[REAL],
        usage: "(sun_strength <scale>): multiplies the live sun's strength (1: the tag's)",
    },
    HostBuiltin {
        name: "sun_reset",
        return_type: VOID,
        parameters: &[],
        usage: "(sun_reset): gives back the tag's sun at full strength",
    },
    HostBuiltin {
        name: "time_of_day_set",
        return_type: VOID,
        parameters: &[REAL],
        usage: "(time_of_day_set <hours>): sets the render-only time-of-day clock (0 to 24, wrapped), keeping its speed",
    },
    HostBuiltin {
        name: "time_of_day_speed",
        return_type: VOID,
        parameters: &[REAL],
        usage: "(time_of_day_speed <hours_per_second>): runs the time-of-day clock, in clock hours a game second (0 holds it)",
    },
    HostBuiltin {
        name: "time_of_day_fade",
        return_type: VOID,
        parameters: &[REAL, REAL],
        usage: "(time_of_day_fade <hours> <seconds>): glides the clock forward through the day to `hours` over `seconds` of game time, then holds it",
    },
    HostBuiltin {
        name: "time_of_day_get",
        return_type: REAL,
        parameters: &[],
        usage: "(time_of_day_get): the clock hour, 0 to 24; -1 when no time of day is set",
    },
    HostBuiltin {
        name: "cloud_cover_set",
        return_type: VOID,
        parameters: &[REAL],
        usage: "(cloud_cover_set <coverage>): sets the clouds' coverage, 0 to 1, like the clouds.coverage param",
    },
    HostBuiltin {
        name: "cloud_cover_fade",
        return_type: VOID,
        parameters: &[REAL, REAL],
        usage: "(cloud_cover_fade <coverage> <seconds>): glides the clouds' coverage to the target over `seconds` of game time, then holds it",
    },
    HostBuiltin {
        name: "render_exposure",
        return_type: VOID,
        parameters: &[REAL, REAL],
        usage: "(render_exposure <stops> <seconds>): takes a Halo 3 level's exposure to `stops` over `seconds` of game time and holds it",
    },
    HostBuiltin {
        name: "render_exposure_fade_out",
        return_type: VOID,
        parameters: &[REAL],
        usage: "(render_exposure_fade_out <seconds>): gives the exposure back to the level over `seconds` of game time",
    },
    HostBuiltin {
        name: "film_lights_set",
        return_type: VOID,
        parameters: &[REAL],
        usage: "(film_lights_set <darker>): takes a film's lights off every object, and makes all else `darker` stops darker",
    },
    HostBuiltin {
        name: "film_light_keep",
        return_type: VOID,
        parameters: &[OBJECT, REAL],
        usage: "(film_light_keep <object> <share>): leaves the object `share` of the level's light, 0 to 1",
    },
    HostBuiltin {
        name: "film_light_add",
        return_type: VOID,
        parameters: &[OBJECT, REAL, REAL, REAL, REAL, REAL, REAL],
        usage: "(film_light_add <object> <x> <y> <z> <red> <green> <blue>): lights the object from the side x y z points to",
    },
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Builtin {
    pub(crate) descriptor: u32,
    pub(crate) return_type: u16,
    /// 0, 1, 2 observed. Flag 2 includes custom argument evaluators.
    pub(crate) flags: u16,
    pub(crate) evaluate: u32,
    /// Optional usage text, NOT a name pointer.
    pub(crate) usage: Option<String>,
    pub(crate) parameters: Vec<u16>,
    /// Learned only from a scenario call's function-name token.
    pub(crate) name: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Catalog {
    pub(crate) functions: Vec<Builtin>,
    pub(crate) types: Vec<String>,
    pub(crate) script_kinds: Vec<String>,
    pub(crate) external_global_types: Vec<u16>,
}
impl Catalog {
    pub fn functions(&self) -> &[Builtin] {
        &self.functions
    }
    pub fn types(&self) -> &[String] {
        &self.types
    }
    pub fn script_kinds(&self) -> &[String] {
        &self.script_kinds
    }
    pub fn external_global_types(&self) -> &[u16] {
        &self.external_global_types
    }

    /// Read the supported retail executable. No table/string dump is compiled in.
    /// Version/entry/count/dispatch anchors reject unrelated binaries; this is
    /// not a cryptographic identity check or a general-purpose table scanner.
    pub fn from_xbe(x: &xbe::Xbe<'_>) -> Result<Self> {
        if x.certificate.title_id != 0x4d530064
            || x.entry != 0x002d0aee
            || x.certificate.version != 3
            || word(x.bytes_at(FUNCTION_COUNT, 4)?, 0) != 911
            || x.bytes_at(0x0020994d, 7)? != [0x8b, 0x14, 0x8d, 0xe0, 0x44, 0x47, 0x00]
        {
            return Err(invalid("unsupported XBE: retail HaloScript anchors differ"));
        }
        read_tables(
            &|at, len| Ok(x.bytes_at(at, len)?.to_vec()),
            &|at| x.section_containing(at).is_some_and(|s| s.flags.executable()),
        )
    }

    /// Read the same tables from a running game's memory: `read` gives
    /// `len` bytes at a guest address, `executable` says whether an
    /// address is in the program's code. The data tables are the
    /// executable's own, so the result equals [`Self::from_xbe`]'s. The
    /// builtin count anchors it; the code anchor `from_xbe` also checks
    /// is not read, since a recompiled image need not keep the code bytes.
    pub fn from_memory(
        read: &dyn Fn(u32, usize) -> Result<Vec<u8>>,
        executable: &dyn Fn(u32) -> bool,
    ) -> Result<Self> {
        if word(&read(FUNCTION_COUNT, 4)?, 0) != 911 {
            return Err(invalid("unsupported image: retail HaloScript anchors differ"));
        }
        read_tables(read, executable)
    }

    /// The catalog with [`HOST_BUILTINS`] appended after retail's table, at
    /// indices `RETAIL_BUILTINS + i`. Retail indices do not move. Appending
    /// to a catalog that has them already changes nothing.
    pub fn with_host_builtins(mut self) -> Self {
        if self.functions.len() != RETAIL_BUILTINS {
            return self;
        }
        for h in HOST_BUILTINS {
            self.functions.push(Builtin {
                descriptor: HOST_DESCRIPTOR,
                return_type: h.return_type,
                flags: 0,
                evaluate: 0,
                usage: Some(h.usage.to_owned()),
                parameters: h.parameters.to_vec(),
                name: Some(h.name.to_owned()),
            });
        }
        self
    }

    pub fn type_name(&self, ty: u16) -> Result<&str> {
        self.types
            .get(ty as usize)
            .map(String::as_str)
            .ok_or_else(|| invalid(format!("unknown type {ty}")))
    }
    pub fn function(&self, index: u16) -> Result<&Builtin> {
        self.functions
            .get(index as usize)
            .ok_or_else(|| invalid(format!("unknown builtin index {index}")))
    }

    /// Validate every live node, then merge names without partially changing the
    /// catalog on a conflicting spelling. Script-call heads are NOT builtins.
    pub fn observe(&mut self, scenario: &Scenario) -> Result<()> {
        scenario.validate(self)?;
        let names = scenario.builtin_names()?;
        for (&i, name) in &names {
            if self
                .function(i)?
                .name
                .as_ref()
                .is_some_and(|old| old != name)
            {
                return Err(invalid(format!("conflicting builtin name at index {i}")));
            }
        }
        for (i, name) in names {
            self.functions[i as usize].name = Some(name);
        }
        Ok(())
    }
    pub fn named_functions(&self) -> BTreeMap<u16, &str> {
        self.functions
            .iter()
            .enumerate()
            .filter_map(|(i, f)| f.name.as_deref().map(|n| (i as u16, n)))
            .collect()
    }
}
fn cstring(
    bytes_at: &dyn Fn(u32, usize) -> Result<Vec<u8>>,
    address: u32,
) -> Result<String> {
    let mut out = Vec::new();
    for i in 0..4096 {
        let at = address
            .checked_add(i)
            .ok_or_else(|| invalid("string address overflow"))?;
        let byte = bytes_at(at, 1)?[0];
        if byte == 0 {
            return String::from_utf8(out).map_err(|_| invalid("non-UTF-8 string"));
        }
        out.push(byte);
    }
    Err(invalid("unterminated string"))
}

impl Builtin {
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }
    pub fn usage(&self) -> Option<&str> {
        self.usage.as_deref()
    }
    pub fn parameters(&self) -> &[u16] {
        &self.parameters
    }

    pub fn descriptor(&self) -> u32 {
        self.descriptor
    }
    pub fn return_type(&self) -> u16 {
        self.return_type
    }
    pub fn flags(&self) -> u16 {
        self.flags
    }
    pub fn evaluate(&self) -> u32 {
        self.evaluate
    }
    /// Whether the host added this builtin ([`HOST_BUILTINS`]): it has no
    /// evaluator, and runs only through a bound Rust body.
    pub fn is_host(&self) -> bool {
        self.descriptor == HOST_DESCRIPTOR
    }
}

fn read_tables(
    bytes_at: &dyn Fn(u32, usize) -> Result<Vec<u8>>,
    executable: &dyn Fn(u32) -> bool,
) -> Result<Catalog> {
    let read_names = |base: u32, count: u32| -> Result<Vec<String>> {
        (0..count)
            .map(|i| cstring(bytes_at, word(&bytes_at(base + i * 4, 4)?, 0)))
            .collect()
    };
    let types = read_names(TYPE_NAMES, 62)?;
    let script_kinds = read_names(SCRIPT_KIND_NAMES, 6)?;
    let mut functions = Vec::with_capacity(911);
    for i in 0..911 {
        let address = word(&bytes_at(FUNCTION_TABLE + i * 4, 4)?, 0);
        let h = bytes_at(address, 14)?;
        let return_type = short(&h, 0);
        let count = short(&h, 12) as usize;
        if return_type >= 62 || count > 32 {
            return Err(invalid(format!("builtin {i}: invalid type/parameter count")));
        }
        let parameters: Vec<_> = bytes_at(address + 14, count * 2)?
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| short(b, 0))
            .collect();
        if parameters.iter().any(|&p| p >= 62) {
            return Err(invalid(format!("builtin {i}: invalid parameter type")));
        }
        let evaluate = word(&h, 4);
        if evaluate != 0 && !executable(evaluate) {
            return Err(invalid(format!(
                "builtin {i}: evaluation pointer is not executable"
            )));
        }
        functions.push(Builtin {
            descriptor: address,
            return_type,
            flags: short(&h, 2),
            evaluate,
            usage: (word(&h, 8) != 0)
                .then(|| cstring(bytes_at, word(&h, 8)))
                .transpose()?,
            parameters,
            name: None,
        });
    }
    let mut external_global_types = Vec::with_capacity(0x41d);
    for i in 0..0x41d {
        let address = word(&bytes_at(EXTERNAL_GLOBAL_TABLE + i * 4, 4)?, 0);
        let t = short(&bytes_at(address, 2)?, 0);
        if t >= 62 {
            return Err(invalid("invalid external-global type"));
        }
        external_global_types.push(t);
    }
    Ok(Catalog {
        functions,
        types,
        script_kinds,
        external_global_types,
    })
}
