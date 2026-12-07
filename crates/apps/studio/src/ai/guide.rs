//! The chat model's getting-started guide: what Studio is, how its agent
//! API answers from inside the window, and the repo's Studio skills
//! (`.claude/skills/h2-*/SKILL.md`), condensed. The skills are compiled in
//! with `include_str!`, so the chat reads the same workflows the repo's
//! agents do and the two cannot drift. See
//! docs/apps/studio/agent-api/agent-api-media.md, "Chat".

use std::sync::OnceLock;

/// The skills the chat reads, in order: the name, its text and, for a
/// skill mostly about tools outside Studio, the sections it keeps.
const SKILLS: &[(&str, &str, Option<&[&str]>)] = &[
    (
        "h2-studio-agent",
        include_str!("../../../../../.claude/skills/h2-studio-agent/SKILL.md"),
        None,
    ),
    (
        "h2-blockout",
        include_str!("../../../../../.claude/skills/h2-blockout/SKILL.md"),
        None,
    ),
    (
        "h2-art-bible",
        include_str!("../../../../../.claude/skills/h2-art-bible/SKILL.md"),
        None,
    ),
    (
        "h2-concepts-look",
        include_str!("../../../../../.claude/skills/h2-concepts-look/SKILL.md"),
        None,
    ),
    (
        "h2-studio-content",
        include_str!("../../../../../.claude/skills/h2-studio-content/SKILL.md"),
        None,
    ),
    (
        "h2-rules",
        include_str!("../../../../../.claude/skills/h2-rules/SKILL.md"),
        Some(&["Edit it in Studio, reload it into a game", "Pitfalls"]),
    ),
];

/// Sections no skill keeps here: finding and attaching to a socket, and
/// the lane's report. The chat is already inside the window and answers
/// the owner in the chat.
const DROPPED: &[&str] = &[
    "Find the right Studio",
    "Bound and ordinary sockets",
    "Find Studio and check what it offers",
    "Report",
    "Report what you did",
];

/// How the skills read from inside the window.
const START: &str = "\
Getting started.
Studio (h2-editor) is the workbench for Halo 2 maps and content: levels and their placements, \
block-outs from a plan, concept paintings and material looks, models, weapons, sounds, UI \
screens, HUD pieces and game type scripts. It pairs with a running game to preview them. You \
are embedded in it: every method of its agent API is a tool, and you call it directly.
- The skills below write a call as `h2 studio <method> '<json>'` or `h2-editor call ...`: \
call the tool of that method with that JSON as its arguments. Finding a socket, attaching and \
a lane's report do not apply; answer the owner in the chat.
- session.methods lists every method with its params, result, example and readiness; read it \
when a tool you need is not in your list or its shape is unclear. A `planned` method answers \
NOT_YET: do not build on it.
- An error is an answer: INVALID_PARAMS names the field, NO_DOCUMENT and NO_TARGET say what \
to open first, REFUSED says why Studio will not do it now (read its message and data; never \
route around it with another method), FAILED names the step.
- A call that writes files, exports, or starts or pairs a game is held for the owner's \
approval in the chat (that is the held call the skills describe); say what it is for first.
- Long work (concept.generate, plan.generate, look.generate, check.sweep, lighting, \
game.preview) answers with an id at once; poll its `.result` method until its state is \
final, and tell the owner what runs while it runs.
- The owner's verdicts stay the owner's: the Accept of a read, a block-out proposal, a concept \
set or a look, Key and picks, Keep, Settle, approving a reference card, enabling or exporting \
a package, and any spend confirmation. Stage the work, put it up with review.add, tell the \
owner what to look at and where, and stop. Never set `confirm: true` or raise a cap.
- A big ask (\"make a new multiplayer map, small island, forerunner structure, 2v2 ctf, \
monsoon vibes\") is the skills' workflows in order: work out what the owner wants (size, \
theme, faction, mode and players, mood), say the plan in a few lines, then run each step, \
report as you go with the pictures a step made, and stop at the first owner verdict. What \
Studio cannot do yet (a mark the generator leaves unsupported, weather it has no control \
for), say plainly.

The skills:";

/// The guide: [`START`], then each skill condensed (frontmatter, socket
/// and report sections dropped, links reduced to their text). Built once.
pub fn guide() -> &'static str {
    static GUIDE: OnceLock<String> = OnceLock::new();
    GUIDE.get_or_init(|| {
        let mut out = String::from(START);
        for (name, text, keep) in SKILLS {
            out.push_str("\n\n=== ");
            out.push_str(name);
            out.push_str(" ===\n");
            out.push_str(&condense(text, *keep));
        }
        out
    })
}

