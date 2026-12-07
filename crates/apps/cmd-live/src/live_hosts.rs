//! `h2 live hosts start|list|stop` (docs/live/live-server/dedicated-host/dedicated-host.md): an admin
//! starts a custom dedicated host by hand, lists running and recent hosts,
//! or stops one. Dispatched from `live_cmd.rs`.
//!
//! The default asks the server to launch its configured provider. With
//! `--no-launch` the server only reserves the lease and answers its host
//! token — printed here as shell lines (`H2_LEASE`, `H2_HOST_LEASE_JSON`,
//! `H2_TOKEN`, `H2_LIVE`) to `eval` before the manual `docker run` in
//! [ship/deploy/host/README.md](../../../../ship/deploy/host/README.md). The token
//! appears nowhere else: not in other output, not in errors.

use anyhow::{Context, Result, bail, ensure};
use cli_help::Help;
use live_proto::hosts::{HostClass, Transport};
use serde_json::{Value, json};

use crate::live_cmd::{self, Args, Client};
use crate::live_recovery::Signer;

/// `h2 live hosts`: the three commands.
pub(crate) static HELP: Help = Help {
    name: "h2 live hosts",
    usage: &["h2 live hosts COMMAND [OPTIONS]"],
    summary: "Start, list and stop dedicated game hosts on a Live server, as an admin.",
    commands: &[
        ("start", "start a host, launched on the server's provider or by hand"),
        ("list", "list running and recent hosts with their costs, as JSON"),
        ("stop LEASE", "stop one host"),
    ],
    options: &[],
    sections: &[],
    examples: &["h2 live hosts start --map lockout --as Alpha", "h2 live hosts list --data ~/live/server", "h2 live hosts stop 7f3a"],
    see: &["docs/live/live-server/dedicated-host/dedicated-host.md"],
};

pub(crate) static HELP_START: Help = Help {
    name: "h2 live hosts start",
    usage: &["h2 live hosts start --map MAP [OPTIONS]"],
    summary: "Start a custom dedicated host as an admin.",
    commands: &[],
    options: &[
        ("--map <MAP>", "the map to host, 1 to 64 ASCII characters"),
        ("--variant <VARIANT>", "the game variant to play"),
        ("--max-players <N>", "seats, 1 to 16 (default 8)"),
        ("--bots <N>", "phantom bots, at most max-players minus one (default 0)"),
        ("--class <small|large>", "the host's size (default small)"),
        ("--region <REGION>", "where to run it"),
        ("--transport <udp|tunnel>", "how players reach it"),
        ("--no-launch", "reserve the lease and print shell lines for a manual docker run"),
        ("--live <URL>", "the Live server (default: $H2_LIVE_SERVER, then http://127.0.0.1:8074)"),
        ("--data <DIR>", "sign as the operator, with the server key in DIR"),
        ("--as <GAMERTAG>", "sign as this admin account instead of --data"),
    ],
    sections: &[("WITH --no-launch", &[
        ("H2_LEASE, H2_HOST_LEASE_JSON, H2_TOKEN, H2_LIVE", "the lines printed; eval them before the docker run"),
    ])],
    examples: &["h2 live hosts start --map lockout --as Alpha", "h2 live hosts start --map lockout --bots 3 --max-players 8 --data ~/live/server", "h2 live hosts start --map lockout --no-launch --as Alpha"],
    see: &["docs/live/live-server/dedicated-host/dedicated-host.md", "ship/deploy/host/README.md"],
};

pub(crate) static HELP_LIST: Help = Help {
    name: "h2 live hosts list",
    usage: &["h2 live hosts list [--live URL] [--data DIR | --as GAMERTAG]"],
    summary: "List running and recent dedicated hosts with their costs, as JSON.",
    commands: &[],
    options: &[
        ("--live <URL>", "the Live server (default: $H2_LIVE_SERVER, then http://127.0.0.1:8074)"),
        ("--data <DIR>", "sign as the operator, with the server key in DIR"),
        ("--as <GAMERTAG>", "sign as this admin account instead of --data"),
    ],
    sections: &[],
    examples: &["h2 live hosts list --as Alpha", "h2 live hosts list --data ~/live/server"],
    see: &["docs/live/live-server/dedicated-host/dedicated-host.md"],
};

