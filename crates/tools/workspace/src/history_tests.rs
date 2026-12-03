//! The project history over a real `git` (history.rs).
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::history::{self, Change, Error, Repo};

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("workspace-history-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    // Resolved, so a path compares equal to what `git` reports.
    d.canonicalize().unwrap()
}

fn config(root: &Path) {
    for (k, v) in [
        ("user.name", "Test Author"),
        ("user.email", "test@example.com"),
    ] {
        let ok = Command::new("git")
            .current_dir(root)
            .args(["config", k, v])
            .status()
            .unwrap();
        assert!(ok.success());
    }
}

fn put(root: &Path, rel: &str, bytes: &[u8]) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, bytes).unwrap();
}

/// A PNG-looking file: the signature, a NUL, then `tag`.
fn png(tag: u8) -> Vec<u8> {
    let mut b = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0];
    b.extend([tag; 64]);
    b
}

const SIDECAR: &str = "kind: bitmap\nname: grip\nformat: dxt1\nmips: 4\n";

/// A repository with the bitmap and its sidecar committed.
fn project(name: &str) -> (PathBuf, Repo) {
    let root = temp(name);
    let repo = history::init(&root).unwrap();
    config(&root);
    put(&root, "bitmaps/grip.png", &png(1));
    put(&root, "bitmaps/grip.yaml", SIDECAR.as_bytes());
    repo.stage(&[]).unwrap();
    repo.commit("First commit").unwrap();
    (root, repo)
}

#[test]
fn init_writes_the_ignore_and_attribute_rules_before_any_asset() {
    let root = temp("init");
    let repo = history::init(&root).unwrap();
    assert_eq!(repo.root(), root);
    let ignore = std::fs::read_to_string(root.join(".gitignore")).unwrap();
    assert!(ignore.contains("/maps/") && ignore.contains("*.map"));
    let attributes = std::fs::read_to_string(root.join(".gitattributes")).unwrap();
    assert!(attributes.contains("*.png filter=lfs diff=lfs merge=lfs -text"));
    assert!(attributes.contains("*.wav filter=lfs"));
    // A built map and a package's output are derived: not even untracked.
    put(&root, "maps/yard/yard.map", b"derived");
    put(&root, "out/x.h2package", b"derived");
    put(&root, "bitmaps/grip.yaml", SIDECAR.as_bytes());
    let paths: Vec<String> = repo
        .status()
        .unwrap()
        .entries
        .into_iter()
        .map(|e| e.path)
        .collect();
    assert_eq!(paths, [".gitattributes", ".gitignore", "bitmaps/grip.yaml"]);
    // No commit is made for the user; there is no branch history yet.
    assert!(!repo.status().unwrap().has_commits);
    // Opening finds the same top from a folder below it.
    assert_eq!(Repo::open(&root.join("bitmaps")).unwrap().root(), root);
}

#[test]
fn init_keeps_the_users_rules_and_adds_only_the_missing_ones() {
    let root = temp("rules");
    std::fs::write(root.join(".gitignore"), "mine/\n*.map").unwrap();
    history::init(&root).unwrap();
    let ignore = std::fs::read_to_string(root.join(".gitignore")).unwrap();
    assert!(ignore.starts_with("mine/\n*.map\n"));
    assert_eq!(ignore.matches("*.map").count(), 1);
    assert!(ignore.contains("/maps/"));
}

#[test]
fn a_nested_or_existing_repository_is_refused_not_made() {
    let (root, _repo) = project("nested");
    let again = history::init(&root).unwrap_err().to_string();
    assert!(again.contains("already has a Git repository"), "{again}");
    let inner = root.join("sub/project");
    let nested = history::init(&inner).unwrap_err().to_string();
    assert!(nested.contains("inside the Git checkout"), "{nested}");
    assert!(!inner.join(".git").exists());
}

#[test]
fn an_authoring_root_holding_the_data_root_is_refused() {
    let root = temp("data-root");
    let data = root.join("h2data");
    let tree = data.join("tags");
    let own = temp("data-root-own");
    // The data root inside, equal to, or above the authoring root.
    for bad in [&root, &data.join("packages/mine"), &root.join("..")] {
        let e = history::refuse_data_root(bad, &data, &tree).unwrap_err();
        assert!(matches!(e, Error::Refused(_)));
        assert!(e.to_string().contains("never sits in a repository"), "{e}");
    }
    history::refuse_data_root(&own, &data, &tree).unwrap();
}

