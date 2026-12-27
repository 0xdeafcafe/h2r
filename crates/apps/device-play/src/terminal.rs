//! Commands the person has to see, in a terminal of their own: a debugger,
//! and terms that only they can accept.

use std::path::{Path, PathBuf};

use crate::tools::{Call, Tools};

/// One command as it is typed there.
fn typed(call: &Call, windows: bool) -> String {
    let quote = |word: &str| {
        let plain = |c: char| c.is_ascii_alphanumeric() || "-_./:=+,@%".contains(c);
        if !word.is_empty() && word.chars().all(plain) {
            word.to_owned()
        } else if windows {
            format!("\"{}\"", word.replace('"', "\\\""))
        } else {
            format!("'{}'", word.replace('\'', "'\\''"))
        }
    };
    let mut line = String::new();
    for (key, value) in &call.env {
        let value = value.to_string_lossy();
        line += &if windows {
            format!("set \"{key}={value}\" & ")
        } else {
            format!("{key}={} ", quote(&value))
        };
    }
    let words = std::iter::once(&call.program).chain(&call.args);
    let words: Vec<String> = words.map(|w| quote(&w.to_string_lossy())).collect();
    line + &words.join(" ")
}

/// Runs `calls` one after another in a terminal window. Where none can be
/// opened, the error has what to type.
pub fn show(tools: &dyn Tools, dir: &Path, name: &str, calls: &[Call]) -> Result<(), String> {
    let windows = cfg!(windows);
    let lines: Vec<String> = calls.iter().map(|c| typed(c, windows)).collect();
    let by_hand = |why: String| format!("{why}. In a terminal, run: {}", lines.join(" && "));
    if !cfg!(any(windows, target_os = "macos")) && !cfg!(test) {
        return Err(by_hand("No terminal can be opened from here".to_owned()));
    }
    let file: PathBuf = dir.join(format!(
        "{name}.{}",
        if windows { "bat" } else { "command" }
    ));
    let text = if windows {
        format!("@echo off\r\n{}\r\npause\r\n", lines.join("\r\n"))
    } else {
        format!("#!/bin/sh\nset -e\n{}\n", lines.join("\n"))
    };
    let write = || -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        std::fs::write(&file, text)?;
        #[cfg(unix)]
        std::fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
        Ok(())
    };
    write()
        .map_err(|e| e.to_string())
        .and_then(|()| tools.open(&file.to_string_lossy()))
        .map_err(by_hand)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::temp::Temp;
    use crate::tools::acted::Acted;

    #[test]
    fn a_command_is_typed_as_its_words_are() {
        let call = Call::new("lldb")
            .arg("-o")
            .arg("process attach --name it's")
            .env("DEVELOPER_DIR", "/X code");
        assert_eq!(
            typed(&call, false),
            r"DEVELOPER_DIR='/X code' lldb -o 'process attach --name it'\''s'"
        );
        assert_eq!(
            typed(&call, true),
            "set \"DEVELOPER_DIR=/X code\" & lldb -o \"process attach --name it's\""
        );
    }

    #[test]
    fn the_file_is_the_persons_and_is_opened() {
        let temp = Temp::new("terminal");
        let tools = Acted::default();
        show(&tools, &temp.0, "debug", &[Call::new("lldb")]).unwrap();
        assert_eq!(tools.asked("open "), 1);
        assert_eq!(std::fs::read_dir(&temp.0).unwrap().count(), 1);
    }
}
