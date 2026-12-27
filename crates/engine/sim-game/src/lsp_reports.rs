//! Packed player and variant records in the post-game statistics report.
//! Transfer one field at a time so an overlapping record sees prior writes.

#[derive(Clone, Copy, Debug)]
pub enum PlayerRecord {
    Appearance,
    ControllerSettings,
}

/// Offsets in the input profile and the packed output record, respectively.
pub trait PlayerReport {
    type Error;

    fn clear(&mut self, bytes: u32) -> Result<(), Self::Error>;
    fn copy_word(&mut self, from: u32, to: u32) -> Result<(), Self::Error>;
    fn copy_option(&mut self, index: u32, from: u32, to: u32) -> Result<(), Self::Error>;
    fn delimit(&mut self, begin: u32, end: u32, end_offset: u32) -> Result<(), Self::Error>;
}

impl PlayerRecord {
    /// An absent profile still produces a delimited record with a zero payload.
    pub fn write<R: PlayerReport>(self, present: bool, report: &mut R) -> Result<(), R::Error> {
        let (options, begin, end) = match self {
            Self::Appearance => (4, *b"bpap", *b"epap"),
            Self::ControllerSettings => (3, *b"bcon", *b"econ"),
        };
        let end_offset = 8 + options;
        if present {
            report.copy_word(0, 4)?;
            for i in 0..options {
                report.copy_option(i, 4 + i, 8 + i)?;
            }
        } else {
            report.clear(end_offset + 4)?;
        }
        report.delimit(
            u32::from_be_bytes(begin),
            u32::from_be_bytes(end),
            end_offset,
        )
    }
}

#[derive(Clone, Copy, Debug)]
pub enum VariantMarker {
    Begin,
    BeginUniversal,
    EndUniversal,
    End,
}

/// The variant has a fixed name and a sparse selection of universal settings.
/// The destination packs the selected settings without their intervening fields.
pub trait VariantReport {
    type Error;

    fn marker(&mut self, marker: VariantMarker, at: u32, value: u32) -> Result<(), Self::Error>;
    fn copy_name(&mut self, from: u32, to: u32, words: u32) -> Result<(), Self::Error>;
    fn copy_word(&mut self, index: usize, from: u32, to: u32) -> Result<(), Self::Error>;
    fn copy_byte(&mut self, index: usize, from: u32, to: u32) -> Result<(), Self::Error>;
}

pub fn load_game_variant<R: VariantReport>(report: &mut R) -> Result<(), R::Error> {
    use VariantMarker::*;
    report.marker(Begin, 0, u32::from_be_bytes(*b"bgvr"))?;
    report.copy_name(4, 4, 16)?;
    report.copy_word(0, 0x44, 0x44)?;
    report.marker(BeginUniversal, 0x48, u32::from_be_bytes(*b"buvr"))?;
    for (i, offset) in [0x4c, 0x50, 0x54, 0x74, 0x80].into_iter().enumerate() {
        report.copy_word(i + 1, offset, 0x4c + 4 * i as u32)?;
    }
    for (i, offset) in [0xd4, 0xd6, 0xd7].into_iter().enumerate() {
        report.copy_byte(i, offset, 0x60 + i as u32)?;
    }
    report.marker(EndUniversal, 0x63, u32::from_be_bytes(*b"euvr"))?;
    report.marker(End, 0x67, u32::from_be_bytes(*b"egvr"))
}
