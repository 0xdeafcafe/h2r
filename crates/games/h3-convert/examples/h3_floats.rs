//! What each crate, vehicle, weapon and equipment of a Halo 3 map floats on:
//! its header's water density class, its heaviest body and what that body's
//! material gives.
//!
//! ```text
//! cargo run -p h3-convert --example h3_floats -- disc/halo3.iso zanzibar
//! ```

use h3_convert::object_water::{CLASS_AT, class_of};
use h3_convert::vehicles::physics_water;
use h3_map::{FourCc, disc};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let (image, name) = (args.next().ok_or("an image")?, args.next().ok_or("a map")?);
    let file = std::fs::File::open(image)?;
    let mut map = disc::open_map(file, &format!("maps/{name}.map"))?;
    let materials = h3_convert::materials::read_globals(&mut map)?;
    for m in materials.iter().filter(|m| m.water_drag.is_some()) {
        println!("material {} drag {:?}", m.name, m.water_drag);
    }
    for group in ["bloc", "vehi", "weap", "eqip", "scen"] {
        for id in map.tags_of_group(FourCc::new(group).ok_or("a group")?) {
            let bytes = map.read_tag(id)?;
            let head: Vec<String> = bytes.iter().skip(CLASS_AT - 3).take(8).map(|b| format!("{b:02x}")).collect();
            println!("{group} class {} bytes 18.. {} {}", class_of(&bytes), head.join(" "), map.tag_name(id).unwrap_or_default());
        }
    }
    for id in map.tags_of_group(FourCc::new("phmo").ok_or("a group")?) {
        let name = map.tag_name(id).unwrap_or_default().to_owned();
        println!("phmo {name} {:?}", physics_water(&mut map, id));
    }
    Ok(())
}