pub(crate) static HELP_STOP: Help = Help {
    name: "h2 live hosts stop",
    usage: &["h2 live hosts stop LEASE [--live URL] [--data DIR | --as GAMERTAG]"],
    summary: "Stop one dedicated host.",
    commands: &[],
    options: &[
        ("--live <URL>", "the Live server (default: $H2_LIVE_SERVER, then http://127.0.0.1:8074)"),
        ("--data <DIR>", "sign as the operator, with the server key in DIR"),
        ("--as <GAMERTAG>", "sign as this admin account instead of --data"),
    ],
    sections: &[("ARGUMENTS", &[("LEASE", "the lease id from `hosts list`")])],
    examples: &["h2 live hosts stop 7f3a --as Alpha"],
    see: &["docs/live/live-server/dedicated-host/dedicated-host.md"],
};

/// The parsed command: the `POST /v1/admin/hosts` body (docs/live/live-server/api/live-api.md).
pub struct HostStart {
    map: String,
    variant: Option<String>,
    max_players: u8,
    bots: u8,
    class: HostClass,
    region: Option<String>,
    transport: Option<Transport>,
    launch: bool,
}

impl HostStart {
    pub fn parse(args: &mut Args) -> Result<Self> {
        let map = args
            .take("--map")?
            .ok_or_else(|| HELP_START.error("--map is required"))?;
        ensure!(
            (1..=64).contains(&map.len()) && map.is_ascii(),
            "--map must be 1 to 64 ASCII characters"
        );
        let variant = args.take("--variant")?;
        let max_players: u8 = args
            .take("--max-players")?
            .map_or(Ok(8), |n| n.parse())
            .context("--max-players must be a whole number")?;
        ensure!(
            (1..=16).contains(&max_players),
            "--max-players must be between 1 and 16"
        );
        let bots: u8 = args
            .take("--bots")?
            .map_or(Ok(0), |n| n.parse())
            .context("--bots must be a whole number")?;
        ensure!(
            bots < max_players,
            "--bots must leave a seat for a person: at most --max-players minus one ({})",
            max_players - 1
        );
        let class = match args.take("--class")?.as_deref() {
            None => HostClass::Small,
            Some("small") => HostClass::Small,
            Some("large") => HostClass::Large,
            Some(other) => bail!("--class must be small or large, not {other:?}"),
        };
        let region = args.take("--region")?;
        let transport = match args.take("--transport")?.as_deref() {
            None => None,
            Some("udp") => Some(Transport::Udp),
            Some("tunnel") => Some(Transport::Tunnel),
            Some(other) => bail!("--transport must be udp or tunnel, not {other:?}"),
        };
        let launch = !args.flag("--no-launch");
        Ok(Self {
            map,
            variant,
            max_players,
            bots,
            class,
            region,
            transport,
            launch,
        })
    }

    fn body(&self) -> Value {
        json!({
            "map": self.map,
            "variant": self.variant,
            "max_players": self.max_players,
            "bots": self.bots,
            "class": self.class,
            "region": self.region,
            "transport": self.transport,
            "launch": self.launch,
        })
    }
}