#[test]
fn a_bitmap_and_its_sidecar_show_in_status_and_diff_stage_commit_and_restore() {
    let (root, repo) = project("flow");
    let clean = repo.status().unwrap();
    assert!(clean.entries.is_empty() && clean.has_commits);
    assert!(clean.branch.is_some());

    // The bitmap is repainted and its sidecar edited.
    put(&root, "bitmaps/grip.png", &png(2));
    put(
        &root,
        "bitmaps/grip.yaml",
        "kind: bitmap\nname: grip\nformat: dxt5\nmips: 4\n".as_bytes(),
    );
    let status = repo.status().unwrap();
    let rows: Vec<_> = status
        .entries
        .iter()
        .map(|e| (e.path.as_str(), e.staged, e.unstaged))
        .collect();
    assert_eq!(
        rows,
        [
            ("bitmaps/grip.png", None, Some(Change::Modified)),
            ("bitmaps/grip.yaml", None, Some(Change::Modified)),
        ]
    );

    // A real text diff of the sidecar; the bitmap is named binary.
    let side = repo.diff("bitmaps/grip.yaml", false).unwrap();
    assert!(!side.binary);
    assert!(
        side.text.contains("-format: dxt1") && side.text.contains("+format: dxt5"),
        "{}",
        side.text
    );
    assert_eq!((side.added, side.removed), (1, 1));
    let art = repo.diff("bitmaps/grip.png", false).unwrap();
    assert!(art.binary && art.text.is_empty(), "{art:?}");

    // Stage both, take one out again.
    repo.stage(&["bitmaps/grip.png".into(), "bitmaps/grip.yaml".into()])
        .unwrap();
    repo.unstage(&["bitmaps/grip.png".into()]).unwrap();
    let status = repo.status().unwrap();
    assert_eq!(status.entries[0].staged, None);
    assert_eq!(status.entries[1].staged, Some(Change::Modified));
    let staged = repo.diff("bitmaps/grip.yaml", true).unwrap();
    assert!(staged.staged && staged.text.contains("+format: dxt5"));
    assert_eq!(repo.diff("bitmaps/grip.yaml", false).unwrap().text, "");

    // Commit what is staged: the bitmap's change stays pending.
    let id = repo.commit("Grip: DXT5").unwrap();
    assert_eq!(id.len(), 40);
    let status = repo.status().unwrap();
    assert_eq!(status.entries.len(), 1);
    assert_eq!(status.entries[0].path, "bitmaps/grip.png");

    // Restoring the bitmap brings the committed bytes back (through
    // Git LFS when it is set up, which hands the same bytes back).
    repo.restore(&["bitmaps/grip.png".into()]).unwrap();
    assert_eq!(
        std::fs::read(root.join("bitmaps/grip.png")).unwrap(),
        png(1)
    );
    assert!(repo.status().unwrap().entries.is_empty());

    // A deleted file returns.
    std::fs::remove_file(root.join("bitmaps/grip.yaml")).unwrap();
    assert_eq!(
        repo.status().unwrap().entries[0].unstaged,
        Some(Change::Deleted)
    );
    repo.restore(&["bitmaps/grip.yaml".into()]).unwrap();
    assert!(root.join("bitmaps/grip.yaml").is_file());
}

#[test]
fn a_new_file_shows_whole_and_restoring_it_only_unstages() {
    let (root, repo) = project("new-file");
    put(&root, "tags/pogo.weap.yaml", b"name: pogo\nrounds: 3\n");
    let entry = repo.status().unwrap().entries.remove(0);
    assert_eq!(
        (entry.staged, entry.unstaged),
        (None, Some(Change::Untracked))
    );
    let diff = repo.diff("tags/pogo.weap.yaml", false).unwrap();
    assert_eq!((diff.added, diff.removed), (2, 0));
    // Not committed, not staged: restore refuses and removes nothing.
    let e = repo
        .restore(&["tags/pogo.weap.yaml".into()])
        .unwrap_err()
        .to_string();
    assert!(e.contains("no committed version"), "{e}");
    repo.stage(&["tags/pogo.weap.yaml".into()]).unwrap();
    assert_eq!(repo.diff("tags/pogo.weap.yaml", true).unwrap().added, 2);
    repo.restore(&["tags/pogo.weap.yaml".into()]).unwrap();
    assert!(root.join("tags/pogo.weap.yaml").is_file());
    assert_eq!(
        repo.status().unwrap().entries[0].unstaged,
        Some(Change::Untracked)
    );
}

#[test]
fn a_commit_names_what_is_missing() {
    let root = temp("commit-refusals");
    let repo = history::init(&root).unwrap();
    config(&root);
    let e = repo.commit("empty").unwrap_err().to_string();
    assert!(e.contains("nothing is staged"), "{e}");
    put(&root, "a.yaml", b"a: 1\n");
    repo.stage(&["a.yaml".into()]).unwrap();
    assert!(
        repo.commit("  ")
            .unwrap_err()
            .to_string()
            .contains("needs a message")
    );
    // Paths stay inside the repository.
    assert!(
        repo.stage(&["../outside".into()])
            .unwrap_err()
            .to_string()
            .contains("not a path inside")
    );
    repo.commit("A").unwrap();
}

#[test]
fn history_lists_the_commits_of_one_asset() {
    let (root, repo) = project("history");
    put(&root, "bitmaps/grip.png", &png(2));
    put(&root, "tags/other.yaml", b"x: 1\n");
    repo.stage(&["bitmaps/grip.png".into(), "tags/other.yaml".into()])
        .unwrap();
    repo.commit("Repaint the grip").unwrap();
    put(&root, "tags/other.yaml", b"x: 2\n");
    repo.stage(&["tags/other.yaml".into()]).unwrap();
    repo.commit("Other only").unwrap();

    let grip = repo.history("bitmaps/grip.png", None).unwrap();
    let subjects: Vec<&str> = grip.iter().map(|c| c.subject.as_str()).collect();
    assert_eq!(subjects, ["Repaint the grip", "First commit"]);
    assert_eq!(grip[0].author, "Test Author");
    assert_eq!(grip[0].short, grip[0].id[..8]);
    assert!(grip[0].date.contains('T'));
    assert_eq!(repo.history("tags/other.yaml", Some(1)).unwrap().len(), 1);
    assert!(repo.history("never/there.yaml", None).unwrap().is_empty());
}
