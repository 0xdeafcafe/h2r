//! `h2 live ...`: run the Xbox Live replacement service and use it
//! (docs/live/live.md §4.2, docs/live/live-security.md).
//!
//! Host data lives beside the other h2recomp data
//! (the `live` subdirectory in the platform application data directory):
//!
//! - `accounts.json` (0600): the accounts made or imported here, each with
//!   its private key ([`crate::live_accounts`]). The game-side HLE reads
//!   `xuid` and `gamertag` from it.
//! - `server/` (0700): `h2 live serve`'s identity (key and id). The CLI
//!   signs operator requests (`motd set`, `invite create`) with it, so they
//!   work on the machine the server runs on.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use cli_help::Help;
use live_proto::motd::Motd;
use live_proto::sign::{AccountRequest, EventBody, KeyPair, issue_token};
use live_proto::{
    AccountDetail, AccountKeys, AccountSummary, CreatedAccount, Discovery, ErrorBody,
    FriendEventData, FriendRemovedData, Friends, Gamertag, HALO_2_MOTD_FILE, HALO_2_TITLE_ID, Page,
    PublishedFile, Xuid, bearer_allowed, lxm, streams, types,
};
use live_server::ServerIdentity;
use serde::de::DeserializeOwned;

use crate::live_accounts::{self, LocalAccount};
pub use crate::live_accounts::{LIVE_DIR_ENV, accounts_path, live_dir};
use crate::live_query::path_part;

const SERVER_ROW: (&str, &str) = ("--server <URL>", "the Live server (default: $H2_LIVE_SERVER, then http://127.0.0.1:8074)");
const AS_ROW: (&str, &str) = ("--as <GAMERTAG>", "the local account to act as (needed when you have several)");

pub(crate) static HELP: Help = Help {
    name: "h2 live",
    usage: &["h2 live COMMAND [ARGS] [OPTIONS]"],
    summary: "Run the Live service that replaces Xbox Live, and manage its accounts, maps and mods.",
    commands: &[
        ("serve", "run the Live server"),
        ("account", "make, import, list, recover and export local accounts"),
        ("admin", "make an account an admin, or end that"),
        ("friend", "send, answer and list friend requests as a local account"),
        ("team", "make and manage teams"),
        ("invite", "make, grant, list and revoke invite codes"),
        ("motd", "publish the message of the day"),
        ("hopper", "publish the matchmaking playlists, or write the defaults"),
        ("hosts", "start, list and stop dedicated game hosts"),
        ("maps", "publish, list and describe custom map packages"),
        ("mods", "import a community map release, or capture its screenshots"),
        ("assets", "extract the stats site's art from your disc, check it and publish it"),
        ("frames", "plan, publish and verify replay archives"),
        ("store", "copy the server's log and blobs between backends, or test a bucket"),
        ("q", "query a server's accounts, games, presence, sessions and event log"),
    ],
    options: &[],
    sections: &[
        ("COMMON OPTIONS", &[
            ("--server <URL>", "the Live server (default: $H2_LIVE_SERVER, then http://127.0.0.1:8074)"),
            ("--as <GAMERTAG>", "the local account to act as"),
            ("--data <DIR>", "the server's data folder, for the operator's signing key (default: live/server)"),
        ]),
        ("ENVIRONMENT", &[
            ("H2_LIVE_SERVER", "the server to talk to, when --server is not given"),
            ("H2_LIVE_DIR", "where local accounts and the server data live (default: the app data's live folder)"),
        ]),
    ],
    examples: &[
        "h2 live serve",
        "h2 live account create Alpha",
        "h2 live q games --live",
        "h2 live maps --help",
    ],
    see: &["docs/live/live.md", "docs/live/live-security.md"],
};

static HELP_SERVE: Help = Help {
    name: "h2 live serve",
    usage: &["h2 live serve [OPTIONS]"],
    summary: "Run the Live server.",
    commands: &[],
    options: &[
        ("--listen <ADDR>", "address to listen on (default 127.0.0.1:8074); a non-loopback one needs TLS or --insecure-http"),
        ("--data <DIR>", "the server data folder (default: live/server in the app data)"),
        ("--id <HOST>", "the server's name in tokens and author ids; fixed on first start"),
        ("--db <URL>", "the event log: sqlite://, postgres:// or file: (default: $H2_LIVE_DB, then live.db in --data)"),
        ("--blobs <LOC>", "where content and cloud saves go: a folder or s3://BUCKET (default: --data)"),
        ("--public-blobs <LOC>", "a public bucket for shared game art; goes with --public-blobs-url"),
        ("--public-blobs-url <URL>", "the address that bucket is read at"),
        ("--private", "reads need a token too"),
        ("--invite-only", "account creation needs a server-signed invite"),
        ("--admin <GAMERTAG>", "an admin account; repeat for each (also $H2_LIVE_ADMINS)"),
        ("--game-art <DIR>", "extracted game art to serve (default: game-art/ in --data, if extracted)"),
        ("--share-game-art", "serve game art to everyone, not only this machine"),
        ("--content-layer-mib <N>", "largest patch, pack or image upload, in MiB"),
        ("--content-map-mib <N>", "largest whole map upload, in MiB"),
        ("--content-quota-mib <N>", "most one account may store, in MiB"),
        ("--tls-cert <PEM>", "serve HTTPS with this certificate; goes with --tls-key"),
        ("--tls-key <PEM>", "the certificate's private key"),
        ("--insecure-http", "allow plain HTTP on a non-loopback address"),
    ],
    sections: &[
        ("PUBLISHING", &[
            ("--tunnel", "publish through a cloudflared quick tunnel (a new trycloudflare.com URL each run)"),
            ("--tunnel-name <NAME>", "run a named tunnel at https://HOST, logging in and routing it first if needed"),
            ("--hostname <HOST>", "with --tunnel-name: the host name to route"),
            ("--no-tunnel-setup", "with --tunnel-name: skip the login and routing"),
            ("--public-url <URL>", "the URL a proxy of your own serves this server at"),
            ("--behind-cloudflared", "with --public-url: the proxy is a cloudflared you run"),
        ]),
        ("ENVIRONMENT", &[
            ("H2_LIVE_DB", "the event log, when --db is not given"),
            ("H2_LIVE_BLOBS", "the blob store, when --blobs is not given"),
            ("H2_LIVE_PUBLIC_BLOBS", "the public bucket, when --public-blobs is not given"),
            ("H2_LIVE_PUBLIC_BLOBS_URL", "its address, when --public-blobs-url is not given"),
            ("H2_LIVE_ADMINS", "admin gamertags, comma separated"),
        ]),
    ],
    examples: &["h2 live serve", "h2 live serve --listen 0.0.0.0:8074 --tunnel", "h2 live serve --private --invite-only --admin Alpha"],
    see: &["docs/live/live-server/live-hosting.md"],
};

static HELP_ACCOUNT: Help = Help {
    name: "h2 live account",
    usage: &[
        "h2 live account create GAMERTAG [--server URL] [--invite CODE] [--operator-data DIR]",
        "h2 live account import FILE [--server URL]",
        "h2 live account list [--server URL]",
        "h2 live account code [--as GAMERTAG] [--server URL]",
        "h2 live account recovery [--reset] [--as GAMERTAG] [--server URL]",
        "h2 live account recover GAMERTAG [--code CODE] [--server URL]",
        "h2 live account export GAMERTAG [--file PATH] [--server URL]",
    ],
    summary: "Make, import, list, recover and export the accounts kept in this machine's accounts file.",
    commands: &[
        ("create GAMERTAG", "make a key, register it, keep both; prints the recovery code and authenticator key"),
        ("import FILE", "add an account the web app made, once the server confirms its key"),
        ("list", "list the server's accounts"),
        ("code", "print the current recovery code, to type on a new device"),
        ("recovery", "print the authenticator key and otpauth URI; sets recovery up on an older account"),
        ("recover GAMERTAG", "make a new key here for an account made elsewhere, with a current code"),
        ("export GAMERTAG", "write an account's entry for the web app to import (own --help)"),
    ],
    options: &[
        SERVER_ROW,
        ("--invite <CODE>", "create: the invite code an invite-only server asks for"),
        ("--operator-data <DIR>", "create: sign the signup with the operator key in DIR"),
        AS_ROW,
        ("--reset", "recovery: replace the authenticator key"),
        ("--code <CODE>", "recover: a current recovery code (asked for if not given)"),
    ],
    sections: &[],
    examples: &["h2 live account create Alpha", "h2 live account import ~/Downloads/account.json", "h2 live account code --as Alpha"],
    see: &["docs/live/live.md"],
};

static HELP_FRIEND: Help = Help {
    name: "h2 live friend",
    usage: &["h2 live friend <add|accept|decline|remove> GAMERTAG [OPTIONS]", "h2 live friend list [OPTIONS]"],
    summary: "Send, answer and list friend requests as a local account.",
    commands: &[
        ("add GAMERTAG", "send a friend request"),
        ("accept GAMERTAG", "accept a request"),
        ("decline GAMERTAG", "decline a request"),
        ("remove GAMERTAG", "remove a friend"),
        ("list", "your friends with their presence, and requests in and out"),
    ],
    options: &[AS_ROW, SERVER_ROW],
    sections: &[],
    examples: &["h2 live friend add Bravo --as Alpha", "h2 live friend list --as Alpha"],
    see: &["docs/live/live.md"],
};