pub fn start(mut args: Args) -> Result<()> {
    let live = args.take("--live")?;
    let request = HostStart::parse(&mut args)?;
    let client = Client::connect(live)?;
    let signer = Signer::from_args(&mut args, &client)?;
    args.positional_for(&HELP_START)?;
    let token = signer.token(&client, live_server::admin::LXM_ADMIN_WRITE)?;
    let req = client.agent.post(&client.url("/admin/hosts"));
    let body = request.body().to_string();
    let text = live_cmd::call(client.authorized(req, token)?, Some(body.as_bytes()))?;
    let reply: Value =
        serde_json::from_str(&text).context("the server's reply is not a host start")?;
    let lease = reply
        .get("lease")
        .filter(|l| l.is_object())
        .context("the server's reply has no lease")?;
    if !request.launch {
        let token = reply["token"]
            .as_str()
            .context("this server did not answer a host token for a --no-launch start")?;
        print!("{}", env_lines(&client.base, lease, token));
        eprintln!(
            "lease {id} is reserved and times out until its container registers; \
             eval the lines above before the docker run",
            id = lease["id"].as_str().unwrap_or("?")
        );
    } else {
        println!("{}", serde_json::to_string_pretty(lease)?);
    }
    Ok(())
}

/// `GET /v1/admin/hosts`: running and recent hosts with their costs, printed
/// as the server's JSON.
pub fn list(mut args: Args) -> Result<()> {
    let live = args.take("--live")?;
    let client = Client::connect(live)?;
    let signer = Signer::from_args(&mut args, &client)?;
    if !args.positional_for(&HELP_LIST)?.is_empty() {
        return Err(HELP_LIST.error("list takes no arguments"));
    }
    let token = signer.token(&client, live_server::invites::LXM_ADMIN_READ)?;
    let req = client.agent.get(&client.url("/admin/hosts"));
    let text = live_cmd::call(client.authorized(req, token)?, None)?;
    let reply: Value =
        serde_json::from_str(&text).context("the server's reply is not a host list")?;
    println!("{}", serde_json::to_string_pretty(&reply)?);
    Ok(())
}

/// `POST /v1/admin/hosts/{lease}/stop`: stop one host with reason `stopped`.
pub fn stop(mut args: Args) -> Result<()> {
    let live = args.take("--live")?;
    let client = Client::connect(live)?;
    let signer = Signer::from_args(&mut args, &client)?;
    let [lease]: [String; 1] = args
        .positional_for(&HELP_STOP)?
        .try_into()
        .map_err(|_| HELP_STOP.error("stop takes one LEASE"))?;
    if lease.is_empty()
        || !lease
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(HELP_STOP.error("LEASE must be a lease id"));
    }
    let token = signer.token(&client, live_server::admin::LXM_ADMIN_WRITE)?;
    let req = client
        .agent
        .post(&client.url(&format!("/admin/hosts/{lease}/stop")));
    live_cmd::call(client.authorized(req, token)?, None)?;
    eprintln!("lease {lease} stopped");
    Ok(())
}

/// The `--no-launch` output: `VAR=value` lines a shell can `eval` before the
/// manual `docker run` (which passes them with `-e`). Every value is either
/// bare (all characters inert in an assignment) or single-quoted with
/// embedded quotes escaped, so `eval` cannot split on, or inject through,
/// the lease JSON.
pub fn env_lines(live_url: &str, lease: &Value, token: &str) -> String {
    let id = lease["id"].as_str().expect("a lease has an id");
    format!(
        "H2_LEASE={}\nH2_HOST_LEASE_JSON={}\nH2_TOKEN={}\nH2_LIVE={}\n",
        shell_value(id),
        shell_value(&lease.to_string()),
        shell_value(token),
        shell_value(live_url),
    )
}

