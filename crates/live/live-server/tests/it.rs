//! One link and one copy of the router harness for all Live integration tests.
//! Run a single file's cases with e.g. `cargo test -p live-server --test it relay::`.
//! Register each new test file below. The guard checks for omissions.

mod common;

#[path = "addresses.rs"]
mod addresses;
#[path = "admin_server.rs"]
mod admin_server;
#[path = "bans.rs"]
mod bans;
#[path = "bots.rs"]
mod bots;
#[path = "caching.rs"]
mod caching;
#[path = "clankermatch.rs"]
mod clankermatch;
#[path = "cloud_saves.rs"]
mod cloud_saves;
#[path = "content.rs"]
mod content;
#[path = "coop_sessions.rs"]
mod coop_sessions;
#[path = "default_hopper.rs"]
mod default_hopper;
#[path = "film_library.rs"]
mod film_library;
#[path = "films.rs"]
mod films;
#[path = "friends.rs"]
mod friends;
#[path = "games.rs"]
mod games;
#[path = "hopper_gate.rs"]
mod hopper_gate;
#[path = "hopper_variants.rs"]
mod hopper_variants;
#[path = "hosts_http.rs"]
mod hosts_http;
#[path = "http.rs"]
mod http;
#[path = "local_signin.rs"]
mod local_signin;
#[path = "logcopy.rs"]
mod logcopy;
#[path = "mailbox.rs"]
mod mailbox;
#[path = "map_variants.rs"]
mod map_variants;
#[path = "matchmaking.rs"]
mod matchmaking;
#[path = "mod_repo.rs"]
mod mod_repo;
#[path = "mutes.rs"]
mod mutes;
#[path = "packages.rs"]
mod packages;
#[path = "page_meta.rs"]
mod page_meta;
#[path = "player_reports.rs"]
mod player_reports;
#[path = "presence_privacy.rs"]
mod presence_privacy;
#[path = "private_events.rs"]
mod private_events;
#[path = "ranks.rs"]
mod ranks;
#[path = "recovery.rs"]
mod recovery;
#[path = "relay.rs"]
mod relay;
#[path = "replay_archive.rs"]
mod replay_archive;
#[path = "restart_deadlines.rs"]
mod restart_deadlines;
#[path = "rtc.rs"]
mod rtc;
#[path = "rule_scripts.rs"]
mod rule_scripts;
#[path = "s3_server.rs"]
mod s3_server;
#[path = "session_visibility.rs"]
mod session_visibility;
#[path = "sessions.rs"]
mod sessions;
#[path = "signins.rs"]
mod signins;
#[path = "sim_runs.rs"]
mod sim_runs;
#[path = "stats.rs"]
mod stats;
#[path = "stream.rs"]
mod stream;
#[path = "teams.rs"]
mod teams;
#[path = "tunnel.rs"]
mod tunnel;
#[path = "usage.rs"]
mod usage;

include!("../../../../scripts/it_guard.rs");