static HELP_TEAM: Help = Help {
    name: "h2 live team",
    usage: &[
        "h2 live team create NAME [OPTIONS]",
        "h2 live team edit ID [--name NAME] [--description TEXT] [--motto TEXT] [--url URL]",
        "h2 live team <delete|accept|decline|leave|show> ID [OPTIONS]",
        "h2 live team <recruit|remove> ID GAMERTAG [--privileges MASK]",
        "h2 live team member ID GAMERTAG --privileges MASK",
        "h2 live team list [OPTIONS]",
    ],
    summary: "Make and manage teams as a local account, with signed team events.",
    commands: &[
        ("create NAME", "make a team"),
        ("edit ID", "change a team's name, description, motto or URL"),
        ("delete ID", "delete a team"),
        ("accept ID", "accept a recruit invitation"),
        ("decline ID", "decline a recruit invitation"),
        ("leave ID", "leave a team"),
        ("show ID", "show one team"),
        ("recruit ID GAMERTAG", "invite an account to the team"),
        ("remove ID GAMERTAG", "remove a member"),
        ("member ID GAMERTAG", "set a member's privileges"),
        ("list", "list your teams"),
    ],
    options: &[AS_ROW, SERVER_ROW],
    sections: &[("TEAM OPTIONS", &[
        ("--name <NAME>", "edit: the team's name"),
        ("--description <TEXT>", "edit: the team's description"),
        ("--motto <TEXT>", "edit: the team's motto"),
        ("--url <URL>", "edit: the team's web address"),
        ("--privileges <MASK>", "recruit, member: a number or 0x mask of member privileges"),
    ])],
    examples: &["h2 live team create Clan --as Alpha", "h2 live team recruit 12 Bravo --privileges 0x1c", "h2 live team list"],
    see: &["docs/live/live.md"],
};

static HELP_INVITE: Help = Help {
    name: "h2 live invite",
    usage: &[
        "h2 live invite create [--days N] [--code TEXT] [--as GAMERTAG | --data DIR] [--server URL]",
        "h2 live invite <grant|ungrant> GAMERTAG [--server URL] [--data DIR]",
        "h2 live invite list [--as GAMERTAG | --data DIR] [--server URL]",
        "h2 live invite revoke JTI --as GAMERTAG [--server URL]",
    ],
    summary: "Make, grant, list and revoke the invite codes of an invite-only server.",
    commands: &[
        ("create", "print an invite code: 25 characters, or TEXT (4 to 32, any case)"),
        ("grant GAMERTAG", "let an account make invites (own --help)"),
        ("ungrant GAMERTAG", "end an account's invite permission"),
        ("list", "list the invites"),
        ("revoke JTI", "revoke an invite, by the id `invite list` shows"),
    ],
    options: &[
        ("--days <N>", "create: how long the invite lasts (default 7)"),
        ("--code <TEXT>", "create: use this text as the code"),
        ("--as <GAMERTAG>", "sign as this account, which must be permitted to invite"),
        ("--data <DIR>", "sign as the operator, with the server key in DIR"),
        SERVER_ROW,
    ],
    sections: &[],
    examples: &["h2 live invite create --days 3", "h2 live invite list --as Alpha", "h2 live invite grant Bravo --open-cap 5"],
    see: &["docs/live/live-server/admin/live-admin.md"],
};

static HELP_MOTD: Help = Help {
    name: "h2 live motd",
    usage: &["h2 live motd set LINE... [--header TEXT] [OPTIONS]", "h2 live motd set --file PATH [OPTIONS]"],
    summary: "Publish Halo 2's message of the day, signed with the server key.",
    commands: &[("set", "publish up to 32 lines, or a prebuilt message_of_the_day.dat")],
    options: &[
        ("--header <TEXT>", "the message's header; not with --file"),
        ("--file <PATH>", "publish this prebuilt file instead of lines"),
        SERVER_ROW,
        ("--data <DIR>", "the server data folder holding the signing key (default: live/server)"),
    ],
    sections: &[],
    examples: &["h2 live motd set \"Welcome\" \"Be nice\" --header News", "h2 live motd set --file message_of_the_day.dat"],
    see: &[],
};

static HELP_ASSETS: Help = Help {
    name: "h2 live assets",
    usage: &[
        "h2 live assets extract [--disc PATH] [--out DIR] [--mappack ISO] [--installed DATA] [--halo1 ISO]",
        "h2 live assets check [--out DIR]",
        "h2 live assets publish --to s3://BUCKET[/PREFIX] --url URL [--out DIR]",
    ],
    summary: "Extract the stats site's art from your own disc, check it is current, or share it from a public bucket.",
    commands: &[
        ("extract", "decode emblems, ranks, game types, weapons and map previews to PNGs and a manifest.json"),
        ("check", "exit 0 when the art is current, 1 when it is missing or from an older extractor"),
        ("publish", "upload the art to a public bucket and print the address the Worker takes"),
    ],
    options: &[("--out <DIR>", "the art folder (default: game-art/ in the server data folder)")],
    sections: &[
        ("EXTRACT OPTIONS", &[
            ("--disc <PATH>", "the disc to read (default: the repo disc)"),
            ("--mappack <ISO>", "the Map Pack disc, to draw its maps too"),
            ("--installed <DATA>", "a data root whose converted Halo 1 maps and installed mods are drawn too (default: the game's)"),
            ("--halo1 <ISO>", "a Halo 1 disc; converts the maps not yet converted first"),
        ]),
        ("PUBLISH OPTIONS", &[
            ("--to <s3://BUCKET[/PREFIX]>", "the bucket to upload to"),
            ("--url <URL>", "the address the bucket is read at: its custom domain or r2.dev address"),
        ]),
    ],
    examples: &["h2 live assets extract", "h2 live assets check", "h2 live assets publish --to s3://h2-art --url https://art.example.com"],
    see: &["docs/live/live-worker/live-worker.md"],
};

static HELP_STORE: Help = Help {
    name: "h2 live store",
    usage: &[
        "h2 live store copy [--from DB --to DB] [--from-blobs LOC --to-blobs LOC] [OPTIONS]",
        "h2 live store check [--blobs LOC] [--public] [--public-url URL] [--quick]",
    ],
    summary: "Copy the server's event log and blobs between backends, or test a blob bucket with real credentials.",
    commands: &[
        ("copy", "move the log and the blobs between backends; safe to run again, stop the server first"),
        ("check", "try a bucket: write, read, list, range read, conditional write, multipart upload and delete"),
    ],
    options: &[],
    sections: &[
        ("COPY OPTIONS", &[
            ("--from <DB>", "the log to read: sqlite://PATH, postgres://..., file:DIR or https://HOST; goes with --to"),
            ("--to <DB>", "the log to write; the same kinds, but not file:"),
            ("--from-blobs <LOC>", "the blobs to read: a folder or s3://BUCKET[/PREFIX]; goes with --to-blobs"),
            ("--to-blobs <LOC>", "the blobs to write"),
            ("--data <DIR>", "where a sqlite path with no folder goes, and the default for --from-blobs"),
            ("--operator <DIR>", "an https:// end's operator identity, which signs the requests (default: --data)"),
            ("--release", "with --to https://: let that server write again once the copy has caught up"),
        ]),
        ("CHECK OPTIONS", &[
            ("--blobs <LOC>", "the store to try: s3://BUCKET[/PREFIX] or a folder (default: $H2_LIVE_BLOBS)"),
            ("--public", "try it as the public store"),
            ("--public-url <URL>", "also fetch the test object, without credentials, from URL/<key>"),
            ("--quick", "skip the 12 MiB multipart upload"),
        ]),
        ("ENVIRONMENT", &[
            ("H2_LIVE_S3_ENDPOINT", "the S3 endpoint"),
            ("H2_LIVE_S3_ACCESS_KEY_ID", "the S3 access key"),
            ("H2_LIVE_S3_SECRET_ACCESS_KEY", "the S3 secret key"),
            ("H2_LIVE_S3_REGION", "check: the region (default auto)"),
        ]),
    ],
    examples: &["h2 live store copy --from sqlite:///a.db --to postgres://localhost/h2live", "h2 live store check --blobs s3://h2-blobs --quick"],
    see: &["docs/live/live-server/live-hosting.md"],
};

static HELP_MODS: Help = Help {
    name: "h2 live mods",
    usage: &["h2 live mods import DIR_OR_ARCHIVE [OPTIONS]", "h2 live mods capture PACK_ID|MAP_ID [OPTIONS]"],
    summary: "Import a community map release as a mod pack, or capture screenshots of a pack's maps.",
    commands: &[
        ("import", "import a release over your own retail maps and publish its pack"),
        ("capture", "capture screenshots of modded maps in the game and upload them"),
    ],
    options: &[],
    sections: &[],
    examples: &["h2 live mods import --help", "h2 live mods capture --help"],
    see: &[],
};