/// A value for a `VAR=value` line `eval` reads: bare when every character is
/// inert in an assignment, otherwise single-quoted with `'` as `'\''`.
pub fn shell_value(value: &str) -> String {
    let inert = |b: u8| {
        b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':' | b'/' | b'=' | b'~')
    };
    if !value.is_empty() && value.bytes().all(inert) {
        return value.to_owned();
    }
    let mut quoted = String::with_capacity(value.len() + 2);
    quoted.push('\'');
    for c in value.chars() {
        if c == '\'' {
            quoted.push_str("'\\''");
        } else {
            quoted.push(c);
        }
    }
    quoted.push('\'');
    quoted
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(flags: &[&str]) -> Result<HostStart> {
        HostStart::parse(&mut Args(flags.iter().map(|s| s.to_string()).collect()))
    }

    #[test]
    fn parses_the_defaults_and_every_flag() {
        let start = parsed(&["--map", "lockout"]).unwrap();
        assert_eq!(start.map, "lockout");
        assert_eq!(start.max_players, 8);
        assert_eq!(start.bots, 0);
        assert_eq!(start.class, HostClass::Small);
        assert!(start.variant.is_none());
        assert!(start.region.is_none());
        assert!(start.transport.is_none());
        assert!(start.launch);
        assert_eq!(
            start.body(),
            json!({
                "map": "lockout", "variant": null, "max_players": 8, "bots": 0,
                "class": "small", "region": null, "transport": null, "launch": true,
            })
        );
        let full = parsed(&[
            "--map",
            "gemini",
            "--variant",
            "Slayer's Rift",
            "--max-players",
            "16",
            "--bots",
            "15",
            "--class",
            "large",
            "--region",
            "lhr",
            "--transport",
            "tunnel",
            "--no-launch",
        ])
        .unwrap();
        assert!(!full.launch);
        assert_eq!(
            full.body(),
            json!({
                "map": "gemini", "variant": "Slayer's Rift", "max_players": 16, "bots": 15,
                "class": "large", "region": "lhr", "transport": "tunnel", "launch": false,
            })
        );
    }

    #[test]
    fn rejects_bad_arguments() {
        let long = "l".repeat(65);
        for bad in [
            vec![],
            vec!["--map"],
            vec!["--map", ""],
            vec!["--map", "lockoüt"],
            vec!["--map", long.as_str()],
            vec!["--map", "lockout", "--max-players", "0"],
            vec!["--map", "lockout", "--max-players", "17"],
            vec!["--map", "lockout", "--max-players", "eight"],
            vec!["--map", "lockout", "--bots", "8"],
            vec!["--map", "lockout", "--max-players", "4", "--bots", "4"],
            vec!["--map", "lockout", "--bots", "-1"],
            vec!["--map", "lockout", "--bots", "three"],
            vec!["--map", "lockout", "--class", "huge"],
            vec!["--map", "lockout", "--transport", "tcp"],
        ] {
            assert!(parsed(&bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn env_lines_are_quote_safe_for_eval() {
        let lease = json!({"id": "hl-x1", "map": "lockout", "variant": "it's"});
        let lines = env_lines("http://127.0.0.1:8074", &lease, "abc.def");
        assert_eq!(
            lines,
            "H2_LEASE=hl-x1\n\
             H2_HOST_LEASE_JSON='{\"id\":\"hl-x1\",\"map\":\"lockout\",\"variant\":\"it'\\''s\"}'\n\
             H2_TOKEN=abc.def\n\
             H2_LIVE=http://127.0.0.1:8074\n"
        );
        // The JSON round-trips through the quoting: strip the outer quotes
        // and undo the escape, and it parses to the same lease.
        let quoted = lines
            .lines()
            .nth(1)
            .unwrap()
            .strip_prefix("H2_HOST_LEASE_JSON=")
            .unwrap();
        let inner = &quoted[1..quoted.len() - 1];
        assert_eq!(
            serde_json::from_str::<Value>(&inner.replace("'\\''", "'")).unwrap(),
            lease
        );
        // A URL a shell would split on is quoted too.
        assert_eq!(
            shell_value("http://127.0.0.1:8074/?lease=1&token=2"),
            "'http://127.0.0.1:8074/?lease=1&token=2'"
        );
        // A token stays bare, and an empty value never becomes a bare word.
        assert_eq!(shell_value("aB.c-d_e~"), "aB.c-d_e~");
        assert_eq!(shell_value(""), "''");
    }
}

#[cfg(test)]
mod help_tests {
    #[test]
    fn help_documents_every_flag() {
        // --data and --as are read by `Signer::from_args` in live_recovery.rs.
        cli_help::assert_help_documented!([super::HELP_START, super::HELP_LIST, super::HELP_STOP], &["--data", "--as"]);
    }
}
