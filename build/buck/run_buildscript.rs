//! Run a first-party build.rs inside its crate tree, as Cargo would.
//!
//! The working directory and CARGO_MANIFEST_DIR are the crate's directory
//! inside a tree that holds the repository files at their real relative
//! paths, so build scripts that read sibling crates through `../` see them.
//! Writes the `cargo:rustc-cfg`, `rustc-env`, `rustc-link-lib` and
//! `rustc-link-search` lines in the argument file format the prelude's rustc
//! wrapper reads. Built by Buck itself with the host Rust toolchain, std only.

use std::collections::BTreeMap;
use std::path::{Component, MAIN_SEPARATOR, Path, PathBuf};
use std::process::{Command, exit};

fn die(message: impl AsRef<str>) -> ! {
    eprintln!("{}", message.as_ref());
    exit(1);
}

/// Absolute, with `.` and `..` folded away lexically.
fn abspath(path: &str) -> PathBuf {
    let cwd = std::env::current_dir().unwrap_or_else(|e| die(format!("cwd: {e}")));
    let joined = cwd.join(path);
    let mut out = PathBuf::new();
    for component in joined.components() {
        match component {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn target_cfgs(rustc: &str, target: &str) -> BTreeMap<String, Vec<String>> {
    let output = Command::new(rustc)
        .args(["--print", "cfg", "--target", target])
        .output()
        .unwrap_or_else(|e| die(format!("{rustc}: {e}")));
    if !output.status.success() {
        die(format!("{rustc} --print cfg failed:\n{}", String::from_utf8_lossy(&output.stderr)));
    }
    let mut values: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let Some((key, value)) = line.split_once('=') else { continue };
        if value.is_empty() {
            continue;
        }
        values.entry(key.to_string()).or_default().push(value.trim_matches('"').to_string());
    }
    values
}

/// Directives with no effect on a Buck build: Buck reruns a script when its
/// inputs change, and check-cfg only quiets lints.
const IGNORED_DIRECTIVES: [&str; 2] = ["rerun-if-env-changed", "rustc-check-cfg"];

/// A path inside OUT_DIR as the project-relative path rustc runs with.
fn relative_to_root(path: &str, out_dir: &str, out_dir_arg: &str) -> String {
    let inside = path == out_dir || path.starts_with(&format!("{out_dir}{MAIN_SEPARATOR}"));
    if inside { format!("{out_dir_arg}{}", &path[out_dir.len()..]) } else { path.to_string() }
}

/// `cargo:key=value` or `cargo::key=value`, with a key of `[a-z-]+`.
fn directive(line: &str) -> Option<(&str, &str)> {
    let rest = line.strip_prefix("cargo:")?;
    let rest = rest.strip_prefix(':').unwrap_or(rest);
    let (key, value) = rest.split_once('=')?;
    let valid = !key.is_empty() && key.bytes().all(|b| b.is_ascii_lowercase() || b == b'-');
    valid.then_some((key, value))
}

#[derive(Default)]
struct Args {
    buildscript: Option<String>,
    tree: Option<String>,
    manifest: Option<String>,
    out_dir: Option<String>,
    outfile: Option<String>,
    rustc: Option<String>,
    target: Option<String>,
    package: Option<String>,
    version: Option<String>,
    profile: Option<String>,
    features: Vec<String>,
    env: Vec<String>,
}

fn parse_args() -> Args {
    let mut args = Args::default();
    for arg in std::env::args().skip(1) {
        let Some((flag, value)) = arg.strip_prefix("--").and_then(|a| a.split_once('=')) else {
            die(format!("unexpected argument {arg} (expected --name=value)"));
        };
        let value = value.to_string();
        match flag {
            "buildscript" => args.buildscript = Some(value),
            "tree" => args.tree = Some(value),
            "manifest" => args.manifest = Some(value),
            "out-dir" => args.out_dir = Some(value),
            "outfile" => args.outfile = Some(value),
            "rustc" => args.rustc = Some(value),
            "target" => args.target = Some(value),
            "package" => args.package = Some(value),
            "version" => args.version = Some(value),
            "profile" => args.profile = Some(value),
            "feature" => args.features.push(value),
            "env" => args.env.push(value),
            _ => die(format!("unknown argument --{flag}")),
        }
    }
    args
}

fn need(name: &str, value: &Option<String>) -> String {
    value.clone().unwrap_or_else(|| die(format!("missing --{name}")))
}

fn main() {
    let args = parse_args();
    let buildscript = need("buildscript", &args.buildscript);
    let tree = need("tree", &args.tree);
    let manifest = need("manifest", &args.manifest);
    let out_dir_arg = need("out-dir", &args.out_dir);
    let outfile = need("outfile", &args.outfile);
    let rustc_arg = need("rustc", &args.rustc);
    let target = need("target", &args.target);
    let package = need("package", &args.package);
    let version = need("version", &args.version);
    let profile = need("profile", &args.profile);

    let manifest_dir = abspath(&format!("{tree}{MAIN_SEPARATOR}{manifest}"));
    let out_dir = abspath(&out_dir_arg);
    std::fs::create_dir_all(&out_dir).unwrap_or_else(|e| die(format!("{}: {e}", out_dir.display())));
    let rustc = if rustc_arg.contains(MAIN_SEPARATOR) {
        abspath(&rustc_arg).to_string_lossy().into_owned()
    } else {
        rustc_arg
    };
    let out_dir_str = out_dir.to_string_lossy().into_owned();
    let debug = profile == "debug";

    // Only declared inputs reach the script. The ceiling keeps git from
    // finding the checkout around buck-out.
    let mut env: BTreeMap<String, String> = BTreeMap::new();
    for entry in &args.env {
        let Some((key, value)) = entry.split_once('=') else {
            die(format!("--env={entry}: expected KEY=VALUE"));
        };
        env.insert(key.to_string(), value.to_string());
    }
    let fixed = [
        ("GIT_CEILING_DIRECTORIES", abspath(&tree).to_string_lossy().into_owned()),
        ("PATH", std::env::var("PATH").unwrap_or_default()),
        ("CARGO", "/bin/false".to_string()),
        ("CARGO_MANIFEST_DIR", manifest_dir.to_string_lossy().into_owned()),
        ("CARGO_PKG_NAME", package.clone()),
        ("CARGO_PKG_VERSION", version),
        ("DEBUG", String::from(if debug { "true" } else { "false" })),
        ("HOST", target.clone()),
        ("OPT_LEVEL", String::from(if debug { "0" } else { "3" })),
        ("OUT_DIR", out_dir_str.clone()),
        ("PROFILE", profile),
        ("RUSTC", rustc.clone()),
        ("TARGET", target.clone()),
    ];
    for (key, value) in fixed {
        env.insert(key.to_string(), value);
    }
    for feature in &args.features {
        env.insert(format!("CARGO_FEATURE_{}", feature.to_uppercase().replace('-', "_")), "1".to_string());
    }
    for (key, values) in target_cfgs(&rustc, &target) {
        env.insert(format!("CARGO_CFG_{}", key.to_uppercase()), values.join(","));
    }

    let output = Command::new(abspath(&buildscript))
        .current_dir(&manifest_dir)
        .env_clear()
        .envs(&env)
        .output()
        .unwrap_or_else(|e| die(format!("{package}: {buildscript}: {e}")));
    if !output.status.success() {
        eprint!("{}", String::from_utf8_lossy(&output.stderr));
        die(format!("{package}: build script failed: {}", output.status));
    }

    let mut flags: Vec<String> = Vec::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let Some((key, value)) = directive(line) else { continue };
        match key {
            "rustc-cfg" => flags.push(format!("--cfg={value}")),
            "rustc-env" => {
                let (name, var) = value.split_once('=').unwrap_or((value, ""));
                flags.push(format!("--env-set={name}={var}"));
            }
            "rustc-link-lib" => flags.push(format!("-l{value}")),
            "rustc-link-search" => {
                let (kind, path) = value.rsplit_once('=').unwrap_or(("", value));
                let kind = if kind.is_empty() { String::new() } else { format!("{kind}=") };
                flags.push(format!("-L{kind}{}", relative_to_root(path, &out_dir_str, &out_dir_arg)));
            }
            "rerun-if-changed" => {
                // A path the script read that the tree lacks means the
                // crate's tree in its BUCK file is stale.
                if !Path::new(&manifest_dir).join(value).exists() {
                    die(format!(
                        "{package}: build script read {value}, which is not in its crate tree; \
                         run `go -C scripts/buck run . update --first-party`"
                    ));
                }
            }
            "warning" => eprintln!("{package}: warning: {value}"),
            other if IGNORED_DIRECTIVES.contains(&other) => {}
            other => die(format!("{package}: unsupported build script directive cargo:{other}")),
        }
    }
    let text: String = flags.iter().map(|flag| format!("{flag}\n")).collect();
    std::fs::write(&outfile, text).unwrap_or_else(|e| die(format!("{outfile}: {e}")));
}
