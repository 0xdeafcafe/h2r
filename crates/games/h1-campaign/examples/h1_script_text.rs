//! A Halo 1 level's own scripts as text, to read beside what the running game
//! waits for. Nothing of it belongs in the repository.
//!
//! ```text
//! cargo run -p h1-campaign --example h1_script_text -- disc/halo1.iso OUT-FOLDER
//! ```
use std::fs::File;
use std::io::{BufReader, Cursor};
use std::path::PathBuf;

use h1_campaign::scripts::{Catalog, Tables, decompile::decompile};

fn main() {
    let mut args = std::env::args().skip(1);
    let (Some(iso), Some(out)) = (args.next(), args.next().map(PathBuf::from)) else {
        panic!("usage: h1_script_text HALO1.ISO OUT-FOLDER");
    };
    std::fs::create_dir_all(&out).unwrap();
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(iso).unwrap())).unwrap();
    let e = iso.find("/default.xbe").unwrap();
    let catalog = Catalog::from_xbe(&xbe::Xbe::parse(&iso.read(&e).unwrap()).unwrap()).unwrap();
    let d = h1_map::disc::Disc::open(&mut iso).unwrap();
    for level in h1_map::disc::CAMPAIGN_LEVELS {
        let e = d.map(level).unwrap().clone();
        let h1 = h1_map::H1Map::from_reader(Cursor::new(iso.read(&e).unwrap())).unwrap();
        let tables = Tables::read(&h1).unwrap();
        let text = decompile(&tables, &catalog).unwrap().source;
        println!("{level}: {} bytes", text.len());
        std::fs::write(out.join(format!("{level}.hsc")), text).unwrap();
    }
}
