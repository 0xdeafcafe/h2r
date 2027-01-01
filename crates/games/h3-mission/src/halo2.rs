//! What Halo 2 can be asked to do: its builtins by name, its value types,
//! and the engine's own globals.
//!
//! The executable holds signatures and no names. A name is known where a
//! Halo 2 script spells it, or from the identified rows of `hs`
//! (docs/formats/hs/haloscript.md, "Where a name comes from").

use std::collections::{BTreeMap, HashMap};

use hs::casts::types;
use hs::{Catalog, Learnt, Naming, Scenario};

use crate::{Result, invalid};

/// The value types whose index `hs` has no constant for.
pub mod ty {
    pub const SCRIPT: u16 = 10;
    pub const STRING_ID: u16 = 11;
    pub const SEATS: u16 = 12;
    pub const CUTSCENE_FLAG: u16 = 14;
    pub const COMMAND_SCRIPT: u16 = 21;
    pub const POINT: u16 = 28;
    pub const TAGS: std::ops::RangeInclusive<u16> = 32..=43;
    pub const UNIT: u16 = 51;
    pub const VEHICLE: u16 = 52;
}

/// One builtin a call can be compiled to.
#[derive(Clone, Copy, Debug)]
pub struct Builtin<'a> {
    pub index: u16,
    pub returns: u16,
    pub parameters: &'a [u16],
}

pub struct Halo2 {
    pub catalog: Catalog,
    pub naming: Naming,
    /// Name to the word a script holds for it, and its type.
    pub externals: BTreeMap<String, (u32, u16)>,
    by_name: HashMap<String, Vec<u16>>,
}

impl Halo2 {
    /// From Halo 2's `default.xbe` and the scenarios whose scripts name what
    /// is in it.
    pub fn read(xbe: &[u8], scenarios: &[Scenario]) -> Result<Self> {
        let exe = xbe::Xbe::parse(xbe).map_err(|e| invalid(format!("Halo 2's default.xbe: {e}")))?;
        let mut catalog = Catalog::from_xbe(&exe).map_err(|e| invalid(format!("Halo 2's builtins: {e}")))?.with_host_builtins();
        let mut externals = BTreeMap::new();
        for s in scenarios {
            catalog.observe(s).map_err(|e| invalid(format!("Halo 2's scripts: {e}")))?;
            externals.extend(s.engine_globals(&catalog));
        }
        Ok(Self::new(catalog, &Learnt::default(), externals))
    }

    pub fn new(catalog: Catalog, learnt: &Learnt, externals: BTreeMap<String, (u32, u16)>) -> Self {
        let naming = Naming::of(&catalog, learnt, None);
        let mut by_name: HashMap<String, Vec<u16>> = HashMap::new();
        for (i, f) in catalog.functions().iter().enumerate() {
            // An entry retail left empty runs nothing: better a counted stub.
            if f.evaluate() == hs::identified::DISCARDED {
                continue;
            }
            if let Some(name) = naming.name(i) {
                by_name.entry(name.to_owned()).or_default().push(i as u16);
            }
        }
        Self { catalog, naming, externals, by_name }
    }

    /// Every builtin called `name`: some share one and differ in what they take.
    pub fn named(&self, name: &str) -> impl Iterator<Item = Builtin<'_>> {
        let indices = self.by_name.get(name).map_or(&[][..], Vec::as_slice);
        indices.iter().filter_map(|&index| {
            let f = self.catalog.function(index).ok()?;
            Some(Builtin { index, returns: f.return_type(), parameters: f.parameters() })
        })
    }

    /// The builtin called `name` that takes `arguments`.
    pub fn taking(&self, name: &str, arguments: usize) -> Option<Builtin<'_>> {
        self.named(name).find(|b| b.parameters.len() == arguments)
    }

    /// How the source calls it: by name, or by index where the name and
    /// how many arguments follow do not say which.
    pub fn head(&self, name: &str, builtin: Builtin<'_>) -> String {
        let same = self.named(name).filter(|b| b.parameters.len() == builtin.parameters.len());
        if same.count() == 1 {
            return name.to_owned();
        }
        format!("#builtin:{}", builtin.index)
    }

    pub fn type_name(&self, t: u16) -> &str {
        self.catalog.type_name(t).unwrap_or("?")
    }

    /// Halo 2's type for one of Halo 3's, `None` where it has nothing like it.
    pub fn type_of(&self, halo3: &str) -> Option<u16> {
        let name = match halo3 {
            // A line of dialogue is a string ID in Halo 2.
            "ai_line" => "string_id",
            "point_reference" => "point reference",
            "render_model" => "render model",
            "effect_scenery" => "object",
            "effect_scenery_name" => "object_name",
            "special_form" | "function_name" | "unparsed" => return None,
            name => name,
        };
        self.catalog.types().iter().position(|t| t == name).map(|i| i as u16)
    }
}

/// Whether a value of the type is an object, by handle.
pub fn is_object(t: u16) -> bool {
    (types::OBJECT..=types::SCENERY).contains(&t)
}

/// Whether a value of the type names an object of the level.
pub fn is_object_name(t: u16) -> bool {
    (types::OBJECT_NAME..=types::SCENERY_NAME).contains(&t)
}

pub fn is_number(t: u16) -> bool {
    matches!(t, types::REAL | types::SHORT | types::LONG)
}