/// The help of what `h2 live SUB VERB` runs, for `--help`.
fn help_for(sub: &str, verb: Option<&str>) -> Option<&'static Help> {
    use crate::{live_admin, live_frames, live_hosts, live_maps, live_mod_capture, live_pack_import, live_query};
    Some(match (sub, verb) {
        ("serve", _) => &HELP_SERVE,
        ("account", Some("export")) => &live_admin::HELP_ACCOUNT_EXPORT,
        ("account", _) => &HELP_ACCOUNT,
        ("admin", _) => &live_admin::HELP_ADMIN,
        ("hopper", _) => &live_admin::HELP_HOPPER,
        ("friend", _) => &HELP_FRIEND,
        ("team", _) => &HELP_TEAM,
        ("invite", Some("grant" | "ungrant")) => &live_admin::HELP_INVITE_GRANT,
        ("invite", _) => &HELP_INVITE,
        ("motd", _) => &HELP_MOTD,
        ("mods", Some("import")) => &live_pack_import::HELP,
        ("mods", Some("capture")) => &live_mod_capture::HELP,
        ("mods", _) => &HELP_MODS,
        ("maps", _) => &live_maps::HELP,
        ("hosts", Some("start")) => &live_hosts::HELP_START,
        ("hosts", Some("list")) => &live_hosts::HELP_LIST,
        ("hosts", Some("stop")) => &live_hosts::HELP_STOP,
        ("hosts", _) => &live_hosts::HELP,
        ("q", _) => &live_query::HELP,
        ("assets", _) => &HELP_ASSETS,
        ("frames", _) => &live_frames::HELP,
        ("store", _) => &HELP_STORE,
        _ => return None,
    })
}

pub fn run(args: Vec<String>) -> Result<()> {
    let Some((sub, rest)) = args.split_first() else {
        return Err(HELP.error("name a command"));
    };
    if matches!(sub.as_str(), "-h" | "--help") {
        HELP.exit();
    }
    if rest.iter().any(|a| a == "-h" || a == "--help")
        && let Some(help) = help_for(sub, rest.first().map(String::as_str))
    {
        help.exit();
    }
    let rest = Args(rest.to_vec());
    match (sub.as_str(), rest.0.first().map(String::as_str)) {
        ("serve", _) => serve(rest),
        ("account", Some("create")) => account_create(rest.shift()),
        ("account", Some("import")) => account_import(rest.shift()),
        ("account", Some("list")) => account_list(rest.shift()),
        ("account", Some("code")) => crate::live_recovery::account_code(rest.shift()),
        ("account", Some("recovery")) => crate::live_recovery::account_recovery(rest.shift()),
        ("account", Some("recover")) => crate::live_recovery::account_recover(rest.shift()),
        ("account", Some("export")) => crate::live_admin::account_export(rest.shift()),
        ("admin", Some("grant")) => crate::live_admin::admin_grant(rest.shift()),
        ("admin", Some("revoke")) => crate::live_admin::admin_revoke(rest.shift()),
        ("hopper", Some("import")) => crate::live_admin::hopper_import(rest.shift()),
        ("hopper", Some("defaults")) => crate::live_admin::hopper_defaults(rest.shift()),
        ("friend", Some("add")) => friend(rest.shift(), FriendAction::Add),
        ("friend", Some("accept")) => friend(rest.shift(), FriendAction::Accept),
        ("friend", Some("decline")) => friend(rest.shift(), FriendAction::Decline),
        ("friend", Some("remove")) => friend(rest.shift(), FriendAction::Remove),
        ("friend", Some("list")) => friend(rest.shift(), FriendAction::List),
        ("team", _) => team_command(rest),
        ("mods", Some("import")) => crate::live_pack_import::run(rest.shift()),
        ("mods", Some("capture")) => crate::live_mod_capture::run(rest.shift()),
        ("mods", _) => Err(HELP_MODS.error("expected `import` or `capture`")),
        ("maps", _) => crate::live_maps::run(rest),
        ("hosts", Some("start")) => crate::live_hosts::start(rest.shift()),
        ("hosts", Some("list")) => crate::live_hosts::list(rest.shift()),
        ("hosts", Some("stop")) => crate::live_hosts::stop(rest.shift()),
        ("q", _) => crate::live_query::run(rest),
        ("assets", Some("extract")) => assets_extract(rest.shift()),
        ("assets", Some("check")) => assets_check(rest.shift()),
        ("assets", Some("publish")) => assets_publish(rest.shift()),
        ("motd", Some("set")) => motd_set(rest.shift()),
        ("invite", Some("grant")) => crate::live_admin::invite_grant(rest.shift(), true),
        ("invite", Some("ungrant")) => crate::live_admin::invite_grant(rest.shift(), false),
        ("invite", Some("create")) => crate::live_recovery::invite_create(rest.shift()),
        ("invite", Some("list")) => crate::live_recovery::invite_list(rest.shift()),
        ("invite", Some("revoke")) => crate::live_recovery::invite_revoke(rest.shift()),
        ("frames", Some("migrate")) => crate::live_frames::migrate(rest.shift()),
        ("frames", Some("status")) => crate::live_frames::status(rest.shift()),
        ("frames", Some("rollback")) => crate::live_frames::rollback(rest.shift()),
        ("store", Some("copy")) => store_copy(rest.shift()),
        ("store", Some("check")) => store_check(rest.shift()),
        _ => {
            let help = help_for(sub, None).unwrap_or(&HELP);
            Err(help.error(format!("unknown command {:?}", args.join(" "))))
        }
    }
}

/// A tiny flag parser: `take` removes `--flag value`, `flag` removes a
/// bare switch, and what is left is positional.
pub struct Args(pub Vec<String>);

impl Args {
    pub fn shift(mut self) -> Self {
        self.0.remove(0);
        self
    }

    pub fn take(&mut self, name: &str) -> Result<Option<String>> {
        let Some(i) = self.0.iter().position(|a| a == name) else {
            return Ok(None);
        };
        if i + 1 >= self.0.len() {
            bail!("{name} needs a value");
        }
        let value = self.0.remove(i + 1);
        self.0.remove(i);
        Ok(Some(value))
    }

    pub fn flag(&mut self, name: &str) -> bool {
        let found = self.0.iter().position(|a| a == name);
        found.map(|i| self.0.remove(i)).is_some()
    }

    pub fn positional(self) -> Result<Vec<String>> {
        self.positional_for(&HELP)
    }

    pub fn positional_for(self, help: &Help) -> Result<Vec<String>> {
        if let Some(bad) = self.0.iter().find(|a| a.starts_with("--")) {
            if bad == "--help" {
                help.exit();
            }
            return Err(help.unknown(bad));
        }
        Ok(self.0)
    }
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|s| !s.is_empty())
}

pub fn data_dir(flag: Option<String>) -> Result<PathBuf> {
    flag.map(PathBuf::from)
        .map_or_else(|| Ok(live_dir()?.join("server")), Ok)
}

/// `h2 live store copy`: [`live_server::copy::run`].
fn store_copy(args: Args) -> Result<()> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("starting tokio")?
        .block_on(live_server::copy::run(args.0, &env))
}

/// `h2 live store check`: [`live_server::check::run`].
fn store_check(args: Args) -> Result<()> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("starting tokio")?
        .block_on(live_server::check::run(args.0, &env))
}

