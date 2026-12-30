//! The files of `content/vr` this was built with, for a `content/vr` of a
//! person's own where there is no checkout ([`content::own_vr`]).

macro_rules! files {
    ($($path:literal),* $(,)?) => {
        &[$(($path, include_str!(concat!("../../../../../../content/vr/", $path)))),*]
    };
}

pub(super) const FILES: &[(&str, &str)] = files![
    "grips/assault_bomb.grip.yaml",
    "grips/ball.grip.yaml",
    "grips/battle_rifle.grip.yaml",
    "grips/beam_rifle.grip.yaml",
    "grips/brute_plasma_rifle.grip.yaml",
    "grips/brute_shot.grip.yaml",
    "grips/covenant_carbine.grip.yaml",
    "grips/energy_blade.grip.yaml",
    "grips/flag.grip.yaml",
    "grips/flak_cannon.grip.yaml",
    "grips/jackal_shield.grip.yaml",
    "grips/magnum.grip.yaml",
    "grips/needler.grip.yaml",
    "grips/plasma_pistol.grip.yaml",
    "grips/plasma_rifle.grip.yaml",
    "grips/rocket_launcher.grip.yaml",
    "grips/sentinel_aggressor_beam.grip.yaml",
    "grips/shotgun.grip.yaml",
    "grips/smg.grip.yaml",
    "grips/sniper_rifle.grip.yaml",
    "package.toml",
    "sights/battle_rifle.sight.yaml",
    "sights/beam_rifle.sight.yaml",
    "sights/covenant_carbine.sight.yaml",
    "sights/sniper_rifle.sight.yaml",
    "tuning.vr.yaml",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_file_of_the_package_is_here() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content/vr");
        let mut there = vec!["package.toml".to_owned(), "tuning.vr.yaml".to_owned()];
        for folder in ["grips", "sights"] {
            for file in std::fs::read_dir(root.join(folder)).unwrap() {
                there.push(format!("{folder}/{}", file.unwrap().file_name().to_string_lossy()));
            }
        }
        there.sort();
        let mut here: Vec<&str> = FILES.iter().map(|f| f.0).collect();
        here.sort_unstable();
        assert_eq!(here, there);
    }
}
