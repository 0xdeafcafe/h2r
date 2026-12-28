//! Somebody's lines from your own Halo 3 disc, as it holds them: every `snd!`
//! whose path has one of the words, a WAV for each permutation, and a row for
//! each on the way out. With no folder it only tells the names. A sound that
//! does not read is told of on standard error, and the rest go on.
//!
//! ```text
//! cargo run --release -p h3-assets --example h3_speech -- halo3.iso cortana [FOLDER]
//! ```
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::BufReader;

use h3_assets::sounds::SoundSource;
use h3_map::{FourCc, disc, sound::Gestalt};

type Any = Box<dyn std::error::Error>;

fn main() -> Result<(), Any> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (iso, words, out) = match &args[..] {
        [iso, words] => (iso, words, None),
        [iso, words, out] => (iso, words, Some(out)),
        _ => return Err("expected halo3.iso WORD,WORD [FOLDER]".into()),
    };
    let words: Vec<&str> = words.split(',').collect();
    let open = || File::open(iso).map(BufReader::new);
    let mut seen = BTreeSet::new();
    println!("file\tmap\ttag\tpermutation\thz\tchannels\tcodec\tseconds");
    for (name, _) in disc::list_maps(open()?)? {
        let Some(stem) = name.strip_suffix(".map") else {
            continue;
        };
        let mut set = match disc::open_set(open, stem) {
            Ok(set) => set,
            Err(e) => {
                eprintln!("{stem}: {e}");
                continue;
            }
        };
        let snd = FourCc::new("snd!").ok_or("no such group")?;
        let mine: Vec<_> = set
            .main
            .tags_of_group(snd)
            .into_iter()
            .filter_map(|id| Some((id, set.main.tag_name(id)?.to_string())))
            .filter(|(_, name)| words.iter().any(|w| name.contains(w)))
            .filter(|(_, name)| seen.insert(name.clone()))
            .collect();
        if mine.is_empty() {
            continue;
        }
        let (play, zone) = (set.main.play()?, set.main.zone()?);
        let gestalt = Gestalt::read(&mut set.main)?;
        for (id, name) in mine {
            let Some(out) = out else {
                println!("\t{stem}\t{name}");
                continue;
            };
            fs::create_dir_all(out)?;
            let made = SoundSource::read(&mut set, &zone, &play, &gestalt, id).and_then(|src| {
                let pcm = src.pcm()?;
                Ok((src, pcm))
            });
            let (src, pcm) = match made {
                Ok(made) => made,
                Err(e) => {
                    eprintln!("{stem} {name}: {e}");
                    // Another map may hold it whole.
                    seen.remove(&name);
                    continue;
                }
            };
            let short = name.replace(['\\', ' '], "_");
            for (r, (range, all)) in src.sound().ranges.iter().zip(&pcm).enumerate() {
                for (p, (permutation, pcm)) in range.permutations.iter().zip(all).enumerate() {
                    let file = format!("{short}.r{r}p{p}.wav");
                    fs::write(format!("{out}/{file}"), pcm.to_wav())?;
                    println!(
                        "{file}\t{stem}\t{name}\t{}\t{}\t{}\tXMA2\t{:.2}",
                        permutation.name,
                        pcm.sample_rate,
                        pcm.channels,
                        pcm.frames() as f64 / f64::from(pcm.sample_rate)
                    );
                }
            }
        }
    }
    Ok(())
}
