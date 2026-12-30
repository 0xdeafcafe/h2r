//! The names files and packages are given on disk, and the folder a new
//! package's or level's own tags go in (`content::package::space`).

pub use content::package::slug_of;

/// The space of the package or level called `name`, which is being made: its
/// own from here on, whatever it is called later.
pub fn new_space(name: &str) -> Result<String, String> {
    Ok(content::package::space_of(name, new_id()?))
}

/// 4 random bytes.
fn random_id() -> Result<[u8; 4], String> {
    let mut id = [0u8; 4];
    host_shell::random(&mut id).map_err(|e| format!("no random name could be made for its tags: {e}"))?;
    Ok(id)
}

#[cfg(not(test))]
fn new_id() -> Result<[u8; 4], String> {
    random_id()
}

/// Tests write down the paths of the tags they make, so every id is this one:
/// a mod called Mine keeps its tags in `halo2\user\mine-00000001`.
#[cfg(test)]
fn new_id() -> Result<[u8; 4], String> {
    Ok([0, 0, 0, 1])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_of_one_name_have_folders_of_their_own() {
        let [a, b] = [(); 2].map(|()| content::package::space_of("Better sniper", random_id().unwrap()));
        assert!(content::package::valid_space(&a) && a.starts_with("better-sniper-"), "{a}");
        assert_ne!(a, b);
        assert_eq!(new_space("Mine").unwrap(), "mine-00000001");
    }
}