fn serve(mut args: Args) -> Result<()> {
    let db = args.take("--db")?.or_else(|| env("H2_LIVE_DB"));
    let blobs = live_server::BlobFlags {
        private: args.take("--blobs")?,
        public: args.take("--public-blobs")?,
        public_url: args.take("--public-blobs-url")?,
    }
    .or_env(&env);
    let listen = args
        .take("--listen")?
        .unwrap_or_else(|| live_server::DEFAULT_LISTEN.into());
    let listen = listen.parse().with_context(|| {
        format!(
            "bad --listen address (want ip:port like {})",
            live_server::DEFAULT_LISTEN
        )
    })?;
    let data_dir = data_dir(args.take("--data")?)?;
    let id = args.take("--id")?;
    let mut admin_flags = Vec::new();
    while let Some(a) = args.take("--admin")? {
        admin_flags.push(a);
    }
    let tls = match (args.take("--tls-cert")?, args.take("--tls-key")?) {
        (Some(cert), Some(key)) => Some((cert.into(), key.into())),
        (None, None) => None,
        _ => bail!("--tls-cert and --tls-key go together"),
    };
    let policy = live_server::Policy {
        private: args.flag("--private"),
        invite_only: args.flag("--invite-only"),
        admins: live_server::admin::Admins::from_flags_and_env(&admin_flags)
            .map_err(|e| anyhow::anyhow!("--admin/H2_LIVE_ADMINS: {e}"))?,
        content: live_server::content::ContentLimits::from_flags(
            args.take("--content-layer-mib")?,
            args.take("--content-map-mib")?,
            args.take("--content-quota-mib")?,
        )
        .map_err(anyhow::Error::msg)?,
        ..live_server::Policy::default()
    };
    let insecure_http = args.flag("--insecure-http");
    let art_dir = args.take("--game-art")?.map(PathBuf::from);
    let share_art = args.flag("--share-game-art");
    let tunnel = crate::tunnel::Mode::from_flags(
        args.flag("--tunnel"),
        args.take("--tunnel-name")?,
        args.take("--hostname")?,
    )?;
    let no_tunnel_setup = args.flag("--no-tunnel-setup");
    if no_tunnel_setup && !matches!(tunnel, Some(crate::tunnel::Mode::Named { .. })) {
        bail!("--no-tunnel-setup goes with --tunnel-name");
    }
    let public_url = args.take("--public-url")?;
    let behind_cloudflared = args.flag("--behind-cloudflared");
    if !args.positional_for(&HELP_SERVE)?.is_empty() {
        return Err(HELP_SERVE.error("serve takes no positional arguments"));
    }
    if behind_cloudflared && public_url.is_none() {
        bail!("--behind-cloudflared needs --public-url https://HOST (the tunnel's host name)");
    }
    let cloudflared_url = public_url.as_deref().filter(|_| behind_cloudflared);
    let id = serve_id(id, tunnel.as_ref(), cloudflared_url, &data_dir);
    let origin = match &tunnel {
        Some(_) if tls.is_some() => {
            bail!(
                "--tunnel serves plain HTTP on loopback to cloudflared; drop --tls-cert/--tls-key"
            )
        }
        Some(_) if public_url.is_some() => {
            bail!("--public-url is for your own proxy, not a tunnel")
        }
        Some(_) if behind_cloudflared => {
            bail!("--behind-cloudflared is for a cloudflared you run; --tunnel runs its own")
        }
        Some(_) => Some(crate::tunnel::origin(listen)?),
        None => None,
    };
    if let Some(url) = &public_url {
        live_server::public::check_public_url(url)?;
        policy.public.set(url, behind_cloudflared);
    }
    if let Some(url) = cloudflared_url {
        println!("h2 live: public at {url} (through your cloudflared)");
        for line in live_server::public::exposure_notices(policy.invite_only, policy.private) {
            println!("h2 live: {line}");
        }
    }
    let game_art =
        live_server::art::GameArt::from_flag(art_dir, &game_art_dir(&data_dir), share_art)?;
    if let Some(warning) = game_art
        .as_ref()
        .and_then(|a| crate::live_art::stale_warning(&a.dir))
    {
        eprintln!("h2 live: warning: {warning}");
    }
    // Up before the server, so its URL is in discovery from the first
    // request; stopped (dropped) when the server stops.
    let _tunnel = match (tunnel, origin) {
        (Some(mode), Some(origin)) => {
            let t = crate::tunnel::open(
                None,
                mode.clone(),
                &origin,
                policy.public.clone(),
                "h2 live",
                (!no_tunnel_setup)
                    .then(crate::tunnel::OriginCert::from_env)
                    .as_ref(),
            )?;
            for line in
                crate::tunnel::notices(t.url.as_deref(), &mode, policy.invite_only, policy.private)
            {
                println!("h2 live: {line}");
            }
            Some(t)
        }
        _ => None,
    };
    let config = live_server::Config {
        db,
        blobs,
        listen,
        data_dir,
        id,
        policy,
        tls,
        insecure_http,
        site: live_server::http::Site {
            web: live_server::web_dir(),
            game_art,
        },
    };
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("starting tokio")?;
    rt.block_on(live_server::serve(config))
}

/// The `--id` to start with: as given; else, on a first start, the host
/// name of a lasting public address: a named tunnel's `--hostname`, or the
/// `--public-url` of a cloudflared you run (`--behind-cloudflared`). An id
/// lasts for good, and a lasting address is the natural one. A quick
/// tunnel's URL is never an id: it changes every run.
fn serve_id(
    id: Option<String>,
    tunnel: Option<&crate::tunnel::Mode>,
    cloudflared_url: Option<&str>,
    data_dir: &Path,
) -> Option<String> {
    let lasting = match tunnel {
        Some(crate::tunnel::Mode::Named {
            hostname: Some(h), ..
        }) => Some(h.to_ascii_lowercase()),
        Some(_) => None,
        None => cloudflared_url.and_then(live_server::public::lasting_host),
    };
    live_server::identity::first_start_id(id, lasting, data_dir)
}

/// Where extracted art goes by default: `game-art/` in the server directory.
pub fn game_art_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("game-art")
}

fn assets_extract(mut args: Args) -> Result<()> {
    let disc = args.take("--disc")?.map(PathBuf::from);
    let out = args.take("--out")?.map(PathBuf::from);
    let mappack = args.take("--mappack")?.map(PathBuf::from);
    // Map pack maps `h2 import-mappack` installed: under the runtime's
    // data root (`h2 play --data`), its default unless named.
    let installed = args
        .take("--installed")?
        .map_or_else(content::store::default_data_root, PathBuf::from);
    // Halo 1 maps `h2 import halo1` converted there are read too; with
    // --halo1, the import runs first.
    let halo1 = args.take("--halo1")?.map(PathBuf::from);
    args.positional_for(&HELP_ASSETS)?;
    let disc = disc.map_or_else(crate::default_disc, Ok)?;
    let out = out.map_or_else(
        || Ok(game_art_dir(&data_dir(None)?)),
        Ok::<_, anyhow::Error>,
    )?;
    crate::live_art::run(disc, out, mappack, Some(installed), halo1)
}

/// `h2 live assets publish`: [`live_server::art::publish_to`].
fn assets_publish(mut args: Args) -> Result<()> {
    let to = args.take("--to")?;
    let url = args.take("--url")?;
    let out = args.take("--out")?.map(PathBuf::from);
    args.positional_for(&HELP_ASSETS)?;
    let (Some(to), Some(url)) = (to, url) else {
        bail!("assets publish needs --to s3://BUCKET and --url (the bucket's public address)")
    };
    let out = out.map_or_else(
        || Ok(game_art_dir(&data_dir(None)?)),
        Ok::<_, anyhow::Error>,
    )?;
    let (report, base, coverage) = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("starting tokio")?
        .block_on(live_server::art::publish_to(&out, &to, &url, &env))?;
    println!(
        "game art {} published ({} of {} files uploaded now)",
        report.stamp, report.uploaded, report.files
    );
    let kinds: Vec<String> = coverage.kinds.iter().map(|(k, n)| format!("{k} {n}")).collect();
    println!("  {}", kinds.join(", "));
    println!("H2_LIVE_GAME_ART_URL = \"{base}\"");
    Ok(())
}

fn assets_check(mut args: Args) -> Result<()> {
    let out = args.take("--out")?.map(PathBuf::from);
    args.positional_for(&HELP_ASSETS)?;
    let out = out.map_or_else(
        || Ok(game_art_dir(&data_dir(None)?)),
        Ok::<_, anyhow::Error>,
    )?;
    use crate::live_art::{ArtAge, EXTRACTOR_VERSION};
    match crate::live_art::art_age(&out) {
        ArtAge::Current => {
            println!(
                "game art in {}: current (extractor v{EXTRACTOR_VERSION})",
                out.display()
            );
            Ok(())
        }
        ArtAge::Missing => {
            println!("game art in {}: none", out.display());
            std::process::exit(1)
        }
        ArtAge::Stale(found) => {
            println!(
                "game art in {}: stale (extractor v{found}, this h2 extracts v{EXTRACTOR_VERSION})",
                out.display()
            );
            std::process::exit(1)
        }
    }
}

/// A service, found from its base URL.
pub struct Client {
    pub base: String,
    pub api: String,
    pub discovery: Discovery,
    pub agent: ureq::Agent,
    /// Only set for explicit operator registration or our own embedded server.
    pub signup_operator: Option<ServerIdentity>,
}

/// `--server`, else `$H2_LIVE_SERVER`, else the local default.
pub fn server_url(flag: Option<String>) -> String {
    flag.or_else(|| env("H2_LIVE_SERVER"))
        .unwrap_or_else(|| "http://127.0.0.1:8074".into())
}

impl Client {
    pub fn connect(flag: Option<String>) -> Result<Self> {
        Self::at(&server_url(flag))
    }

    pub fn at(base: &str) -> Result<Self> {
        let base = base.trim_end_matches('/').to_string();
        let agent = ureq::AgentBuilder::new()
            .redirects(0)
            .timeout(Duration::from_secs(30))
            .build();
        let url = format!("{base}/.well-known/h2live.json");
        let discovery: Discovery = serde_json::from_str(&call(agent.get(&url), None)?)
            .with_context(|| format!("{url} is not an h2 live discovery document"))?;
        let api = resolve(&base, &discovery.api);
        Ok(Client {
            base,
            api,
            discovery,
            agent,
            signup_operator: None,
        })
    }

    pub fn url(&self, path: &str) -> String {
        format!("{}{path}", self.api)
    }

    /// `GET` an API path, parsed.
    pub fn get<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<T> {
        let mut req = self.agent.get(&self.url(path));
        for (k, v) in query {
            req = req.query(k, v);
        }
        let text = call(req, None)?;
        serde_json::from_str(&text).with_context(|| format!("{path}: an unexpected reply"))
    }

