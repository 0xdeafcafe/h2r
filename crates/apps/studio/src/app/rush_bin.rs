//! Which `rush` the Chat runs, and whether it is new enough.
//!
//! The Chat's view is `rush open <id> --hosted --bare`; `--bare` is Rush
//! 0.1.0-beta.41 and later. Studio resolves the executable in a fixed order
//! (`search_dirs`), asks it for `--version` once per open (`Version::parse`)
//! and refuses an older one with its version, its path and the update
//! command (`check_output`), rather than passing the flag to a Rush that
//! rejects it (docs/apps/studio/studio-chat.md).

use std::cmp::Ordering;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// The command that updates a Homebrew Rush.
pub const UPDATE: &str = "brew upgrade rush";

/// A Rush version: `major.minor.patch` and an optional `-name.number`
/// pre-release (`0.1.0-beta.41`). A pre-release is older than its release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub pre: Option<(String, u64)>,
}

impl Version {
    /// The first Rush whose `open` takes `--bare`.
    pub fn min() -> Self {
        Self { major: 0, minor: 1, patch: 0, pre: Some(("beta".into(), 41)) }
    }

    /// The version in the output of `rush --version` (`rush 0.1.0-beta.41
    /// (57b303767b01)`): the first word that starts with a digit.
    pub fn parse(text: &str) -> Option<Self> {
        let word = text.split_whitespace().find(|w| w.starts_with(|c: char| c.is_ascii_digit()))?;
        let (core, pre) = match word.split_once('-') {
            Some((core, pre)) => (core, Some(pre)),
            None => (word, None),
        };
        let mut nums = core.split('.').map(|n| n.parse::<u64>().ok());
        let (major, minor, patch) = (nums.next()??, nums.next()??, nums.next()??);
        if nums.next().is_some() {
            return None;
        }
        let pre = match pre {
            None => None,
            Some(p) => {
                let (name, n) = p.split_once('.')?;
                Some((name.to_owned(), n.parse().ok()?))
            }
        };
        Some(Self { major, minor, patch, pre })
    }

    /// Oldest to newest; a pre-release sorts before its release.
    pub fn compare(&self, other: &Self) -> Ordering {
        let core = |v: &Self| (v.major, v.minor, v.patch);
        core(self).cmp(&core(other)).then_with(|| match (&self.pre, &other.pre) {
            (None, None) => Ordering::Equal,
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (Some(a), Some(b)) => a.cmp(b),
        })
    }

    /// The first Rush whose `session wait`, `needs` and `answer` the
    /// Director drives (0.1.0-beta.47, the version its commands were read from).
    pub fn min_director() -> Self {
        Self { major: 0, minor: 1, patch: 0, pre: Some(("beta".into(), 47)) }
    }

    /// Takes `open --bare`.
    pub fn is_current(&self) -> bool {
        self.compare(&Self::min()) != Ordering::Less
    }

    pub fn show(&self) -> String {
        match &self.pre {
            Some((n, v)) => format!("{}.{}.{}-{n}.{v}", self.major, self.minor, self.patch),
            None => format!("{}.{}.{}", self.major, self.minor, self.patch),
        }
    }
}

/// The folders searched for `rush`, in order: Homebrew, the user's own
/// `~/.local/bin`, the app's PATH, then `/usr/local/bin` and `~/.cargo/bin`.
/// A shell on this Mac resolves the same Rush; a Studio opened from Finder
/// has a short PATH that would otherwise pick another install.
pub fn search_dirs(path: &OsStr, home: Option<&Path>) -> Vec<PathBuf> {
    let mut dirs = vec![PathBuf::from("/opt/homebrew/bin")];
    if let Some(home) = home {
        dirs.push(home.join(".local/bin"));
    }
    dirs.extend(std::env::split_paths(path));
    dirs.push(PathBuf::from("/usr/local/bin"));
    if let Some(home) = home {
        dirs.push(home.join(".cargo/bin"));
    }
    let mut seen: Vec<PathBuf> = Vec::new();
    dirs.retain(|d| {
        let new = !seen.contains(d);
        seen.push(d.clone());
        new
    });
    dirs
}

/// The check on `rush --version`'s answer: `Ok` when the Chat's view will
/// run, else the text for the Chat tab (version found, path, update command).
pub fn check_output(path: &Path, ok: bool, output: &str) -> Result<(), String> {
    let min = Version::min().show();
    match (ok, Version::parse(output)) {
        (true, Some(v)) if v.is_current() => Ok(()),
        (true, Some(v)) => Err(format!(
            "The Chat needs Rush {min} or later (its view takes --bare). Studio found Rush {} at {}. Update it with: {UPDATE}",
            v.show(),
            path.display()
        )),
        _ => Err(format!(
            "Studio could not read the version of the Rush at {} (`rush --version` said: {}). The Chat needs Rush {min} or later. Update it with: {UPDATE}",
            path.display(),
            output.trim()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    #[test]
    fn rush_version_line_parses() {
        let f = v("rush 0.1.0-beta.41 (57b303767b01)");
        assert_eq!(f, Version { major: 0, minor: 1, patch: 0, pre: Some(("beta".into(), 41)) });
        assert_eq!(v("rush 1.2.3").pre, None);
        assert_eq!(Version::parse("rush"), None);
        assert_eq!(Version::parse("rush 1.2"), None);
        assert_eq!(Version::parse("rush 1.2.3.4"), None);
        assert_eq!(Version::parse("rush 0.1.0-beta.x"), None);
    }

    #[test]
    fn rush_version_compares_pre_releases_and_releases() {
        assert!(v("rush 0.1.0-beta.41").is_current());
        assert!(v("rush 0.1.0-beta.42").is_current());
        assert!(v("rush 0.1.0").is_current());
        assert!(v("rush 0.2.0-beta.1").is_current());
        assert!(!v("rush 0.1.0-beta.40").is_current());
        assert!(!v("rush 0.1.0-beta.9").is_current());
        assert!(!v("rush 0.0.9").is_current());
        assert_eq!(v("rush 0.1.0-beta.5").compare(&v("rush 0.1.0")), Ordering::Less);
    }

    #[test]
    fn rush_old_version_says_version_path_and_update() {
        let err = check_output(Path::new("/usr/local/bin/rush"), true, "rush 0.1.0-beta.30 (abc)").unwrap_err();
        assert!(err.contains("0.1.0-beta.30") && err.contains("/usr/local/bin/rush") && err.contains("brew upgrade rush"), "{err}");
        assert!(err.contains("0.1.0-beta.41"), "{err}");
        assert!(check_output(Path::new("/x/rush"), true, "rush 0.1.0-beta.41 (abc)").is_ok());
        let err = check_output(Path::new("/x/rush"), false, "boom").unwrap_err();
        assert!(err.contains("/x/rush") && err.contains("boom") && err.contains("brew upgrade rush"), "{err}");
    }

    #[test]
    fn rush_search_order_prefers_homebrew_then_local_then_path() {
        let dirs = search_dirs("/usr/bin:/opt/homebrew/bin:/bin".as_ref(), Some(Path::new("/Users/u")));
        let want: Vec<PathBuf> =
            ["/opt/homebrew/bin", "/Users/u/.local/bin", "/usr/bin", "/bin", "/usr/local/bin", "/Users/u/.cargo/bin"]
                .map(PathBuf::from)
                .into();
        assert_eq!(dirs, want);
    }
}
