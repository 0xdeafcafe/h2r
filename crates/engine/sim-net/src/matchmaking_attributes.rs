//! The title's attributes on the online matchmaking service: what a session
//! advertises, what a search asks for and what a found session reports.

/// The attributes a found session reports.
pub const REPORTED_ATTRIBUTES: u32 = 7;

pub trait ReportedAttributes {
    type Error;
    fn clear(&mut self, attribute: u32) -> Result<(), Self::Error>;
    fn reported(&mut self, attribute: u32) -> Result<u32, Self::Error>;
    fn store(&mut self, attribute: u32, value: u32) -> Result<(), Self::Error>;
}

/// Takes a found session's attributes from the service's result.
pub fn read_reported<R: ReportedAttributes>(result: &mut R) -> Result<(), R::Error> {
    for attribute in 0..REPORTED_ATTRIBUTES {
        result.clear(attribute)?;
    }
    for attribute in 0..REPORTED_ATTRIBUTES {
        let value = result.reported(attribute)?;
        result.store(attribute, value)?;
    }
    Ok(())
}

/// Whether a search parameter restricts the search.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Restriction {
    Any,
    Value,
}

impl Restriction {
    /// The service's data type for the parameter: null or an integer.
    pub const fn data_type(self) -> u32 {
        match self {
            Self::Any => 0x00f0_0000,
            Self::Value => 0,
        }
    }
}

const REQUIRED: std::ops::Range<u32> = 0..2;
const OPTIONAL: std::ops::Range<u32> = 2..4;
/// The search has one parameter for each level.
const FIRST_LEVEL_PARAMETER: u32 = 4;
/// This level's parameter also takes every level above it.
pub const TOP_LEVEL: i32 = 8;
pub const SEARCH_PARAMETERS: u32 = FIRST_LEVEL_PARAMETER + TOP_LEVEL as u32;

pub trait SearchParameters {
    type Error;
    fn required(&mut self, parameter: u32) -> Result<i32, Self::Error>;
    fn has_optional(&mut self, parameter: u32) -> Result<bool, Self::Error>;
    fn optional(&mut self, parameter: u32) -> Result<i32, Self::Error>;
    /// Whether the search names a level, asked for each `candidate`.
    fn has_level(&mut self, candidate: i32) -> Result<bool, Self::Error>;
    fn level(&mut self, candidate: i32) -> Result<i32, Self::Error>;
    fn begin(&mut self, parameter: u32, restriction: Restriction) -> Result<(), Self::Error>;
    fn finish(&mut self, parameter: u32, value: i64) -> Result<(), Self::Error>;
}

/// Lists a search's parameters for the service, and how many there are.
pub fn build_search<S: SearchParameters>(search: &mut S) -> Result<u32, S::Error> {
    for parameter in REQUIRED {
        search.begin(parameter, Restriction::Value)?;
        let value = search.required(parameter)?;
        search.finish(parameter, value.into())?;
    }
    for parameter in OPTIONAL {
        if search.has_optional(parameter)? {
            search.begin(parameter, Restriction::Value)?;
            let value = search.optional(parameter)?;
            search.finish(parameter, value.into())?;
        } else {
            search.begin(parameter, Restriction::Any)?;
            search.finish(parameter, 0)?;
        }
    }
    for (parameter, candidate) in (FIRST_LEVEL_PARAMETER..).zip(1..=TOP_LEVEL) {
        let wanted = search.has_level(candidate)? && {
            let level = search.level(candidate)?;
            level == candidate || candidate == TOP_LEVEL && level > TOP_LEVEL
        };
        let restriction = if wanted {
            Restriction::Value
        } else {
            Restriction::Any
        };
        search.begin(parameter, restriction)?;
        search.finish(parameter, i64::from(wanted))?;
    }
    Ok(SEARCH_PARAMETERS)
}

/// An identifier, a changed mark and a 64-bit value.
const ATTRIBUTE_BYTES: u32 = 16;
/// The session's word of flags, after its six numbers.
const FLAGS: u32 = 6;
/// Flags with an attribute each. One more attribute covers the rest.
const NAMED_FLAGS: u32 = 7;

#[derive(Clone, Copy, Debug)]
enum Advertised {
    Number(u32),
    AllFlags,
    Flag(u32),
    AnyOtherFlag,
}

/// Each advertised attribute's service identifier and source.
const ADVERTISED: [(u32, Advertised); 15] = [
    (1, Advertised::Number(0)),
    (2, Advertised::Number(1)),
    (3, Advertised::Number(2)),
    (5, Advertised::Number(3)),
    (6, Advertised::Number(4)),
    (7, Advertised::Number(5)),
    (8, Advertised::AllFlags),
    (9, Advertised::Flag(0)),
    (10, Advertised::Flag(1)),
    (11, Advertised::Flag(2)),
    (12, Advertised::Flag(3)),
    (13, Advertised::Flag(4)),
    (14, Advertised::Flag(5)),
    (15, Advertised::Flag(6)),
    (16, Advertised::AnyOtherFlag),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttributeValue {
    Number(i32),
    Flags(u32),
    Flag(bool),
    AnyFlag(bool),
}

impl AttributeValue {
    /// The 64-bit integer the service takes.
    pub fn integer(self) -> i64 {
        match self {
            Self::Number(value) => value.into(),
            Self::Flags(value) => value.into(),
            Self::Flag(value) | Self::AnyFlag(value) => value.into(),
        }
    }
}

pub trait SessionAttributes {
    type Error;
    /// Starts clearing the list, which has this many bytes and words.
    fn begin_clear(&mut self, bytes: u32, words: u32) -> Result<(), Self::Error>;
    /// Clears the next word, with `left` more to come.
    fn clear_word(&mut self, left: u32) -> Result<(), Self::Error>;
    fn end_clear(&mut self);
    /// Stores the attribute's identifier and marks it changed.
    fn begin(&mut self, attribute: u32, identifier: u32) -> Result<(), Self::Error>;
    /// A word of what the session advertises.
    fn advertised(&mut self, attribute: u32, word: u32) -> Result<u32, Self::Error>;
    fn finish(&mut self, attribute: u32, value: AttributeValue) -> Result<(), Self::Error>;
}

/// Lists a session's attributes for the service, and how many there are. The
/// list has room for `room` attributes, all cleared first.
pub fn build_session<S: SessionAttributes>(session: &mut S, room: u32) -> Result<u32, S::Error> {
    let bytes = room.wrapping_mul(ATTRIBUTE_BYTES);
    let words = bytes / 4;
    session.begin_clear(bytes, words)?;
    for left in (0..words).rev() {
        session.clear_word(left)?;
    }
    session.end_clear();
    for (attribute, (identifier, source)) in (0..).zip(ADVERTISED) {
        session.begin(attribute, identifier)?;
        let word = match source {
            Advertised::Number(word) => word,
            _ => FLAGS,
        };
        let word = session.advertised(attribute, word)?;
        let value = match source {
            Advertised::Number(_) => AttributeValue::Number(word as i32),
            Advertised::AllFlags => AttributeValue::Flags(word),
            Advertised::Flag(flag) => AttributeValue::Flag(word >> flag & 1 != 0),
            Advertised::AnyOtherFlag => AttributeValue::AnyFlag(word >> NAMED_FLAGS != 0),
        };
        session.finish(attribute, value)?;
    }
    Ok(ADVERTISED.len() as u32)
}
