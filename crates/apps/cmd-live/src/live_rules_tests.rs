//! `h2 rules publish|unpublish` against an embedded server.
use std::fs;
use std::path::{Path, PathBuf};

use live_proto::rules::Visibility;

use super::*;
use crate::live_cmd::{Client, status_of};

const SPLIT: &str = "rules \"Split\" 1\ntype slayer\nuse \"waves.rules\"\n\
    on kill(v, k) { if k != none { score(k, bonus()) } }\n\n\
    preset \"Two\" {\n    score_limit = 20\n}\n\npreset \"Long\" {\n    score_limit = 50\n}\n";
const WAVES: &str = "const base = 2\nfn bonus() -> int = base + 1\n";

/// A server with an account per gamertag in `dir/accounts.json`.
struct Fixture {
    dir: PathBuf,
    server: live_server::Embedded,
    client: Client,
    accounts: PathBuf,
}

impl Fixture {
    fn new(name: &str, tags: &[&str]) -> Self {
        let dir = std::env::temp_dir().join(format!("h2-rules-publish-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let server = live_server::start_embedded(
            live_server::MEMORY_DB,
            "127.0.0.1:0".parse().unwrap(),
            &dir.join("server"),
            Default::default(),
        )
        .unwrap();
        let client = Client::at(&server.url).unwrap();
        let mine: Vec<LocalAccount> = tags
            .iter()
            .map(|tag| {
                let (made, key) = client.create_account(tag, None).unwrap();
                LocalAccount::new(made.xuid, tag, &server.url, &client.discovery, &key)
            })
            .collect();
        let accounts = dir.join("accounts.json");
        live_accounts::save(&accounts, &mine).unwrap();
        Fixture { dir, server, client, accounts }
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.dir.join(name);
        fs::write(&path, text).unwrap();
        path
    }

    fn publish(&self, as_tag: Option<&str>, file: &Path, v: Visibility) -> Result<Published> {
        publish(&self.client, &self.accounts, as_tag, file, v)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn named(e: &anyhow::Error) -> &RulesPublishError {
    e.downcast_ref::<RulesPublishError>()
        .unwrap_or_else(|| panic!("not a named refusal: {e:#}"))
}

#[test]
fn rules_publish_sends_the_script_its_modules_and_presets() {
    let f = Fixture::new("ok", &["Alpha"]);
    f.write("waves.rules", WAVES);
    f.write("unused.rules", "const nope = 1\n");
    let file = f.write("split.rules", SPLIT);

    let p = f.publish(None, &file, Visibility::Public).unwrap();
    assert_eq!(p.change, Change::New);
    assert_eq!(p.name, "Split");
    assert_eq!(p.presets, ["Two", "Long"]);
    assert_eq!(p.modules, ["waves.rules"], "only the files it uses");
    assert_eq!(p.visibility, Visibility::Public);
    let text = published_text(&p, &f.server.url);
    assert!(text.contains(&p.hash) && text.contains("\"Split\""), "{text}");
    assert!(text.contains("presets: Two, Long") && text.contains("(public, new)"), "{text}");

    // The server holds the source and the module it uses.
    let script: Script = f.client.get(&format!("/game-types/{}", p.hash), &[]).unwrap();
    assert_eq!(script.source, SPLIT);
    assert_eq!(script.modules.get("waves.rules").map(String::as_str), Some(WAVES));
    assert_eq!(script.summary.gamertag, "Alpha");

    // The same file again changes nothing; unlisted is an update.
    let again = f.publish(Some("alpha"), &file, Visibility::Public).unwrap();
    assert_eq!((again.hash.as_str(), again.change), (p.hash.as_str(), Change::Unchanged));
    assert!(published_text(&again, &f.server.url).contains("unchanged"));
    let hidden = f.publish(None, &file, Visibility::Unlisted).unwrap();
    assert_eq!((hidden.change, hidden.visibility), (Change::Updated, Visibility::Unlisted));

    unpublish(&f.client, &f.accounts, None, &p.hash).unwrap();
    let gone = f.client.get::<Script>(&format!("/game-types/{}", p.hash), &[]).unwrap_err();
    assert_eq!(status_of(&gone), Some(404));
}

#[test]
fn rules_publish_refusals_are_named() {
    let f = Fixture::new("refused", &["Alpha", "Bravo"]);

    // A script that does not check is refused before any account is asked for.
    let bad = f.write("bad.rules", "rules \"Bad\" 1\ntype slayer\non kill(v, k) { score(k, nope) }\n");
    let e = f.publish(None, &bad, Visibility::Public).unwrap_err();
    match named(&e) {
        RulesPublishError::Check(lines) => assert!(lines.contains("bad.rules:3:"), "{lines}"),
        other => panic!("{other}"),
    }
    // A module that is not beside it is a check error too.
    let lonely = f.write("lonely.rules", SPLIT);
    assert!(matches!(named(&f.publish(Some("Alpha"), &lonely, Visibility::Public).unwrap_err()), RulesPublishError::Check(_)));

    f.write("waves.rules", WAVES);
    let file = f.write("split.rules", SPLIT);
    // Two accounts on the server and no --as; a gamertag with none.
    for as_tag in [None, Some("Charlie")] {
        let e = f.publish(as_tag, &file, Visibility::Public).unwrap_err();
        assert!(matches!(named(&e), RulesPublishError::NoAccount(_)), "{e:#}");
    }
    let e = publish(&f.client, &f.dir.join("none.json"), None, &file, Visibility::Public).unwrap_err();
    assert!(matches!(named(&e), RulesPublishError::NoAccount(_)), "{e:#}");

    // A preset the game would not keep checks here and is the server's refusal.
    let jugg = f.write(
        "jugg.rules",
        "rules \"J\" 1\ntype juggernaut\nuses juggernaut\npreset \"Teams\" {\n    team_play = true\n}\n",
    );
    match named(&f.publish(Some("Alpha"), &jugg, Visibility::Public).unwrap_err()) {
        RulesPublishError::Refused { status, message } => {
            assert_eq!(*status, 400);
            assert!(message.contains("preset \"Teams\""), "{message}");
        }
        other => panic!("{other}"),
    }

    // Only its author takes a game type down.
    let p = f.publish(Some("Alpha"), &file, Visibility::Public).unwrap();
    let e = unpublish(&f.client, &f.accounts, Some("Bravo"), &p.hash).unwrap_err();
    assert!(matches!(named(&e), RulesPublishError::Refused { status: 403, .. }), "{e:#}");
    assert!(unpublish(&f.client, &f.accounts, Some("Alpha"), "not-a-hash").is_err());
    unpublish(&f.client, &f.accounts, Some("Alpha"), &p.hash).unwrap();
}
