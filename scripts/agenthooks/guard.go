package main

// PreToolUse hook for coding agents: cargo goes through the shared caches.
//
// Every Bash command an agent runs in any h2recomp worktree passes through
// here (.claude/settings.json). It refuses the cargo uses that skip the
// machine-wide caches:
//
//   - `cargo test` / `cargo nextest`: tests run through `cargo xtask test`,
//     which tests only the affected packages and records passes in the shared
//     ledger, so a package whose inputs already passed anywhere is skipped.
//   - `cargo install`: a fresh throwaway target every time. Run `cargo h2 ...`
//     (or `cargo h2-tools ...`) from the worktree instead.
//   - Setting RUSTC_WRAPPER, CARGO_BUILD_RUSTC_WRAPPER, SCCACHE_DIR or
//     CARGO_TARGET_DIR on the command: kache is the machine-wide rustc wrapper
//     (~/.cargo/config.toml) and each worktree's target is its own.
//
// Exit 2 blocks the command and shows the reason to the agent
// (docs/dev/build-speed.md, "6. Agents and the caches").
//
// Before an allowed cargo command, a worktree with no `target` yet gets one:
// the machine-local `target-on-builds.sh` in the repository's hooks
// directory links it to the Builds volume and `seedTarget` (seed.go) clones
// the closest warm target in. Worktrees made without `git worktree add`'s
// post-checkout hook (an agent harness's own) would otherwise build cold.
// Missing scripts or any error leave the command to run as it is.

import (
	"context"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strings"
	"syscall"
	"time"
)

type guardRule struct {
	pattern *regexp.Regexp
	reason  string
}

var guardRules = []guardRule{
	{
		regexp.MustCompile(`(?:^|[\s;&|(])cargo\s+(?:\+\S+\s+)?(?:test|nextest)\b`),
		"use `cargo xtask test -p <crate> ...` (affected packages only, shared " +
			"test ledger) instead of `cargo test`; `cargo xtask test` with no -p " +
			"tests what the branch changed",
	},
	{
		regexp.MustCompile(`(?:^|[\s;&|(])cargo\s+(?:\+\S+\s+)?install\b`),
		"don't `cargo install`: it rebuilds everything in a throwaway target; " +
			"run `cargo h2 <command>` (or `cargo h2-tools <tool>` for the map, " +
			"tag and script tools) from the worktree, which builds incrementally " +
			"in the worktree's own target",
	},
	{
		regexp.MustCompile(`(?:^|[\s;&|(])(?:export\s+)?(RUSTC_WRAPPER|CARGO_BUILD_RUSTC_WRAPPER|SCCACHE_DIR|CARGO_TARGET_DIR)=`),
		"don't set {0}: kache is the machine-wide rustc wrapper " +
			"(~/.cargo/config.toml) and each worktree keeps its own target",
	},
}

// guardCheck is the reason `command` is refused, or "" when it passes.
func guardCheck(command string) string {
	for _, r := range guardRules {
		if m := r.pattern.FindStringSubmatch(command); m != nil {
			if len(m) > 1 {
				return strings.ReplaceAll(r.reason, "{0}", m[1])
			}
			return r.reason
		}
	}
	return ""
}

var (
	cargoRe     = regexp.MustCompile(`(?:^|[\s;&|(])cargo\s`)
	leadingCdRe = regexp.MustCompile(`^\s*cd\s+(\S+)\s*(?:&&|;)`)
)

// worktreeDir is the directory a cargo command runs in: a leading
// `cd X &&` or cwd.
func worktreeDir(command, cwd string) string {
	m := leadingCdRe.FindStringSubmatch(command)
	if m == nil {
		return cwd
	}
	return joinDir(cwd, expandUser(unquote(m[1])))
}

func gitOut(dir string, args ...string) string {
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()
	out, _ := exec.CommandContext(ctx, "git", append([]string{"-C", dir}, args...)...).Output()
	return strings.TrimSpace(string(out))
}

func executable(p string) bool { return syscall.Access(p, 0x1) == nil } // X_OK

// prepareTarget links and seeds the worktree's target when it has none yet.
func prepareTarget(dir string) {
	top := gitOut(dir, "rev-parse", "--show-toplevel")
	if top == "" {
		return
	}
	if _, err := os.Lstat(filepath.Join(top, "target")); err == nil {
		return
	}
	if st, err := os.Stat(filepath.Join(top, "Cargo.toml")); err != nil || st.IsDir() {
		return
	}
	hooks := filepath.Join(gitOut(dir, "rev-parse", "--path-format=absolute", "--git-common-dir"), "hooks")
	run := func(script string, limit time.Duration) {
		if !executable(script) {
			return
		}
		ctx, cancel := context.WithTimeout(context.Background(), limit)
		defer cancel()
		c := exec.CommandContext(ctx, script, top)
		c.Dir = top
		_ = c.Run()
	}
	run(filepath.Join(hooks, "target-on-builds.sh"), 60*time.Second)
	_ = seedTarget(top, "", "debug") // an error leaves the target cold
}

func runCargoGuard(in io.Reader, errOut io.Writer) int {
	ev, ok := readEvent(in)
	if !ok {
		return 0
	}
	command := eventCommand(ev)
	reason := guardCheck(command)
	if reason == "" {
		if cargoRe.MatchString(command) {
			prepareTarget(worktreeDir(command, eventCwd(ev)))
		}
		return 0
	}
	fmt.Fprintf(errOut, "Blocked by scripts/agenthooks (cargo-guard): %s.\n", reason)
	return 2
}
