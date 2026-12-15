package main

// PostToolUse hook for coding agents: sweep the target after a build.
//
// After a Bash command that ran `cargo` or `h2 build`/`h2 emit`
// (.claude/settings.json), starts scripts/prune-target-after in the
// background for the worktree the command ran in. The sweep drops what the
// build left behind (docs/dev/build-speed.md, "After every build"). Never
// blocks and never fails the command.

import (
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"syscall"
)

var (
	pruneBuildRe = regexp.MustCompile(`(?:^|[\s;&|(])(?:cargo\s|(?:\S*/)?h2\s+(?:build|emit)\b)`)
	// agent-build handles its own Cargo commands, including dry runs.
	wrappedCargoRe = regexp.MustCompile(`(?:^|[\s;&|(])(?:\S*/)?agent-build\s+cargo\b`)
	// Sweeping or pruning is not a build.
	pruneSkipRe = regexp.MustCompile(`cargo\s+xtask\s+prune|prune-target-after|cargo-after`)
	pruneCdRe   = regexp.MustCompile(`^\s*cd\s+(\S+)\s*(?:&&|;)`)
)

func isBuild(command string) bool {
	command = wrappedCargoRe.ReplaceAllString(command, " ")
	return pruneBuildRe.MatchString(command) && !pruneSkipRe.MatchString(command)
}

func pruneWorktreeDir(command, cwd string) string {
	if m := pruneCdRe.FindStringSubmatch(command); m != nil {
		return joinDir(cwd, expandUser(unquote(m[1])))
	}
	return cwd
}

// scriptsDir is the repository's scripts directory: the wrapper names it,
// else the project directory's.
func scriptsDir() string {
	if d := os.Getenv("H2_SCRIPTS_DIR"); d != "" {
		return d
	}
	return filepath.Join(os.Getenv("CLAUDE_PROJECT_DIR"), "scripts")
}

func runPruneAfterBuild(in io.Reader) int {
	ev, ok := readEvent(in)
	if !ok {
		return 0
	}
	command := eventCommand(ev)
	if !isBuild(command) {
		return 0
	}
	top := gitOut(pruneWorktreeDir(command, eventCwd(ev)), "rev-parse", "--show-toplevel")
	if top != "" {
		c := exec.Command(filepath.Join(scriptsDir(), "prune-target-after"), top)
		c.SysProcAttr = &syscall.SysProcAttr{Setsid: true}
		if c.Start() == nil {
			_ = c.Process.Release()
		}
	}
	return 0
}
