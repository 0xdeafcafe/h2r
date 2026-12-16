//! The store's side of the `.h2variant` format 2 bundle
//! (`variants::portable`, which owns the format): the bundle's script hash.
//! A Live preset arrives as a whole bundle, its script's IR in it.

use content_hash::Sha256;
pub use variants::portable::{
    Author, Bundle, EXTENSION, FORMAT, MAX_IR, MapSuggestion, ScriptPart, VERSION, base64_decode, base64_encode,
};

/// The full hash a bundle's script carries.
pub fn script_hash(b: &Bundle) -> Option<Sha256> {
    b.script.as_ref().and_then(|s| s.hash.parse().ok())
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