    /// The keys of an account, by xuid.
    pub fn keys(&self, xuid: Xuid) -> Result<AccountKeys> {
        self.get(&format!("/accounts/by-xuid/{xuid}/keys"), &[])
    }

    /// Registers a new account with a fresh key.
    pub fn create_account(
        &self,
        gamertag: &str,
        invite: Option<String>,
    ) -> Result<(CreatedAccount, KeyPair)> {
        self.create_account_with(KeyPair::generate(), gamertag, invite)
    }

    /// Registers a new account with `key` (one this machine already uses
    /// on another server, so the identity stays the same).
    pub fn create_account_with(
        &self,
        key: KeyPair,
        gamertag: &str,
        invite: Option<String>,
    ) -> Result<(CreatedAccount, KeyPair)> {
        self.check_credential_transport(&self.api)?;
        let req = self
            .agent
            .post(&self.url("/accounts"))
            .set("content-type", "application/jose");
        let body = AccountRequest::sign(&key, gamertag, invite, &self.discovery.id, now());
        let req = if let Some(operator) = &self.signup_operator {
            let token = issue_token(
                &operator.key,
                &operator.author(),
                &self.discovery.id,
                &AccountRequest::operator_scope(&body),
                now(),
            );
            self.authorized(req, token)?
        } else {
            req
        };
        let created = serde_json::from_str(&call(req, Some(body.as_bytes()))?)?;
        Ok((created, key))
    }

    /// Adds a bearer token, refusing to send one in the clear.
    pub fn authorized(&self, req: ureq::Request, token: String) -> Result<ureq::Request> {
        self.check_credential_transport(req.url())?;
        Ok(req.set("authorization", &format!("Bearer {token}")))
    }

    pub fn check_credential_transport(&self, destination: &str) -> Result<()> {
        if !bearer_allowed(&self.base) || !bearer_allowed(destination) {
            bail!("Live credentials require HTTPS or loopback");
        }
        Ok(())
    }
}

/// The well-known `api` may be relative to the server's base URL.
fn resolve(base: &str, api: &str) -> String {
    let api = api.trim_end_matches('/');
    if api.contains("://") {
        api.to_string()
    } else if let Some(path) = api.strip_prefix('/') {
        // Relative to the origin, not the base path.
        let origin_end = base.find("://").map_or(0, |i| i + 3);
        let origin = &base[..base[origin_end..]
            .find('/')
            .map_or(base.len(), |i| origin_end + i)];
        format!("{origin}/{path}")
    } else {
        format!("{base}/{api}")
    }
}

/// A non-2xx answer: the error [`call`] returns, so callers can match on
/// `code` (`err.downcast_ref::<HttpStatus>()`).
#[derive(Debug)]
pub struct HttpStatus {
    pub code: u16,
    pub detail: String,
}

impl std::fmt::Display for HttpStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "HTTP {} from the live service: {}",
            self.code, self.detail
        )
    }
}

impl std::error::Error for HttpStatus {}

/// The status of a failed [`call`], if the server answered.
pub fn status_of(e: &anyhow::Error) -> Option<u16> {
    e.chain()
        .find_map(|c| c.downcast_ref::<HttpStatus>())
        .map(|h| h.code)
}

/// One request; a non-2xx answer becomes an [`HttpStatus`] error with the
/// service's message.
pub fn call(req: ureq::Request, body: Option<&[u8]>) -> Result<String> {
    call_status(req, body).map(|(_, text)| text)
}

/// [`call`], with the 2xx status the service answered (201 for a new
/// thing, 200 for one it already had).
pub fn call_status(req: ureq::Request, body: Option<&[u8]>) -> Result<(u16, String)> {
    let result = match body {
        Some(b) => req.send_bytes(b),
        None => req.call(),
    };
    match result {
        Ok(resp) => Ok((resp.status(), resp.into_string()?)),
        Err(ureq::Error::Status(code, resp)) => {
            let text = resp.into_string().unwrap_or_default();
            let detail = serde_json::from_str::<ErrorBody>(&text)
                .map(|e| format!("{} ({})", e.message, e.error))
                .unwrap_or(text);
            Err(HttpStatus { code, detail }.into())
        }
        Err(ureq::Error::Transport(t)) => bail!("reaching the live service: {t}"),
    }
}

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn account_create(mut args: Args) -> Result<()> {
    let operator_data = args.take("--operator-data")?;
    let server = args.take("--server")?;
    let invite = args.take("--invite")?;
    let [gamertag] = args.positional_for(&HELP_ACCOUNT)?.try_into().map_err(|_| {
        HELP_ACCOUNT.error("account create takes one gamertag (quote it if it has spaces)")
    })?;
    let tag = Gamertag::new(&gamertag)
        .with_context(|| format!("{gamertag:?} is not a valid gamertag"))?;
    let mut client = Client::connect(server)?;
    if operator_data.is_some() {
        client.signup_operator = Some(operator(operator_data, &client)?);
    }
    let (created, key) = client.create_account(tag.as_str(), invite)?;
    let path = accounts_path()?;
    let account = LocalAccount::new(
        created.xuid,
        created.gamertag.as_str(),
        &client.base,
        &client.discovery,
        &key,
    );
    store(&path, account).with_context(|| {
        format!(
            "{} was created but its key could not be saved; the account is unusable",
            created.gamertag
        )
    })?;
    println!(
        "created {} ({}) as {}",
        created.gamertag, created.xuid, created.id
    );
    println!("key stored in {}", path.display());
    if let Some(info) = &created.recovery {
        crate::live_recovery::print_recovery(info);
    }
    Ok(())
}

/// Upserts the account (by xuid) into the local accounts file; other
/// entries are kept as they are.
fn store(path: &Path, account: LocalAccount) -> Result<()> {
    let mut accounts = live_accounts::load(path)?;
    live_accounts::upsert(&mut accounts, account);
    live_accounts::save(path, &accounts)
}

fn account_import(mut args: Args) -> Result<()> {
    let server = args.take("--server")?;
    let [file] = args
        .positional_for(&HELP_ACCOUNT)?
        .try_into()
        .map_err(|_| HELP_ACCOUNT.error("account import takes one file"))?;
    let path = accounts_path()?;
    for account in import(Path::new(&file), server, &path)? {
        println!(
            "imported {} ({}) from {}",
            account.gamertag, account.xuid, account.server
        );
    }
    println!("accounts in {}", path.display());
    Ok(())
}

/// Validates every entry of `file` with its server (or `server`), then
/// merges them all into `accounts` or none.
pub fn import(
    file: &Path,
    server: Option<String>,
    accounts: &Path,
) -> Result<Vec<LocalAccount>> {
    let bytes = fs::read(file).with_context(|| format!("reading {}", file.display()))?;
    let entries = live_accounts::parse_import(&bytes)?;
    let mut all = live_accounts::load(accounts)?;
    let mut added = Vec::new();
    for entry in entries {
        let client = Client::at(server.as_deref().unwrap_or(&entry.server))?;
        let keys = client
            .keys(entry.xuid)
            .with_context(|| format!("looking up xuid {} on {}", entry.xuid, client.base))?;
        let mut checked = live_accounts::check_import(entry, &client.discovery, &keys)?;
        checked.server = client.base.clone();
        live_accounts::merge(&mut all, checked.clone())?;
        added.push(checked);
    }
    live_accounts::save(accounts, &all)?;
    Ok(added)
}

fn account_list(mut args: Args) -> Result<()> {
    let client = Client::connect(args.take("--server")?)?;
    args.positional_for(&HELP_ACCOUNT)?;
    let mut cursor: Option<String> = None;
    let mut first = true;
    loop {
        let mut req = client
            .agent
            .get(&client.url("/accounts"))
            .query("limit", "1000");
        if let Some(c) = &cursor {
            req = req.query("cursor", c);
        }
        let page: Page<AccountSummary> = serde_json::from_str(&call(req, None)?)?;
        if first && page.items.is_empty() {
            println!("no accounts");
        }
        for a in &page.items {
            if first {
                println!("{:<18} {:<16} {:<7} created", "xuid", "gamertag", "online");
                first = false;
            }
            let online = if a.online { "yes" } else { "no" };
            println!(
                "{:<18} {:<16} {online:<7} {}",
                a.xuid.to_string(),
                a.gamertag.as_str(),
                a.created_at
            );
        }
        match page.next {
            Some(next) => cursor = Some(next),
            None => return Ok(()),
        }
    }
}

/// What `h2 live friend` does to one friendship.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FriendAction {
    /// Send a request.
    Add,
    /// Accept one addressed to the acting account.
    Accept,
    /// Decline one addressed to the acting account.
    Decline,
    /// End a friendship, or cancel a pending request.
    Remove,
    /// Friends with presence, pending requests in and out.
    List,
}

impl FriendAction {
    fn word(self) -> &'static str {
        match self {
            FriendAction::Add => "add",
            FriendAction::Accept => "accept",
            FriendAction::Decline => "decline",
            FriendAction::Remove => "remove",
            FriendAction::List => "list",
        }
    }
}

