//! Per-terminal shell startup files and an atomic index of the open map.
//! All command and option candidates come from the h2 executable itself.
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use anyhow::Result;
use portable_pty::CommandBuilder;
use tempfile::TempDir;

use crate::App;

pub(super) struct Completion {
    dir: TempDir,
    revision: Option<u64>,
    repo: PathBuf,
}

impl Completion {
    pub(super) fn refresh(&mut self, app: &App) -> io::Result<()> {
        let root = app.tags_root();
        if self.revision == Some(app.tags.shape_rev()) && self.repo == root {
            return Ok(());
        }
        let mut tmp = tempfile::NamedTempFile::new_in(self.dir.path())?;
        {
            let mut file = io::BufWriter::new(&mut tmp);
            let names = app
                .tags
                .tags()
                .iter()
                .map(|tag| (crate::app::kinds::group_id(tag.group), &tag.name))
                .collect::<Vec<_>>();
            serde_json::to_writer(&mut file, &(&root, names)).map_err(io::Error::other)?;
            file.flush()?;
        }
        tmp.persist(self.dir.path().join("tags"))?;
        self.revision = Some(app.tags.shape_rev());
        self.repo = root;
        Ok(())
    }
}

pub(super) fn configure(cmd: &mut CommandBuilder, shell: &Path, app: &App) -> Result<Completion> {
    let dir = tempfile::Builder::new()
        .prefix("studio-console-")
        .tempdir()?;
    let root = dir.path();
    cmd.env("STUDIO_CONSOLE_TAGS", root.join("tags"));
    let h2 = crate::play::launch::find_h2(None).unwrap_or_else(|| "h2".into());
    cmd.env("STUDIO_CONSOLE_H2", h2);
    match shell.file_stem().and_then(|s| s.to_str()) {
        Some("bash") => {
            let rc = root.join("bashrc");
            fs::write(&rc, include_str!("completion/bash"))?;
            cmd.arg("--rcfile");
            cmd.arg(rc);
            cmd.arg("-i");
        }
        Some("zsh") => {
            // zsh reads .zshenv before .zshrc. Preserve the user's own
            // .zshenv, including any ZDOTDIR it selects for .zshrc.
            cmd.env("STUDIO_CONSOLE_INIT", root);
            if let Some(zdotdir) = std::env::var_os("ZDOTDIR") {
                cmd.env("STUDIO_CONSOLE_USER_ZDOTDIR", zdotdir);
            }
            cmd.env("ZDOTDIR", root);
            fs::write(root.join(".zshenv"), include_str!("completion/zshenv"))?;
            fs::write(root.join(".zshrc"), include_str!("completion/zshrc"))?;
            cmd.arg("-i");
        }
        Some("fish") => {
            cmd.arg("-i");
            cmd.arg("-C");
            cmd.arg(include_str!("completion/fish"));
        }
        Some("pwsh" | "powershell") => {
            // Text, not a file: a script file may be forbidden to run. The
            // user's profile is read first.
            cmd.args(["-NoLogo", "-NoExit", "-Command", include_str!("completion/powershell")]);
        }
        _ => {} // An unknown shell gets its native PTY startup.
    }
    let mut result = Completion {
        dir,
        revision: None,
        repo: PathBuf::new(),
    };
    result.refresh(app)?;
    Ok(result)
}