/// A skill's text for the chat: no frontmatter, no [`DROPPED`] section
/// (and with `keep`, only those `##` sections after the opening), links
/// reduced to their text, runs of blank lines to one.
pub fn condense(text: &str, keep: Option<&[&str]>) -> String {
    let body = text
        .strip_prefix("---\n")
        .and_then(|t| t.split_once("\n---\n"))
        .map_or(text, |(_, rest)| rest);
    let mut lines = Vec::new();
    let mut skip = false;
    let mut fence = false;
    for line in body.lines() {
        if line.starts_with("```") {
            fence = !fence;
        }
        if !fence && let Some(heading) = line.strip_prefix("## ") {
            let title = heading
                .trim_start_matches(|c: char| c.is_ascii_digit())
                .trim_start_matches('.')
                .trim();
            skip = DROPPED.contains(&title) || keep.is_some_and(|k| !k.contains(&title));
        }
        if !skip {
            lines.push(unlink(line));
        }
    }
    let mut out = String::new();
    let mut blank = false;
    for line in lines {
        let empty = line.trim().is_empty();
        if empty && (blank || out.is_empty()) {
            continue;
        }
        blank = empty;
        out.push_str(&line);
        out.push('\n');
    }
    out.trim_end().to_owned()
}

/// `[text](target)` as `text`.
fn unlink(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(open) = rest.find('[') {
        let after = &rest[open + 1..];
        let link = after.find("](").and_then(|close| {
            let target = &after[close + 2..];
            target.find(')').map(|end| (close, close + 2 + end + 1))
        });
        match link {
            Some((close, end)) if !after[..close].contains('[') => {
                out.push_str(&rest[..open]);
                out.push_str(&after[..close]);
                rest = &after[end..];
            }
            _ => {
                out.push_str(&rest[..=open]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_guide_carries_every_skill_and_no_socket_or_report_section() {
        let g = guide();
        for (name, ..) in SKILLS {
            assert!(g.contains(&format!("=== {name} ===")), "{name}");
        }
        for gone in [
            "## 1. Find the right Studio",
            "## 3. Bound and ordinary sockets",
            "## Report",
            "---\nname:",
        ] {
            assert!(!g.contains(gone), "{gone}");
        }
        // The workflows and the owner's rule are there.
        for kept in [
            "map.new",
            "plan.generate",
            "reference.brief",
            "concept.estimate",
            "review.add",
            "rules.reload",
            "What is the owner's",
        ] {
            assert!(g.contains(kept), "{kept}");
        }
        // Only the rules skill's Studio sections.
        assert!(!g.contains("## The loop"));
        assert!(g.contains("## Edit it in Studio, reload it into a game"));
        assert!(!g.contains("](../"), "links are reduced to their text");
    }

    #[test]
    fn condense_drops_frontmatter_sections_and_links() {
        let text = "---\nname: x\ndescription: y\n---\n\n# Title\n\nSee [the doc](a/b.md) and [c].\n\n\n## 1. Find the right Studio\n\nsocket\n\n## 2. Call one method\n\n```sh\n## not a heading\n```\n\n## Report\n\nlane\n";
        assert_eq!(
            condense(text, None),
            "# Title\n\nSee the doc and [c].\n\n## 2. Call one method\n\n```sh\n## not a heading\n```"
        );
        assert_eq!(condense(text, Some(&[])), "# Title\n\nSee the doc and [c].");
    }
}