fn friend(mut args: Args, action: FriendAction) -> Result<()> {
    let server = args.take("--server")?;
    let as_tag = args.take("--as")?;
    let target = match action {
        FriendAction::List => {
            let rest = args.positional_for(&HELP_FRIEND)?;
            if !rest.is_empty() {
                return Err(HELP_FRIEND.error("friend list takes no gamertag"));
            }
            None
        }
        _ => {
            let [tag] = args.positional_for(&HELP_FRIEND)?.try_into().map_err(|_| {
                HELP_FRIEND.error(format!(
                    "friend {} takes one gamertag (quote it if it has spaces)",
                    action.word()
                ))
            })?;
            Some(tag)
        }
    };
    let client = Client::connect(server)?;
    friend_run(
        &client,
        &accounts_path()?,
        as_tag.as_deref(),
        action,
        target.as_deref(),
    )
}

/// Everything behind `h2 live friend`, against `client` with the local
/// accounts in `accounts`: the acting local account is `as_tag` (by
/// default the only one on this server), the other side `target` by
/// gamertag. Writes are signed friend events on the account stream, by
/// the existing signed-event path (`POST /v1/events`).
pub fn friend_run(
    client: &Client,
    accounts: &Path,
    as_tag: Option<&str>,
    action: FriendAction,
    target: Option<&str>,
) -> Result<()> {
    let me = pick_account(client, accounts, as_tag)?;
    let key = me.key_pair()?;
    let author = me
        .id
        .clone()
        .unwrap_or_else(|| live_accounts::author_id(me.xuid, &client.discovery.id));
    if action == FriendAction::List {
        // Pending requests show only to the account itself: read with its
        // token, not anonymously.
        let token = issue_token(&key, &author, &client.discovery.id, lxm::READ, now());
        let req = client.authorized(
            client.agent.get(&client.url(&format!(
                "/accounts/{}/friends",
                path_part(&me.gamertag)
            ))),
            token,
        )?;
        let friends: Friends = serde_json::from_str(&call(req, None)?)
            .context("the friends list: an unexpected reply")?;
        print_friends(&friends);
        return Ok(());
    }
    let raw = target.unwrap_or_default();
    let tag = Gamertag::new(raw).with_context(|| format!("{raw:?} is not a valid gamertag"))?;
    let other = lookup(client, &tag)?;
    let (kind, data, done) = match action {
        FriendAction::Add => (
            types::FRIEND_REQUESTED,
            serde_json::to_value(FriendEventData {
                from: me.xuid,
                to: other,
            })
            .expect("serializes"),
            format!("friend request sent to {tag}"),
        ),
        FriendAction::Accept | FriendAction::Decline => {
            let word = action.word();
            (
                if action == FriendAction::Accept {
                    types::FRIEND_ACCEPTED
                } else {
                    types::FRIEND_DECLINED
                },
                serde_json::to_value(FriendEventData {
                    from: other,
                    to: me.xuid,
                })
                .expect("serializes"),
                format!("{tag}'s friend request {word}d"),
            )
        }
        FriendAction::Remove => (
            types::FRIEND_REMOVED,
            serde_json::to_value(FriendRemovedData {
                by: me.xuid,
                friend: other,
            })
            .expect("serializes"),
            format!("{tag} removed"),
        ),
        FriendAction::List => unreachable!("handled above"),
    };
    let body = EventBody::at_unix(&key, &author, &streams::account(me.xuid), kind, data, now());
    let token = issue_token(
        &key,
        &author,
        &client.discovery.id,
        lxm::EVENTS_WRITE,
        now(),
    );
    let req = client
        .agent
        .post(&client.url("/events"))
        .set("content-type", "application/jose");
    let req = client.authorized(req, token)?;
    call(req, Some(body.sign(&key).as_bytes()))?;
    println!("{done}");
    Ok(())
}

/// Parsed team command; exposed within the crate so tests exercise the same
/// signed read/write path without changing the process-wide accounts location.
#[derive(Debug)]
pub struct TeamCommand {
    pub verb: String,
    pub args: Vec<String>,
    pub name: Option<String>,
    pub description: Option<String>,
    pub motto: Option<String>,
    pub url: Option<String>,
    pub privileges: Option<u32>,
}
fn team_command(mut args: Args) -> Result<()> {
    let server = args.take("--server")?;
    let as_tag = args.take("--as")?;
    let command = parse_team(args)?;
    let client = Client::connect(server)?;
    let value = team_run(&client, &accounts_path()?, as_tag.as_deref(), command)?;
    println!("{}", serde_json::to_string_pretty(&value)?);
    Ok(())
}
fn parse_team(mut args: Args) -> Result<TeamCommand> {
    let name = args.take("--name")?;
    let description = args.take("--description")?;
    let motto = args.take("--motto")?;
    let url = args.take("--url")?;
    let privileges = args
        .take("--privileges")?
        .map(|s| {
            if let Some(hex) = s.strip_prefix("0x") {
                u32::from_str_radix(hex, 16)
            } else {
                s.parse()
            }
        })
        .transpose()
        .context("privileges must be a u32 or 0x mask")?;
    let mut args = args.positional_for(&HELP_TEAM)?;
    if args.is_empty() {
        return Err(HELP_TEAM.error("team needs a command"))
    }
    let verb = args.remove(0);
    let expected = match verb.as_str() {
        "list" => 0,
        "create" | "edit" | "delete" | "accept" | "decline" | "leave" | "show" => 1,
        "recruit" | "remove" | "member" => 2,
        _ => bail!("unknown team command {verb}"),
    };
    if args.len() != expected {
        bail!("team {verb} takes {expected} argument(s)")
    }
    if verb == "member" && privileges.is_none() {
        bail!("team member requires --privileges")
    }
    if verb != "edit"
        && (name.is_some() || description.is_some() || motto.is_some() || url.is_some())
    {
        bail!("team property flags require team edit")
    }
    if !matches!(verb.as_str(), "recruit" | "member") && privileges.is_some() {
        bail!("--privileges is for recruit/member")
    }
    Ok(TeamCommand {
        verb,
        args,
        name,
        description,
        motto,
        url,
        privileges,
    })
}
pub fn team_run(
    client: &Client,
    accounts: &Path,
    as_tag: Option<&str>,
    c: TeamCommand,
) -> Result<serde_json::Value> {
    use live_proto::team::{Action, Identity, MemberProperties, Properties};
    let me = pick_account(client, accounts, as_tag)?;
    let key = me.key_pair()?;
    let author = me
        .id
        .clone()
        .unwrap_or_else(|| live_accounts::author_id(me.xuid, &client.discovery.id));
    let get = |path: &str| -> Result<serde_json::Value> {
        let token = issue_token(&key, &author, &client.discovery.id, lxm::READ, now());
        let req = client.authorized(client.agent.get(&client.url(path)), token)?;
        Ok(serde_json::from_str(&call(req, None)?)?)
    };
    if c.verb == "list" {
        return get(&format!("/accounts/{}/teams", path_part(&me.gamertag)));
    }
    let id = if c.verb == "create" {
        live_proto::team::random_id()
            .map_err(|_| anyhow::anyhow!("host random source unavailable"))?
    } else {
        Xuid::parse(&c.args[0])?
    };
    if c.verb == "show" {
        return get(&format!("/teams/{id}"));
    }
    let target = || -> Result<Identity> {
        let raw = &c.args[1];
        let value = get(&format!("/accounts/{}", path_part(raw)))?;
        let account: AccountDetail = serde_json::from_value(value)?;
        Ok(Identity {
            xuid: account.summary.xuid,
            gamertag: account.summary.gamertag.to_string(),
        })
    };
    let action = match c.verb.as_str() {
        "create" => Action::Create {
            id,
            properties: Properties {
                name: c.args[0].clone(),
                ..Default::default()
            },
            member: MemberProperties {
                privileges: u32::MAX,
                data: vec![],
            },
            max_members: 100,
        },
        "edit" => {
            let value = get(&format!("/teams/{id}"))?;
            let mut p: Properties = serde_json::from_value(value["team"]["properties"].clone())?;
            if let Some(v) = c.name {
                p.name = v
            }
            if let Some(v) = c.description {
                p.description = v
            }
            if let Some(v) = c.motto {
                p.motto = v
            }
            if let Some(v) = c.url {
                p.url = v
            }
            Action::Properties { id, properties: p }
        }
        "delete" => Action::Delete { id },
        "accept" | "decline" => Action::Answer {
            id,
            accept: c.verb == "accept",
        },
        "leave" => Action::Remove { id, user: me.xuid },
        "remove" => Action::Remove {
            id,
            user: target()?.xuid,
        },
        "recruit" => Action::Recruit {
            id,
            target: target()?,
            properties: MemberProperties {
                privileges: c.privileges.unwrap_or(0x10),
                data: vec![],
            },
        },
        "member" => {
            let user = target()?.xuid;
            let team = get(&format!("/teams/{id}"))?;
            let mut properties: MemberProperties = serde_json::from_value(
                team["team"]["members"][user.to_string()]["properties"].clone(),
            )
            .context("no such member")?;
            properties.privileges = c.privileges.context("member privileges")?;
            Action::MemberProperties {
                id,
                user,
                properties,
            }
        }
        _ => bail!("unknown team command"),
    };
    let body = EventBody::at_unix(
        &key,
        &author,
        &format!("team-{id}"),
        action.kind(),
        serde_json::to_value(&action)?,
        now(),
    )
    .sign(&key);
    let token = issue_token(
        &key,
        &author,
        &client.discovery.id,
        lxm::EVENTS_WRITE,
        now(),
    );
    let req = client.authorized(
        client
            .agent
            .post(&client.url("/events"))
            .set("content-type", "application/jose"),
        token,
    )?;
    Ok(serde_json::from_str(&call(req, Some(body.as_bytes()))?)?)
}

