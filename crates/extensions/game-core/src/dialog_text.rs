//! Text for the stock dialog's message box: at most [`MAX_LINES`] lines of at
//! most [`LINE_CHARS`] characters, broken with `\r\n` and never holding `|`,
//! the measurements of [`crate::live_notice`]. The sign-in prompt lays its
//! pages out with it (`crate::signin_screen`).

use live_proto::recovery::RecoveryInfo;

/// Lines the dialog's message box holds.
pub const MAX_LINES: usize = 5;
/// Characters per line that measure under the box's 240 pixels.
pub const LINE_CHARS: usize = 40;

/// The once-shown recovery page: the current code with its seconds left,
/// the authenticator key in groups of four, and how to use it.
pub fn recovery_lines(info: &RecoveryInfo, now: i64) -> Vec<String> {
    let left = (info.expires_at - now).clamp(0, info.period.max(0));
    let groups: Vec<String> = info
        .secret
        .as_bytes()
        .chunks(4)
        .map(|c| String::from_utf8_lossy(c).into_owned())
        .collect();
    let mut lines = vec![
        format!("Code now: {} ({left} s left)", info.code),
        "Authenticator key:".into(),
    ];
    lines.extend(groups.chunks(4).map(|g| g.join(" ")));
    lines.push("New device: Recover, gamertag + code".into());
    lines
}

/// Greedy word wrap to `width` characters; a word longer than a line is
/// cut.
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let mut word = word.to_string();
        while word.chars().count() > width {
            if !line.is_empty() {
                lines.push(std::mem::take(&mut line));
            }
            let head: String = word.chars().take(width).collect();
            word = word.chars().skip(width).collect();
            lines.push(head);
        }
        if line.is_empty() {
            line = word;
        } else if line.chars().count() + 1 + word.chars().count() <= width {
            line.push(' ');
            line.push_str(&word);
        } else {
            lines.push(std::mem::replace(&mut line, word));
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// Lines as the dialog takes them: each wrapped to [`LINE_CHARS`], `|`
/// (a markup escape) and control characters replaced, at most
/// [`MAX_LINES`], joined with `\r\n`.
pub fn layout(lines: &[String]) -> String {
    lines
        .iter()
        .flat_map(|l| {
            let clean: String = l
                .chars()
                .map(|c| if c == '|' || c.is_control() { '?' } else { c })
                .collect();
            if clean.chars().count() <= LINE_CHARS {
                vec![clean]
            } else {
                wrap(&clean, LINE_CHARS)
            }
        })
        .take(MAX_LINES)
        .collect::<Vec<_>>()
        .join("\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info() -> RecoveryInfo {
        RecoveryInfo {
            secret: "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567".into(),
            otpauth: "otpauth://totp/x".into(),
            code: "123-456".into(),
            period: 30,
            expires_at: 1_000_020,
        }
    }

    fn fits(text: &str) {
        let lines: Vec<&str> = text.split("\r\n").collect();
        assert!(lines.len() <= MAX_LINES, "{text:?}");
        assert!(
            lines
                .iter()
                .all(|l| l.chars().count() <= LINE_CHARS && !l.contains(['\r', '\n', '|'])),
            "{text:?}"
        );
    }

    #[test]
    fn the_recovery_page_fits_and_counts_down() {
        let lines = recovery_lines(&info(), 1_000_003);
        assert_eq!(
            lines,
            [
                "Code now: 123-456 (17 s left)",
                "Authenticator key:",
                "ABCD EFGH IJKL MNOP",
                "QRST UVWX YZ23 4567",
                "New device: Recover, gamertag + code",
            ]
        );
        fits(&layout(&lines));
        assert!(recovery_lines(&info(), 1_000_050)[0].starts_with("Code now: 123-456 (0 s left)"));
    }

    #[test]
    fn layout_wraps_cleans_and_caps() {
        assert_eq!(wrap("a bb ccc", 4), ["a bb", "ccc"]);
        assert_eq!(wrap(&"x".repeat(9), 4), ["xxxx", "xxxx", "x"]);
        let long = vec!["word ".repeat(30), "a|b\nc".into()];
        let text = layout(&long);
        fits(&text);
        assert_eq!(text.split("\r\n").count(), MAX_LINES);
        assert_eq!(layout(&["a|b\nc".into()]), "a?b?c");
    }
}
