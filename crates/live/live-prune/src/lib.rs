//! What deploy.sh deletes after a healthy deploy (docs/live/live-worker/live-worker-deploy.md,
//! "Pruning"). The decisions are here, pure and tested; deploy.sh does the
//! wrangler calls.
//!
//! The bucket keeps `site/deploys/index.tsv`, one line per deploy
//! (`unix time`, `git sha`, `host image tag`, tab separated), and
//! `site/deploys/<sha>.tsv`, the blobs that deploy's page names (one
//! sha-256 per line). The newest `keep` deploys are the rollback window: a
//! blob none of their lists names is deleted, with the lists that left the
//! window. wrangler can't list R2, so the index is the inventory: a blob put
//! by a deploy that never finished is not in it.

use std::collections::BTreeSet;

/// Deploys kept when nothing says otherwise.
pub const DEFAULT_KEEP: usize = 5;

/// One deploy: when, which commit, which host image tag (empty without hosts).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deploy {
    pub time: u64,
    pub sha: String,
    pub host_tag: String,
}

/// A commit sha as it is used in a key: lowercase hex, 7 to 64 digits, so it
/// can't climb out of `site/deploys/`.
pub fn valid_sha(s: &str) -> bool {
    (7..=64).contains(&s.len()) && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// A blob's key part: 64 lowercase hex digits.
pub fn valid_hash(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// An image tag as `wrangler containers images delete` takes it.
pub fn valid_tag(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// Parses the index; a line that isn't a deploy is skipped.
pub fn parse_index(text: &str) -> Vec<Deploy> {
    text.lines()
        .filter_map(|line| {
            let mut f = line.trim_end_matches('\r').split('\t');
            let time = f.next()?.parse().ok()?;
            let sha = f.next()?;
            let host_tag = f.next().unwrap_or("");
            (valid_sha(sha) && (host_tag.is_empty() || valid_tag(host_tag))).then(|| Deploy {
                time,
                sha: sha.to_owned(),
                host_tag: host_tag.to_owned(),
            })
        })
        .collect()
}

pub fn format_index(deploys: &[Deploy]) -> String {
    deploys
        .iter()
        .map(|d| format!("{}\t{}\t{}\n", d.time, d.sha, d.host_tag))
        .collect()
}

/// The index with `new` in it (a redeploy of a sha replaces its line), newest
/// first, cut to `keep`: the deploys kept and the ones that left the window.
/// `new` is always kept, even at `keep` 0 or when the clock is behind the
/// index's.
pub fn add_deploy(old: &[Deploy], new: Deploy, keep: usize) -> (Vec<Deploy>, Vec<Deploy>) {
    let keep = keep.max(1);
    let mut others: Vec<Deploy> = old.iter().filter(|d| d.sha != new.sha).cloned().collect();
    others.sort_by_key(|d| std::cmp::Reverse(d.time));
    let dropped = others.split_off((keep - 1).min(others.len()));
    let mut kept = others;
    kept.push(new);
    kept.sort_by_key(|d| std::cmp::Reverse(d.time));
    (kept, dropped)
}

/// The hashes of one deploy's list; a line that isn't a hash (a trailing
/// size or type column is allowed) is skipped.
pub fn parse_list(text: &str) -> BTreeSet<String> {
    text.lines()
        .filter_map(|l| l.split('\t').next())
        .filter(|h| valid_hash(h))
        .map(str::to_owned)
        .collect()
}

/// The blobs to delete: named by a list that left the window, and by none
/// that stays (the current deploy's list is among them).
pub fn doomed_blobs(kept: &[BTreeSet<String>], dropped: &[BTreeSet<String>]) -> Vec<String> {
    let live: BTreeSet<&String> = kept.iter().flatten().collect();
    let all: BTreeSet<&String> = dropped.iter().flatten().collect();
    all.into_iter().filter(|h| !live.contains(h)).cloned().collect()
}

/// The `h2-live-host` tags to delete: in the registry, kept by no one. `images`
/// is `wrangler containers images list --json`, `apps` is `wrangler containers
/// list --json`; `keep` is the window's tags and the one just deployed. A tag a
/// container application runs is kept whichever Worker it belongs to (the
/// registry is the account's, staging's included).
pub fn doomed_tags(
    images: &str,
    apps: &str,
    keep: &BTreeSet<String>,
) -> Result<Vec<String>, String> {
    let images: serde_json::Value =
        serde_json::from_str(images).map_err(|e| format!("images list is not JSON: {e}"))?;
    let apps: serde_json::Value =
        serde_json::from_str(apps).map_err(|e| format!("containers list is not JSON: {e}"))?;
    let mut keep = keep.clone();
    for app in apps.as_array().ok_or("containers list is not an array")? {
        if let Some(image) = app.get("image").and_then(|i| i.as_str())
            && image.contains("h2-live-host")
        {
            keep.insert(image.rsplit(':').next().unwrap_or("").to_owned());
        }
    }
    let mut out = BTreeSet::new();
    for image in images.as_array().ok_or("images list is not an array")? {
        if image.get("name").and_then(|n| n.as_str()) != Some("h2-live-host") {
            continue;
        }
        for tag in image.get("tags").and_then(|t| t.as_array()).into_iter().flatten() {
            if let Some(tag) = tag.as_str()
                && valid_tag(tag)
                && !keep.contains(tag)
            {
                out.insert(tag.to_owned());
            }
        }
    }
    Ok(out.into_iter().collect())
}

#[cfg(test)]
mod tests;