/// The local account to act as on `client`'s server: the one named by
/// `as_tag`, or the only one there.
pub fn pick_account(
    client: &Client,
    accounts: &Path,
    as_tag: Option<&str>,
) -> Result<LocalAccount> {
    let mine: Vec<LocalAccount> = live_accounts::load(accounts)?
        .into_iter()
        .filter(|a| a.is_on(&client.base, &client.discovery.id))
        .filter(|a| as_tag.is_none_or(|t| a.gamertag.eq_ignore_ascii_case(t)))
        .collect();
    match mine.len() {
        1 => Ok(mine.into_iter().next().expect("one")),
        0 => {
            let mut what = format!("no local account on {}", client.base);
            if let Some(t) = as_tag {
                what.push_str(&format!(" named {t:?}"));
            }
            bail!(
                "{what} in {}; make one with `h2 live account create`",
                accounts.display()
            )
        }
        _ => bail!(
            "several local accounts on {} ({}); pass --as <gamertag>",
            client.base,
            mine.iter()
                .map(|a| a.gamertag.clone())
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

/// A gamertag's account on `client`'s server, as its XUID.
fn lookup(client: &Client, tag: &Gamertag) -> Result<Xuid> {
    let detail: AccountDetail = client
        .get(&format!("/accounts/{}", path_part(tag.as_str())), &[])
        .map_err(|e| {
            if status_of(&e) == Some(404) {
                anyhow::anyhow!("{tag} is not an account on {}", client.base)
            } else {
                e
            }
        })?;
    Ok(detail.summary.xuid)
}

/// The friends document as a small report: friends with their presence,
/// then pending requests in and out.
fn print_friends(friends: &Friends) {
    if friends.friends.is_empty()
        && friends.requests_in.is_empty()
        && friends.requests_out.is_empty()
    {
        println!("no friends and no pending requests");
        return;
    }
    if !friends.friends.is_empty() {
        println!(
            "{:<18} {:<16} {:<8} {:<12} friends since",
            "xuid", "gamertag", "state", "game"
        );
        for f in &friends.friends {
            let (state, game) = match &f.presence {
                Some(p) => (p.state.as_str(), p.game_id.as_deref().unwrap_or("-")),
                None => ("offline", "-"),
            };
            println!(
                "{:<18} {:<16} {:<8} {:<12} {}",
                f.xuid, f.gamertag, state, game, f.friends_since
            );
        }
    }
    for (title, rows) in [
        ("requests in", &friends.requests_in),
        ("requests out", &friends.requests_out),
    ] {
        if rows.is_empty() {
            continue;
        }
        println!("\n{title}:");
        for r in rows {
            println!("  {} ({}) at {}", r.gamertag, r.xuid, r.at);
        }
    }
}

/// The operator: this machine's server identity, checked against the
/// server it is about to talk to.
pub fn operator(data: Option<String>, client: &Client) -> Result<ServerIdentity> {
    let dir = data_dir(data)?;
    let identity = ServerIdentity::load(&dir)
        .with_context(|| format!("loading the server identity in {}", dir.display()))?;
    let theirs = client
        .discovery
        .keys
        .iter()
        .any(|k| k.kid.as_deref() == Some(identity.key.kid()));
    if identity.id != client.discovery.id || !theirs {
        bail!(
            "{} holds the key of server {:?}, not of {} ({:?})",
            dir.display(),
            identity.id,
            client.base,
            client.discovery.id
        );
    }
    Ok(identity)
}

fn motd_set(mut args: Args) -> Result<()> {
    let client_flag = args.take("--server")?;
    let data = args.take("--data")?;
    let header = args.take("--header")?;
    let file = args.take("--file")?;
    let lines = args.positional_for(&HELP_MOTD)?;
    let bytes = match (file, lines.is_empty()) {
        (Some(path), true) => {
            if header.is_some() {
                bail!("--header builds a file; it does not go with --file");
            }
            let raw = fs::read(&path).with_context(|| format!("reading {path}"))?;
            // A file the game would reject is refused; one with the zero
            // header of early builds gets the real header.
            Motd::parse_legacy(&raw).with_context(|| path.to_string())?;
            if live_proto::title_file::is_legacy(&raw) {
                live_proto::title_file::seal(
                    live_proto::motd::VERSION,
                    &raw[live_proto::title_file::HEADER..],
                )
            } else {
                raw
            }
        }
        (None, false) => Motd {
            header: header.unwrap_or_default(),
            messages: lines,
        }
        .build()?,
        _ => {
            return Err(HELP_MOTD.error("motd set takes message lines or --file, not both or neither"));
        }
    };
    if bytes.len() > live_server::MAX_TITLE_FILE {
        bail!(
            "the file is {} bytes; title files are at most {} MiB",
            bytes.len(),
            live_server::MAX_TITLE_FILE >> 20
        );
    }
    let client = Client::connect(client_flag)?;
    let me = operator(data, &client)?;
    let token = issue_token(&me.key, &me.author(), &me.id, lxm::TITLES_WRITE, now());
    let req = client.agent.put(&client.url(&format!(
        "/titles/{HALO_2_TITLE_ID}/files/{HALO_2_MOTD_FILE}"
    )));
    let req = client.authorized(req.set("content-type", "application/octet-stream"), token)?;
    let published: PublishedFile = serde_json::from_str(&call(req, Some(&bytes))?)?;
    println!(
        "published {} ({} bytes, sha256 {})",
        published.name, published.size, published.sha256
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn help_documents_every_flag() {
        // Read by other files: recovery codes and invites in live_recovery.rs,
        // store in live_server::copy and live_server::check.
        cli_help::assert_help_documented!(
            [
                super::HELP,
                super::HELP_SERVE,
                super::HELP_ACCOUNT,
                super::HELP_FRIEND,
                super::HELP_TEAM,
                super::HELP_INVITE,
                super::HELP_MOTD,
                super::HELP_ASSETS,
                super::HELP_STORE,
                super::HELP_MODS,
            ],
            &[
                "--reset", "--code", "--days", "--from", "--from-blobs", "--to-blobs", "--operator", "--release",
                "--public", "--quick",
            ]
        );
    }

    fn args(s: &[&str]) -> Args {
        Args(s.iter().map(|s| s.to_string()).collect())
    }

    #[test]
    fn signup_checks_both_home_and_api_before_sending_credentials() {
        let safe = "https://home.example";
        let clear = "http://home.example";
        for (base, api) in [(safe, clear), (clear, safe)] {
            let client = Client {
                base: base.into(),
                api: api.into(),
                discovery: serde_json::from_value(serde_json::json!({
                    "id": "test", "api": "/v1", "keys": [], "software": "test", "federation": false
                }))
                .unwrap(),
                agent: ureq::agent(),
                signup_operator: None,
            };
            assert!(
                matches!(client.create_account("Example", None), Err(e) if e.to_string().contains("HTTPS"))
            );
        }
    }

    #[test]
    fn flags_and_positionals() {
        let mut a = args(&["Hello", "--header", "Hi", "World", "--private"]);
        assert_eq!(a.take("--header").unwrap().as_deref(), Some("Hi"));
        assert!(a.flag("--private"));
        assert!(!a.flag("--private"));
        assert_eq!(a.positional().unwrap(), ["Hello", "World"]);
        assert!(args(&["--header"]).take("--header").is_err());
        assert!(args(&["x", "--bogus"]).positional().is_err());
    }

    #[test]
    fn a_named_tunnel_names_a_new_server_only() {
        use crate::tunnel::Mode;
        let dir = std::env::temp_dir().join(format!("h2-live-serve-id-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let named = Mode::Named {
            name: "h2live".into(),
            hostname: Some("Live.Example.net".into()),
        };
        assert_eq!(
            serve_id(None, Some(&named), None, &dir).as_deref(),
            Some("live.example.net")
        );
        assert_eq!(
            serve_id(None, Some(&Mode::Quick), None, &dir),
            None,
            "a quick URL is never an id"
        );
        assert_eq!(
            serve_id(Some("mine".into()), Some(&named), None, &dir).as_deref(),
            Some("mine")
        );
        // A cloudflared run elsewhere (Docker): its lasting host name.
        assert_eq!(
            serve_id(None, None, Some("https://Live.Forbes.Red"), &dir).as_deref(),
            Some("live.forbes.red")
        );
        assert_eq!(
            serve_id(None, None, Some("https://x.trycloudflare.com"), &dir),
            None
        );
        // An existing server keeps its id, whatever the tunnel.
        ServerIdentity::open(&dir, None).unwrap();
        assert_eq!(serve_id(None, Some(&named), None, &dir), None);
        assert_eq!(
            serve_id(None, None, Some("https://live.forbes.red"), &dir),
            None
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn importing_a_browser_account() {
        let dir = std::env::temp_dir().join(format!("h2-live-import-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let server = live_server::start_embedded(
            live_server::MEMORY_DB,
            "127.0.0.1:0".parse().unwrap(),
            &dir.join("server"),
            Default::default(),
        )
        .unwrap();
        // What the web app does: make a key, sign up, download the entry.
        let client = Client::at(&server.url).unwrap();
        let (created, key) = client.create_account("Web Pete", None).unwrap();
        let entry = serde_json::json!({
            "xuid": created.xuid, "gamertag": "Web Pete", "server": server.url,
            "key": key.private_jwk(),
        });
        let file = dir.join("web-pete.json");
        fs::write(&file, entry.to_string()).unwrap();
        let accounts = dir.join("accounts.json");
        let added = import(&file, None, &accounts).unwrap();
        assert_eq!(added[0].id.as_deref(), Some(created.id.as_str()));
        let stored = live_accounts::load(&accounts).unwrap();
        assert_eq!(stored[0].key_pair().unwrap().kid(), key.kid());
        // Twice is a duplicate; another key is not the account's.
        assert!(import(&file, None, &accounts).is_err());
        let mut forged = entry.clone();
        forged["key"] = serde_json::to_value(KeyPair::generate().private_jwk()).unwrap();
        fs::write(&file, forged.to_string()).unwrap();
        let other = dir.join("other.json");
        let err = import(&file, None, &other).unwrap_err();
        assert!(format!("{err:#}").contains("not a current key"), "{err:#}");
        assert!(!other.exists(), "nothing written for a refused import");
        // An xuid the server does not know.
        let mut unknown = entry;
        unknown["xuid"] = "0009ffffffffffff".into();
        fs::write(&file, unknown.to_string()).unwrap();
        assert_eq!(
            status_of(&import(&file, None, &other).unwrap_err()),
            Some(404)
        );
        drop(server);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn friend_commands_against_a_server() {
        let dir = std::env::temp_dir().join(format!("h2-live-friends-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let server = live_server::start_embedded(
            live_server::MEMORY_DB,
            "127.0.0.1:0".parse().unwrap(),
            &dir.join("server"),
            Default::default(),
        )
        .unwrap();
        let client = Client::at(&server.url).unwrap();
        let (alpha, alpha_key) = client.create_account("Alpha", None).unwrap();
        let (bravo, bravo_key) = client.create_account("Bravo", None).unwrap();
        let accounts = dir.join("accounts.json");
        live_accounts::save(
            &accounts,
            &[
                LocalAccount::new(
                    alpha.xuid,
                    "Alpha",
                    &server.url,
                    &client.discovery,
                    &alpha_key,
                ),
                LocalAccount::new(
                    bravo.xuid,
                    "Bravo",
                    &server.url,
                    &client.discovery,
                    &bravo_key,
                ),
            ],
        )
        .unwrap();

        // Two local accounts on the server: the command wants --as.
        let err =
            friend_run(&client, &accounts, None, FriendAction::Add, Some("Bravo")).unwrap_err();
        assert!(format!("{err:#}").contains("--as"), "{err:#}");

        friend_run(
            &client,
            &accounts,
            Some("Alpha"),
            FriendAction::Add,
            Some("Bravo"),
        )
        .unwrap();
        // Pending requests show only to the player (and admins): each reads
        // their own with a token; an anonymous reader sees none.
        let friends_of = |who: &CreatedAccount, key: &KeyPair| -> Friends {
            let token = live_proto::sign::issue_token(
                key,
                &who.id,
                &client.discovery.id,
                lxm::READ,
                now(),
            );
            let path = format!("/accounts/{}/friends", who.gamertag.as_str());
            let req = client
                .authorized(client.agent.get(&client.url(&path)), token)
                .unwrap();
            serde_json::from_str(&call(req, None).unwrap()).unwrap()
        };
        let f = friends_of(&alpha, &alpha_key);
        assert_eq!(f.requests_out[0].gamertag.as_str(), "Bravo");
        assert!(f.friends.is_empty());
        let f = friends_of(&bravo, &bravo_key);
        assert_eq!(f.requests_in[0].gamertag.as_str(), "Alpha");
        let f: Friends = client.get("/accounts/Alpha/friends", &[]).unwrap();
        assert!(f.requests_out.is_empty() && f.requests_in.is_empty());

        // A duplicate is the server's conflict, surfaced as its status.
        let err = friend_run(
            &client,
            &accounts,
            Some("Alpha"),
            FriendAction::Add,
            Some("Bravo"),
        )
        .unwrap_err();
        assert_eq!(status_of(&err), Some(409));
        // Only the request's recipient can answer it.
        let err = friend_run(
            &client,
            &accounts,
            Some("Alpha"),
            FriendAction::Accept,
            Some("Bravo"),
        )
        .unwrap_err();
        assert_eq!(status_of(&err), Some(409));
        // An unknown target.
        let err = friend_run(
            &client,
            &accounts,
            Some("Alpha"),
            FriendAction::Add,
            Some("Nobody"),
        )
        .unwrap_err();
        assert!(format!("{err:#}").contains("is not an account"), "{err:#}");

        friend_run(
            &client,
            &accounts,
            Some("Bravo"),
            FriendAction::Accept,
            Some("Alpha"),
        )
        .unwrap();
        let f: Friends = client.get("/accounts/Alpha/friends", &[]).unwrap();
        assert_eq!(f.friends[0].gamertag.as_str(), "Bravo");
        assert!(f.friends[0].presence.is_none(), "Bravo is offline");
        let f: Friends = client.get("/accounts/Bravo/friends", &[]).unwrap();
        assert_eq!(f.friends[0].gamertag.as_str(), "Alpha");

        friend_run(
            &client,
            &accounts,
            Some("Alpha"),
            FriendAction::Remove,
            Some("Bravo"),
        )
        .unwrap();
        let f: Friends = client.get("/accounts/Alpha/friends", &[]).unwrap();
        assert!(f.friends.is_empty() && f.requests_in.is_empty() && f.requests_out.is_empty());

        drop(server);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn well_known_api_resolution() {
        assert_eq!(
            resolve("http://127.0.0.1:8074", "/v1"),
            "http://127.0.0.1:8074/v1"
        );
        assert_eq!(
            resolve("https://h.example/live", "/v1"),
            "https://h.example/v1"
        );
        assert_eq!(
            resolve("https://h.example/live", "v1"),
            "https://h.example/live/v1"
        );
        assert_eq!(
            resolve("http://a", "https://b.example/api/"),
            "https://b.example/api"
        );
    }
    #[test]
    fn team_commands_sign_create_recruit_edit_membership_and_delete() {
        let dir =
            std::env::temp_dir().join(format!("h2-live-teams-{}", live_proto::sign::random_id()));
        let server = live_server::start_embedded(
            live_server::MEMORY_DB,
            "127.0.0.1:0".parse().unwrap(),
            &dir.join("server"),
            Default::default(),
        )
        .unwrap();
        let client = Client::at(&server.url).unwrap();
        let (alpha, ak) = client.create_account("Alpha", None).unwrap();
        let (bravo, bk) = client.create_account("Bravo", None).unwrap();
        let accounts = dir.join("accounts.json");
        live_accounts::save(
            &accounts,
            &[
                LocalAccount::new(alpha.xuid, "Alpha", &server.url, &client.discovery, &ak),
                LocalAccount::new(bravo.xuid, "Bravo", &server.url, &client.discovery, &bk),
            ],
        )
        .unwrap();
        let run = |who: &str, words: &[&str]| {
            team_run(
                &client,
                &accounts,
                Some(who),
                parse_team(args(words)).unwrap(),
            )
        };
        assert!(
            team_run(
                &client,
                &accounts,
                None,
                parse_team(args(&["list"])).unwrap()
            )
            .is_err()
        );
        let event = run("Alpha", &["create", "CLI Clan"]).unwrap();
        let id = event["data"]["id"].as_str().unwrap().to_string();
        assert_eq!(
            run("Alpha", &["list"]).unwrap()["items"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        run("Alpha", &["recruit", &id, "Bravo"]).unwrap();
        run("Bravo", &["accept", &id]).unwrap();
        assert_eq!(
            status_of(&run("Bravo", &["delete", &id]).unwrap_err()),
            Some(403)
        );
        run("Alpha", &["member", &id, "Bravo", "--privileges", "0x1c"]).unwrap();
        run("Alpha", &["edit", &id, "--motto", "Updated"]).unwrap();
        assert_eq!(
            run("Alpha", &["show", &id]).unwrap()["team"]["properties"]["motto"],
            "Updated"
        );
        run("Bravo", &["leave", &id]).unwrap();
        run("Alpha", &["delete", &id]).unwrap();
        assert_eq!(
            run("Alpha", &["list"]).unwrap()["items"],
            serde_json::json!([])
        );
        assert!(parse_team(args(&["member", &id, "Bravo"])).is_err());
        assert!(parse_team(args(&["create", "Clan", "--privileges", "0x1c"])).is_err());
        drop(server);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
