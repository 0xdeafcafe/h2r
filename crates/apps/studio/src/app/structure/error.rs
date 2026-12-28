//! Why a call on a map's structures or buildings came to nothing.

use std::fmt;

/// Why a mesh import or export did not start or finish. The API maps each
/// to its error code; the window shows the text.
#[derive(Debug, Clone, PartialEq)]
pub enum StructureError {
    /// A parameter is wrong (`INVALID_PARAMS`).
    Invalid(String),
    /// The state of the editor or the package refuses it (`REFUSED`).
    Refused(String),
    /// No map is open (`NO_DOCUMENT`).
    NoDocument(String),
    /// The work failed (`FAILED`).
    Failed(String),
}

impl fmt::Display for StructureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (Self::Invalid(m) | Self::Refused(m) | Self::NoDocument(m) | Self::Failed(m)) = self;
        f.write_str(m)
    }
}

impl std::error::Error for StructureError {}
