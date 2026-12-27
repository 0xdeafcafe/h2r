//! `level-view --socket PATH`: draws the level it is told to open and
//! answers on PATH (docs/apps/studio/level-view.md). It ends with the
//! Studio that started it (`H2_EDITOR_PID`).

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use level_view::picture::Pictures;
use level_view::server::Server;
use level_view::state::Shared;

const USAGE: &str = "usage: level-view --socket PATH";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("level-view: {why}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let mut args = std::env::args_os().skip(1);
    let socket: PathBuf = match (args.next(), args.next(), args.next()) {
        (Some(flag), Some(path), None) if flag == "--socket" => path.into(),
        (Some(flag), None, None) if flag == "--help" => {
            println!("{USAGE}");
            return Ok(());
        }
        _ => return Err(USAGE.into()),
    };
    // Before any thread starts: the level is waited for, and no game runs in
    // this process to give way to.
    background::load_process();
    let shared = Arc::new(Shared::default());
    #[cfg(any(unix, windows))]
    parent::watch(Arc::clone(&shared));
    let ctx = gfx::GfxContext::headless().map_err(|e| format!("no GPU: {e}"))?;
    let pictures = Arc::new(Pictures::of(&ctx.device));
    let server = Server::new(Arc::clone(&shared), Arc::clone(&pictures));
    server
        .listen(&socket)
        .map_err(|e| format!("listening at {}: {e}", socket.display()))?;
    // The camera moves while the level is read on the other cores.
    background::raise_current();
    level_view::draw::run(&ctx, &shared, &pictures);
    let _ = std::fs::remove_file(&socket);
    Ok(())
}

/// The process ends when the Studio that owns it does, however that ends.
#[cfg(any(unix, windows))]
mod parent {
    use std::sync::Arc;
    use std::time::Duration;

    use level_view::state::Shared;

    /// How long the draw loop has to end before the process is ended.
    const GRACE: Duration = Duration::from_secs(2);

    /// The process `H2_EDITOR_PID` names, when it is this one's parent;
    /// what is given back returns once it has gone. It has gone once the
    /// parent is another.
    #[cfg(unix)]
    fn named(text: &str) -> Option<impl FnOnce() + Send + use<>> {
        const POLL: Duration = Duration::from_millis(500);
        // SAFETY: getppid has no preconditions.
        let parent = || unsafe { libc::getppid() };
        let pid = text.parse::<libc::pid_t>().ok().filter(|pid| *pid == parent())?;
        Some(move || {
            while parent() == pid {
                std::thread::sleep(POLL);
            }
        })
    }

    /// Windows says when a process ends, and names no other parent then.
    #[cfg(windows)]
    fn named(text: &str) -> Option<impl FnOnce() + Send + use<>> {
        let pid = text.parse::<u32>().ok()?;
        Some(move || {
            if let Err(e) = agent_proto::process::ended(pid) {
                eprintln!("level-view: cannot watch Studio (pid {pid}): {e}");
                // Studio still ends this process when it closes.
                loop {
                    std::thread::park();
                }
            }
        })
    }

    /// Ends this process with the Studio that started it.
    pub fn watch(shared: Arc<Shared>) {
        let Some(gone) = std::env::var(agent_proto::editor::PARENT_ENV).ok().and_then(|v| named(v.trim())) else {
            return;
        };
        let _ = std::thread::Builder::new()
            .name("level-view parent".into())
            .spawn(move || {
                gone();
                shared.end();
                std::thread::sleep(GRACE);
                std::process::exit(0);
            });
    }
}
