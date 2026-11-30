//! The `native-fog` feature (docs/rewrites/native-render/world/native-water-fog.md): on with
//! the empty switch string.
#![cfg(feature = "native-render")]

use hooks::Switches;
use render_bridge::native_fog;

#[test]
fn it_is_on_by_default() {
    assert!(native_fog::on(&Switches::parse("").unwrap()));
}
