//! Where a game listens and a client connects: a Unix socket path, or
//! `tcp://HOST:PORT` (the Xbox app, which has no Unix sockets and is
//! reached over the LAN).

use std::fmt;
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Endpoint {
    /// A Unix socket at this path.
    Unix(PathBuf),
    /// A TCP address, `HOST:PORT` (`0.0.0.0:4720` to listen on every
    /// interface).
    Tcp(String),
    /// A Studio relay to a run job or a player game on a paired lab host.
    Lab {
        host: String,
        target: String,
        pid: Option<u32>,
        act: bool,
    },
}

impl Endpoint {
    /// TCP and lab addresses have explicit schemes. Other names are socket paths.
    pub fn parse(s: &str) -> Result<Endpoint, String> {
        if let Some(addr) = s.strip_prefix("lab://") {
            let usage = "expected lab://HOST/JOB or lab://HOST/player[/PID][?act=1]";
            let (host, path) = addr.split_once('/').ok_or(usage)?;
            if host.is_empty()
                || host.starts_with('-')
                || host
                    .chars()
                    .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '?' | '#'))
            {
                return Err(usage.into());
            }
            let (path, act) = path
                .strip_suffix("?act=1")
                .map_or((path, false), |p| (p, true));
            let digits = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
            let (target, pid) = if let Some(pid) = path.strip_prefix("player/") {
                if !digits(pid) {
                    return Err(usage.into());
                }
                (
                    "player",
                    Some(pid.parse::<u32>().ok().filter(|n| *n > 0).ok_or(usage)?),
                )
            } else if path == "player" || (!act && digits(path)) {
                (path, None)
            } else {
                return Err(usage.into());
            };
            return Ok(Self::Lab {
                host: host.into(),
                target: target.into(),
                pid,
                act,
            });
        }
        let tcp = s.strip_prefix("tcp://").or_else(|| s.strip_prefix("tcp:"));
        match tcp {
            Some(addr) => {
                let addr = addr.trim_end_matches('/');
                let port = addr.rsplit_once(':').map(|(_, p)| p);
                if addr.is_empty() || !port.is_some_and(|p| p.parse::<u16>().is_ok()) {
                    return Err(format!("{s}: expected tcp://HOST:PORT"));
                }
                Ok(Endpoint::Tcp(addr.to_owned()))
            }
            None if s.is_empty() => Err("an empty endpoint".into()),
            None => Ok(Endpoint::Unix(PathBuf::from(s))),
        }
    }
}

impl From<PathBuf> for Endpoint {
    fn from(p: PathBuf) -> Endpoint {
        match p.to_str().map(Endpoint::parse) {
            Some(Ok(e)) => e,
            _ => Endpoint::Unix(p),
        }
    }
}

impl fmt::Display for Endpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Endpoint::Unix(p) => write!(f, "{}", p.display()),
            Endpoint::Lab {
                host,
                target,
                pid,
                act,
            } => {
                write!(f, "lab://{host}/{target}")?;
                if let Some(pid) = pid {
                    write!(f, "/{pid}")?;
                }
                if *act {
                    write!(f, "?act=1")?;
                }
                Ok(())
            }
            Endpoint::Tcp(a) => write!(f, "tcp://{a}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lab_jobs_preserve_zeros_and_player_control_is_explicit() {
        for s in [
            "lab://lab-mac/0001",
            "lab://host/player",
            "lab://host/player?act=1",
            "lab://host/player/40?act=1",
            "lab://host/player/42",
        ] {
            assert_eq!(Endpoint::parse(s).unwrap().to_string(), s);
        }
        for tail in [
            "",
            "/1",
            "--act/player",
            "bad host/player",
            "h/0001?act=1",
            "h/../job",
            "h/player/0",
            "h/player/4294967296",
            "h/player/+1",
            "h/player?act=0",
            "h/player/",
        ] {
            assert!(Endpoint::parse(&format!("lab://{tail}")).is_err(), "{tail}");
        }
    }

    #[test]
    fn tcp_addresses_and_socket_paths() {
        assert_eq!(
            Endpoint::parse("tcp://10.0.3.29:4720"),
            Ok(Endpoint::Tcp("10.0.3.29:4720".into()))
        );
        assert_eq!(
            Endpoint::parse("tcp:0.0.0.0:4720/"),
            Ok(Endpoint::Tcp("0.0.0.0:4720".into()))
        );
        assert_eq!(
            Endpoint::parse("tcp://[::1]:9"),
            Ok(Endpoint::Tcp("[::1]:9".into()))
        );
        assert_eq!(
            Endpoint::parse("/tmp/agent.sock"),
            Ok(Endpoint::Unix("/tmp/agent.sock".into()))
        );
        for bad in [
            "tcp://",
            "tcp://host",
            "tcp://host:port",
            "tcp://h:99999",
            "",
        ] {
            assert!(Endpoint::parse(bad).is_err(), "{bad}");
        }
        assert_eq!(
            Endpoint::from(PathBuf::from("tcp://h:1")),
            Endpoint::Tcp("h:1".into())
        );
        assert_eq!(Endpoint::Tcp("h:1".into()).to_string(), "tcp://h:1");
    }
}
