//! Somebody's lines from your own Halo 1 disc, as it holds them: every `snd!`
//! whose path has one of the words, a WAV for each permutation, and a row for
//! each on the way out. With no folder it only tells the rows.
//!
//! ```text
//! cargo run --release -p h1-assets --example h1_speech -- halo1.iso cortana [FOLDER]
//! ```
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{BufReader, Cursor};

use h1_assets::sounds::decode_all;
use h1_assets::sounds::h1::{SND, Sound};
use h1_map::{H1Map, disc::Disc};

type Any = Box<dyn std::error::Error>;

fn main() -> Result<(), Any> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (iso, words, out) = match &args[..] {
        [iso, words] => (iso, words, None),
        [iso, words, out] => (iso, words, Some(out)),
        _ => return Err("expected halo1.iso WORD,WORD [FOLDER]".into()),
    };
    let words: Vec<&str> = words.split(',').collect();
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(iso)?))?;
    let disc = Disc::open(&mut iso)?;
    let mut seen = BTreeSet::new();
    println!("file\tmap\ttag\tpermutation\thz\tchannels\tcodec\tseconds");
    for entry in &disc.maps {
        let stem = h1_map::disc::map_stem(entry).to_string();
        let map = H1Map::from_reader(Cursor::new(iso.read(entry)?))?;
        let mine = |name: &str| words.iter().any(|w| name.contains(w));
        for tag in map
            .tags()
            .iter()
            .filter(|t| t.group == SND && mine(&t.name))
        {
            if !seen.insert(tag.name.clone()) {
                continue;
            }
            let sound = Sound::read(&map, tag)?;
            let short = tag.name.replace(['\\', ' '], "_");
            for (range, permutation, pcm) in decode_all(&sound, map.bytes())? {
                let file = format!("{short}.r{range}p{permutation}.wav");
                if let Some(out) = out {
                    fs::create_dir_all(out)?;
                    fs::write(format!("{out}/{file}"), pcm.wav())?;
                }
                let name = &sound.pitch_ranges[range].permutations[permutation].name;
                println!(
                    "{file}\t{stem}\t{}\t{name}\t{}\t{}\t{:?}\t{:.2}",
                    tag.name,
                    pcm.rate,
                    pcm.channels,
                    sound.compression,
                    pcm.seconds()
                );
            }
        }
    }
    Ok(())
}
