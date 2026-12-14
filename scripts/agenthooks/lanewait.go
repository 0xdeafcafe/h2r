package main

// PreToolUse hook: lane agents never wait.
//
// A lane (a subagent) writes code and reports. It does not start
// background work and then sit idle for the notification, poll, sleep, or
// watch: each wake-up reloads its whole context, and the coordinator
// compiles and runs everything in one batch anyway.
//
// Refused in a lane:
//
//   - Bash with `run_in_background`, or a command that runs `sleep`, `wait`,
//     `rush watch` or a `while`/`until` polling loop.
//   - The Monitor, ScheduleWakeup and TaskOutput tools.
//   - Any compile or run: cargo (build, clippy, run, a bare test), rustc,
//     clang, make, buck, `cargo xtask test`, and `h2 build/emit/run/sim/serve/lab`,
//     except the lane form below. The coordinator builds, boots and runs the
//     tests: a lane's test binaries linked 30 GB or more per lane target and
//     filled the Builds volume.
//
// Allowed in a lane, alone in its command (`laneAllowed`):
//
//   - `cargo check -p <crate>...` with `--tests`, `--all-features`,
//     `--no-default-features` or `--features <list>`.
//
// A main session is never a lane. Exit 2 blocks the call and shows the reason.

import (
	"fmt"
	"io"
	"regexp"
	"strings"
)

var buildRe = regexp.MustCompile(
	`(?:^|[;&|(\n]|\$\()\s*(?:\w+=\S*\s+)*(?:rtk\s+(?:proxy\s+)?)?` +
		`(?:(?:cargo|rustc|clang|ninja|make|buck2?)\b|h2\s+(?:build|emit|run|sim|serve|lab)\b)`)

// The lane form, as the whole command (an optional `cd <dir> &&` first, an
// optional `2>&1 | tail/head/grep ...` after). The job pool hook puts its
// assignment and `nice -n 10` before the cargo.
const (
	lanePrefix = `^\s*(?:cd\s+\S+\s*&&\s*)?(?:\w+=\S*\s+)*(?:nice\s+-n\s+\d+\s+)?(?:rtk\s+(?:proxy\s+)?)?`
	laneSuffix = "(?:\\s+2>&1)?(?:\\s*\\|\\s*(?:tail|head|grep|rg)\\b[^;&|`$()]*)*\\s*$"
	// `-p <crate>` and the flags in any order.
	laneCheckArgs = `(?:\s+(?:-p\s+[\w-]+|--tests|--all-features|--no-default-features|--features[ =][\w,-]+|--quiet|-q))+`
)

var laneAllowedRes = []*regexp.Regexp{
	regexp.MustCompile(lanePrefix + `cargo\s+check` + laneCheckArgs + laneSuffix),
}

var (
	heredocRe = regexp.MustCompile(`<<-?\s*['"]?(\w+)['"]?`)
	quotedRe  = regexp.MustCompile(`'[^']*'|"(?:[^"\\]|\\\\.)*"`)
)

// codeOnly is the command with heredoc bodies and quoted strings blanked: a
// word like `wait` in a file being written or a commit message is text, not
// a command.
func codeOnly(cmd string) string {
	var out []string
	lines := strings.Split(cmd, "\n")
	for i := 0; i < len(lines); {
		line := lines[i]
		out = append(out, line)
		m := heredocRe.FindStringSubmatch(line)
		i++
		if m != nil {
			for i < len(lines) && strings.TrimSpace(lines[i]) != m[1] {
				i++
			}
			i++
		}
	}
	return quotedRe.ReplaceAllString(strings.Join(out, "\n"), "''")
}

func laneAllowed(cmd string) bool {
	if strings.Contains(strings.TrimSpace(cmd), "\n") {
		return false
	}
	ok := false
	for _, a := range laneAllowedRes {
		if a.MatchString(cmd) {
			ok = true
		}
	}
	// The form names its crates.
	return ok && strings.Contains(cmd, " -p ")
}

var waitRe = regexp.MustCompile(
	`(?:^|[\s;&|(])(?:sleep|wait)\b` +
		`|\brush\s+watch\b` +
		`|(?:^|[\s;&|(])(?:while|until)\s`)

const laneReason = "refused: lanes never wait (no background commands, sleep, wait, polling " +
	"loops, Monitor, ScheduleWakeup or TaskOutput) and compile only through " +
	"`cargo check -p <crate> [--tests]`, ALONE in its own Bash command " +
	"(optionally `cd <dir> &&` first and `2>&1 | tail -N` after). Lanes run " +
	"no tests: write them and name them in the report; the coordinator runs " +
	"them (test binaries filled the shared build disk)\n"

// isLane: only a subagent is a lane; Claude Code names it in the hook's
// input. A main session is never one, whatever worktree it runs in.
func isLane(ev map[string]any) bool {
	return truthy(ev["agent_id"]) || truthy(ev["agent_type"])
}

// laneRefuses says whether the hook refuses this call.
func laneRefuses(ev map[string]any) bool {
	if !isLane(ev) {
		return false
	}
	switch str(ev["tool_name"]) {
	case "Monitor", "ScheduleWakeup", "TaskOutput":
		return true
	case "Bash":
		in := obj(ev["tool_input"])
		code := codeOnly(str(in["command"]))
		return truthy(in["run_in_background"]) || waitRe.MatchString(code) ||
			(buildRe.MatchString(code) && !laneAllowed(code))
	}
	return false
}

func runLaneNoWait(in io.Reader, errOut io.Writer) int {
	ev, ok := readEvent(in)
	if !ok {
		return 0
	}
	if laneRefuses(ev) {
		fmt.Fprint(errOut, laneReason)
		return 2
	}
	return 0
}
