//! Claude Code in print mode returns vector artwork. Only a bounded set of
//! SVG shapes is rasterized locally. The CLI gets no tools or input files.
use std::path::PathBuf;

use super::{GenError, GenRequest, Generated, ImageSource, Stop, codex};
use resvg::{tiny_skia, usvg};

pub struct ClaudeCli(pub PathBuf);

impl Default for ClaudeCli {
    fn default() -> Self {
        Self("claude".into())
    }
}

impl ImageSource for ClaudeCli {
    fn name(&self) -> &'static str {
        "claude"
    }

    fn generate(&self, req: &GenRequest) -> Result<Generated, GenError> {
        self.generate_until(req, &Stop::default())
    }

    fn generate_until(&self, req: &GenRequest, stop: &Stop) -> Result<Generated, GenError> {
        if req.edit.is_some() || !req.references.is_empty() {
            return Err(GenError::Failed(
                "Claude draws from text only. Choose Codex for edits or reference pictures.".into(),
            ));
        }
        let (w, h) = req.size.unwrap_or((1024, 1024));
        let prompt = format!(
            "Return only one SVG drawing with xmlns=\"http://www.w3.org/2000/svg\" and viewBox=\"0 0 {w} {h}\". \
             Use flat vector shapes, inline attributes, paths, groups, and linear or radial gradients. \
             No fonts, text elements, filters, CSS, image, use, external links, or scripts. \
             Draw the following subject. The required output format remains SVG.\n\n{}",
            req.prompt
        );
        let args = [
            "-p",
            "--output-format",
            "text",
            "--tools",
            "",
            "--strict-mcp-config",
            "--no-session-persistence",
            "--disable-slash-commands",
        ]
        .map(String::from);
        let (ok, output, err) = codex::run_until(
            &self.0,
            &args,
            Some(&req.work_dir),
            Some(&prompt),
            codex::TIMEOUT,
            stop,
        )
        .map_err(|e| match e {
            GenError::Missing(_) => GenError::Missing(
                "Install Claude Code and sign in with `claude auth login`.".into(),
            ),
            other => other,
        })?;
        if !ok {
            let why = if output.trim().is_empty() {
                &err
            } else {
                &output
            };
            let message: String = why.trim().chars().take(512).collect();
            let lower = message.to_ascii_lowercase();
            return Err(
                if [
                    "not logged in",
                    "authentication",
                    "sign in",
                    "login",
                    "unauthorized",
                    "api key",
                    "api_key",
                    "oauth",
                ]
                .iter()
                .any(|s| lower.contains(s))
                {
                    GenError::Unauthenticated("Sign in with `claude auth login`.".into())
                } else if ["limit", "quota", "credits"]
                    .iter()
                    .any(|s| lower.contains(s))
                {
                    GenError::Quota("Claude has reached its usage limit. Try again later.".into())
                } else {
                    GenError::Failed("Claude could not make the picture. Check the connection and try again.".into())
                },
            );
        }
        let png = req.work_dir.join(codex::OUT_FILE);
        let bytes = rasterize(&output, w, h).map_err(GenError::NoImage)?;
        std::fs::write(&png, bytes).map_err(|e| GenError::Failed(e.to_string()))?;
        Ok(Generated {
            png,
            generator: "claude -p (SVG)".into(),
            revised_prompt: None,
        })
    }
}

fn rasterize(answer: &str, w: u32, h: u32) -> Result<Vec<u8>, String> {
    if answer.len() > 256 * 1024 || !(1..=4096).contains(&w) || !(1..=4096).contains(&h) {
        return Err("The drawing exceeds ick's size limit.".into());
    }
    let start = answer
        .find("<svg")
        .ok_or("Claude returned no SVG drawing.")?;
    let end = answer[start..]
        .find("</svg>")
        .ok_or("Claude returned an incomplete SVG drawing.")?;
    let svg = &answer[start..start + end + 6];
    let xml = usvg::roxmltree::Document::parse(svg).map_err(|e| e.to_string())?;
    for (i, node) in xml.descendants().filter(|n| n.is_element()).enumerate() {
        if i >= 2048
            || node.ancestors().take(33).count() > 32
            || !matches!(
                node.tag_name().name(),
                "svg"
                    | "g"
                    | "path"
                    | "rect"
                    | "circle"
                    | "ellipse"
                    | "line"
                    | "polygon"
                    | "polyline"
                    | "defs"
                    | "linearGradient"
                    | "radialGradient"
                    | "stop"
                    | "title"
                    | "desc"
            )
            || node
                .attributes()
                .any(|a| matches!(a.name(), "href" | "style") || a.name().starts_with("on"))
        {
            return Err("Claude returned unsupported SVG. Try a simpler vector drawing.".into());
        }
    }
    let tree =
        usvg::Tree::from_xmltree(&xml, &usvg::Options::default()).map_err(|e| e.to_string())?;
    let mut pixels = tiny_skia::Pixmap::new(w, h).ok_or("Invalid picture dimensions")?;
    let scale = tiny_skia::Transform::from_scale(
        w as f32 / tree.size().width(),
        h as f32 / tree.size().height(),
    );
    resvg::render(&tree, scale, &mut pixels.as_mut());
    if pixels.pixels().iter().all(|p| p.alpha() == 0) {
        return Err("Claude returned a blank drawing.".into());
    }
    pixels.encode_png().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_rejects_empty_external_and_executable_content() {
        for body in [
            "",
            "<script/>",
            "<image href='file:///tmp/image'/>",
            "<use href='#a'/>",
            "<g onload='x'/>",
        ] {
            let svg =
                format!("<svg xmlns='http://www.w3.org/2000/svg'><circle r='1'/>{body}</svg>");
            assert!(rasterize(if body.is_empty() { "no output" } else { &svg }, 64, 64).is_err());
        }
        assert!(
            rasterize(
                "<svg xmlns='http://www.w3.org/2000/svg' width='3' height='3'></svg>",
                8,
                8
            )
            .is_err()
        );
    }

    #[cfg(unix)]
    #[test]
    fn claude_print_uses_stdin_without_tools_and_renders_at_target_size() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("fake-claude");
        std::fs::write(&exe, r#"#!/bin/sh
set -eu
test "$1" = -p
test "$4" = --tools
test "$5" = ""
grep -q 'a blue disc'
echo '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 32"><circle cx="32" cy="16" r="12" fill="blue"/></svg>'
"#).unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o700)).unwrap();
        let mut req = GenRequest {
            edit: None,
            prompt: "a blue disc".into(),
            references: vec![],
            size: Some((64, 32)),
            work_dir: dir.path().into(),
        };
        let cli = ClaudeCli(exe);
        let made = cli.generate(&req).unwrap();
        let (w, h, rgba) = bitmap_edit::decode_png(&std::fs::read(made.png).unwrap()).unwrap();
        assert_eq!((w, h), (64, 32));
        assert_eq!(rgba[3], 0);
        let center = (16 * 64 + 32) * 4;
        assert_eq!(&rgba[center..center + 4], &[0, 0, 255, 255]);
        req.references.push("never-sent.png".into());
        assert!(matches!(cli.generate(&req), Err(GenError::Failed(_))));
    }
}
