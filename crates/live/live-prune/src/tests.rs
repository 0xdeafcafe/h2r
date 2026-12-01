use super::*;

fn h(c: char) -> String {
    c.to_string().repeat(64)
}

fn set(cs: &[char]) -> BTreeSet<String> {
    cs.iter().map(|c| h(*c)).collect()
}

fn d(time: u64, sha: &str, tag: &str) -> Deploy {
    Deploy { time, sha: sha.into(), host_tag: tag.into() }
}

#[test]
fn index_round_trips_and_skips_junk() {
    let text = "10\taaaaaaa\tt1\nnot a line\n11\t../etc\tt2\n12\tbbbbbbb\t\n";
    let parsed = parse_index(text);
    assert_eq!(parsed, vec![d(10, "aaaaaaa", "t1"), d(12, "bbbbbbb", "")]);
    assert_eq!(parse_index(&format_index(&parsed)), parsed);
}

#[test]
fn window_keeps_newest_n_and_drops_the_rest() {
    let old: Vec<Deploy> = (1..=5).map(|i| d(i, &format!("{i:07x}"), "t")).collect();
    let (kept, dropped) = add_deploy(&old, d(6, "0000006", "t"), 5);
    assert_eq!(kept.iter().map(|k| k.time).collect::<Vec<_>>(), [6, 5, 4, 3, 2]);
    assert_eq!(dropped, vec![d(1, "0000001", "t")]);
}

#[test]
fn redeploying_a_sha_replaces_its_line() {
    let old = vec![d(1, "aaaaaaa", "t1"), d(2, "bbbbbbb", "t2")];
    let (kept, dropped) = add_deploy(&old, d(3, "aaaaaaa", "t3"), 5);
    assert_eq!(kept, vec![d(3, "aaaaaaa", "t3"), d(2, "bbbbbbb", "t2")]);
    assert!(dropped.is_empty());
}

#[test]
fn the_deploy_just_made_is_kept_whatever_the_clock_says() {
    let old: Vec<Deploy> = (10..15).map(|i| d(i, &format!("{i:07x}"), "t")).collect();
    let (kept, dropped) = add_deploy(&old, d(1, "fffffff", "t"), 5);
    assert!(kept.iter().any(|k| k.sha == "fffffff"));
    assert_eq!(kept.len(), 5);
    assert_eq!(dropped.len(), 1);
    assert!(dropped.iter().all(|k| k.sha != "fffffff"));
    // keep 0 still keeps the one just made.
    let (kept, _) = add_deploy(&old, d(99, "eeeeeee", "t"), 0);
    assert_eq!(kept, vec![d(99, "eeeeeee", "t")]);
}

#[test]
fn a_blob_a_kept_list_names_is_never_doomed() {
    let kept = [set(&['a', 'b']), set(&['b', 'c'])];
    let dropped = [set(&['a', 'd']), set(&['e', 'c'])];
    assert_eq!(doomed_blobs(&kept, &dropped), vec![h('d'), h('e')]);
    assert!(doomed_blobs(&kept, &[]).is_empty());
    assert_eq!(doomed_blobs(&[], &[set(&['a'])]).len(), 1);
}

#[test]
fn lists_parse_hashes_only() {
    let text = format!("{}\t12\tapplication/wasm\n../x\n{}\n", h('a'), "A".repeat(64));
    assert_eq!(parse_list(&text), set(&['a']));
}

#[test]
fn tags_keep_the_window_and_every_running_app() {
    let images = r#"[{"name":"h2-live-host","tags":["t1","t2","t3","t4"]},
        {"name":"other","tags":["t5"]}]"#;
    let apps = r#"[{"image":"registry.cloudflare.com/acc/h2-live-host:t2"},
        {"image":"registry.cloudflare.com/acc/other:t5"},{"image":null}]"#;
    let keep: BTreeSet<String> = ["t4".to_owned()].into();
    assert_eq!(doomed_tags(images, apps, &keep).unwrap(), vec!["t1", "t3"]);
}

#[test]
fn tags_refuse_bad_json_and_odd_names() {
    assert!(doomed_tags("nope", "[]", &BTreeSet::new()).is_err());
    assert!(doomed_tags("[]", "{}", &BTreeSet::new()).is_err());
    let images = r#"[{"name":"h2-live-host","tags":["a b","--force","ok"]}]"#;
    assert_eq!(doomed_tags(images, "[]", &BTreeSet::new()).unwrap(), vec!["ok"]);
}
