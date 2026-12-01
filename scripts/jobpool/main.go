// h2-jobpool: one compile budget for the whole machine
// (docs/dev/build-speed.md, "The job pool").
//
// Every agent's cargo draws its rustc slots from a GNU make jobserver
// given as a FIFO (CARGO_MAKEFLAGS=--jobserver-auth=fifo:PATH, which
// cargo's jobserver client honours). Two pools:
//
//   - lane: subagents and lane worktrees. A fixed share, so a lane's
//     `cargo check -p` never waits behind the coordinator's batch and ends
//     inside the lane's prompt-cache window.
//   - batch: the coordinator. It also gets the lane share while no lane
//     is compiling, and gives it back within a tick when one starts.
//
// `run` is the daemon (launchd keeps it up). It holds both FIFOs open (a
// FIFO with no holder loses its tokens) and rebalances every tick. While
// no cargo or rustc runs it resets both pools, which returns tokens lost
// to a killed cargo. `hook` is the agents' PreToolUse hook
// (.claude/settings.json): it puts the pool's CARGO_MAKEFLAGS before each
// cargo in a Bash command. With the daemon down it changes nothing and
// cargo uses its own -j.
//
//	go run ./scripts/jobpool install   # build, install to the cache's bin, start under launchd
//	h2-jobpool status                  # free tokens in each pool
package main

import (
	"bytes"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strconv"
	"strings"
	"syscall"
	"time"
)

const (
	label = "red.forbes.h2recomp.jobpool"
	tick  = 2 * time.Second
)

// The coordinator's worktrees (scripts/lane-no-wait.py keeps the same set).
var coordinatorWorktrees = map[string]bool{"d3d-frame-tail": true, "coord-integ": true}

func cacheDir() string {
	if d := os.Getenv("H2_CACHE_DIR"); d != "" {
		return d
	}
	home, _ := os.UserHomeDir()
	return filepath.Join(home, "Library", "Caches", "h2recomp")
}

func dir() string             { return filepath.Join(cacheDir(), "jobpool") }
func fifo(pool string) string { return filepath.Join(dir(), pool) }

// sizes gives the lane pool and the batch pool's least and most. Each
// cargo also runs one job on its implicit token, so the pools hold less
// than the core count.
func sizes() (lane, batchMin, batchMax int) {
	cores := runtime.NumCPU()
	lane = max(cores*6/10, 2)
	batchMin = max(cores-lane-2, 1)
	batchMax = max(cores-1, batchMin)
	return
}

func main() {
	cmd := "help"
	if len(os.Args) > 1 {
		cmd = os.Args[1]
	}
	var err error
	switch cmd {
	case "run":
		err = run()
	case "status":
		err = status()
	case "install":
		err = install()
	case "hook":
		err = hook(os.Stdin, os.Stdout)
	case "env":
		pool := "batch"
		if len(os.Args) > 2 {
			pool = os.Args[2]
		}
		fmt.Println(env(pool))
	default:
		fmt.Print("h2-jobpool run|status|install|hook|env <lane|batch>\n")
		os.Exit(2)
	}
	if err != nil {
		fmt.Fprintln(os.Stderr, "h2-jobpool:", err)
		os.Exit(1)
	}
}

func alive() bool {
	b, err := os.ReadFile(filepath.Join(dir(), "pid"))
	if err != nil {
		return false
	}
	pid, err := strconv.Atoi(strings.TrimSpace(string(b)))
	if err != nil || syscall.Kill(pid, 0) != nil {
		return false
	}
	for _, p := range []string{"lane", "batch"} {
		if _, err := os.Stat(fifo(p)); err != nil {
			return false
		}
	}
	return true
}

// env is the CARGO_MAKEFLAGS value for a pool, empty when the daemon is
// down. No spaces: the hook puts it on the command line unquoted.
func env(pool string) string {
	if (pool != "lane" && pool != "batch") || !alive() {
		return ""
	}
	return "--jobserver-auth=fifo:" + fifo(pool)
}

func open(pool string) (int, error) {
	return syscall.Open(fifo(pool), syscall.O_RDWR|syscall.O_NONBLOCK, 0)
}

// drain takes up to limit free tokens and says how many it took.
func drain(fd, limit int) int {
	buf := make([]byte, 256)
	n := 0
	for n < limit {
		want := min(limit-n, len(buf))
		got, err := syscall.Read(fd, buf[:want])
		if errors.Is(err, syscall.EINTR) {
			continue
		}
		if err != nil || got <= 0 {
			break
		}
		n += got
	}
	return n
}

func put(fd, n int) {
	if n > 0 {
		syscall.Write(fd, bytes.Repeat([]byte{'+'}, n))
	}
}

func compiling() bool {
	return exec.Command("pgrep", "-x", "rustc|cargo|cargo-nextest").Run() == nil
}

func run() error {
	if err := os.MkdirAll(dir(), 0o755); err != nil {
		return err
	}
	fds := map[string]int{}
	for _, p := range []string{"lane", "batch"} {
		os.Remove(fifo(p))
		if err := syscall.Mkfifo(fifo(p), 0o600); err != nil {
			return fmt.Errorf("mkfifo %s: %w", fifo(p), err)
		}
		fd, err := open(p)
		if err != nil {
			return fmt.Errorf("open %s: %w", fifo(p), err)
		}
		fds[p] = fd
	}
	if err := os.WriteFile(filepath.Join(dir(), "pid"), []byte(strconv.Itoa(os.Getpid())), 0o644); err != nil {
		return err
	}
	lane, batch := fds["lane"], fds["batch"]
	laneSize, batchMin, batchMax := sizes()
	put(lane, laneSize)
	put(batch, batchMax)
	batchTotal := batchMax
	for {
		time.Sleep(tick)
		if !compiling() {
			// Idle: reset both pools, which also returns leaked tokens.
			drain(lane, 1<<16)
			drain(batch, 1<<16)
			put(lane, laneSize)
			put(batch, batchMax)
			batchTotal = batchMax
			continue
		}
		free := drain(lane, laneSize+64)
		put(lane, free)
		want := batchMin
		if free >= laneSize {
			want = batchMax
		}
		if want > batchTotal {
			put(batch, want-batchTotal)
			batchTotal = want
		} else if want < batchTotal {
			// Shrink by the free tokens only; the ones in use come back
			// and a later tick takes them.
			batchTotal -= drain(batch, batchTotal-want)
		}
	}
}

func status() error {
	if !alive() {
		return errors.New("not running (cargo uses its own -j)")
	}
	for _, p := range []string{"lane", "batch"} {
		fd, err := open(p)
		if err != nil {
			return err
		}
		n := drain(fd, 1<<16)
		put(fd, n)
		syscall.Close(fd)
		fmt.Printf("%s: %d free\n", p, n)
	}
	l, lo, hi := sizes()
	fmt.Printf("sizes: lane %d, batch %d..%d\n", l, lo, hi)
	return nil
}

func install() error {
	bin := filepath.Join(cacheDir(), "bin")
	if err := os.MkdirAll(bin, 0o755); err != nil {
		return err
	}
	if err := os.MkdirAll(dir(), 0o755); err != nil {
		return err
	}
	exe := filepath.Join(bin, "h2-jobpool")
	self, err := os.Executable()
	if err != nil {
		return err
	}
	b, err := os.ReadFile(self)
	if err != nil {
		return err
	}
	if err := os.WriteFile(exe+".new", b, 0o755); err != nil {
		return err
	}
	if err := os.Rename(exe+".new", exe); err != nil {
		return err
	}
	home, _ := os.UserHomeDir()
	plist := filepath.Join(home, "Library", "LaunchAgents", label+".plist")
	body := fmt.Sprintf(`<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Label</key><string>%s</string>
  <key>ProgramArguments</key><array><string>%s</string><string>run</string></array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
  <key>StandardErrorPath</key><string>%s</string>
</dict></plist>
`, label, exe, filepath.Join(dir(), "daemon.log"))
	if err := os.WriteFile(plist, []byte(body), 0o644); err != nil {
		return err
	}
	domain := fmt.Sprintf("gui/%d", os.Getuid())
	exec.Command("launchctl", "bootout", domain+"/"+label).Run()
	if out, err := exec.Command("launchctl", "bootstrap", domain, plist).CombinedOutput(); err != nil {
		return fmt.Errorf("launchctl bootstrap: %v: %s", err, out)
	}
	for range 20 {
		if alive() {
			return status()
		}
		time.Sleep(250 * time.Millisecond)
	}
	return fmt.Errorf("launchd started it but it is not up; see %s", filepath.Join(dir(), "daemon.log"))
}

type event struct {
	AgentID   string         `json:"agent_id"`
	AgentType string         `json:"agent_type"`
	Cwd       string         `json:"cwd"`
	ToolInput map[string]any `json:"tool_input"`
}

// pool is the pool an agent's cargo draws from: lane for a subagent or a
// lane worktree, batch for the coordinator.
func pool(e event) string {
	if e.AgentID != "" || e.AgentType != "" {
		return "lane"
	}
	if _, rest, ok := strings.Cut(e.Cwd, "/.claude/worktrees/"); ok {
		name, _, _ := strings.Cut(rest, "/")
		if !coordinatorWorktrees[name] {
			return "lane"
		}
	}
	return "batch"
}

func hook(in io.Reader, out io.Writer) error {
	var e event
	if err := json.NewDecoder(in).Decode(&e); err != nil || e.ToolInput == nil {
		return nil
	}
	command, _ := e.ToolInput["command"].(string)
	pooled, ok := withPool(command, env(pool(e)))
	if !ok {
		return nil
	}
	updated := map[string]any{}
	for k, v := range e.ToolInput {
		updated[k] = v
	}
	updated["command"] = rtkRewrite(pooled)
	return json.NewEncoder(out).Encode(map[string]any{
		"hookSpecificOutput": map[string]any{"hookEventName": "PreToolUse", "updatedInput": updated},
	})
}

// withPool puts CARGO_MAKEFLAGS=<flags> before each simple command that
// runs cargo or h2 (before its own assignments and any rtk). Quoted text and
// heredoc commands are left alone: a cargo there is text, not a command.
func withPool(command, flags string) (string, bool) {
	if flags == "" || strings.Contains(command, "CARGO_MAKEFLAGS") || strings.Contains(command, "<<") {
		return "", false
	}
	starts := []int{0}
	var quote byte
	for i := 0; i < len(command); i++ {
		b := command[i]
		switch {
		case quote != 0 && b == quote:
			quote = 0
		case quote == '"' && b == '\\':
			i++
		case quote != 0:
		case b == '\'' || b == '"':
			quote = b
		case b == '\\':
			i++
		case b == ';' || b == '&' || b == '|' || b == '(' || b == '\n':
			starts = append(starts, i+1)
		}
	}
	var sb strings.Builder
	last, changed := 0, false
	for _, s := range starts {
		if s < last || s > len(command) {
			continue
		}
		at := s + len(command[s:]) - len(strings.TrimLeft(command[s:], " \t"))
		if runsBuild(command[at:]) {
			sb.WriteString(command[last:at])
			sb.WriteString("CARGO_MAKEFLAGS=" + flags + " ")
			last, changed = at, true
			if word, ok := compiles(command[at:]); ok {
				sb.WriteString(command[last : at+word])
				sb.WriteString("nice -n 10 ")
				if rtkFilters(command[at+word:]) {
					sb.WriteString("rtk ")
				}
				last = at + word
			}
		}
	}
	sb.WriteString(command[last:])
	return sb.String(), changed
}

// rtkFilters says whether a cargo command (from its first word) is one rtk
// condenses: rtk's own hook would rewrite it to `rtk cargo ...`. rtk's
// config excludes cargo from its hook ([hooks] exclude_commands = ["^cargo"]
// in ~/Library/Application Support/rtk/config.toml), since two hooks that
// both rewrite a command race and rtk's rewrite dropped the pool; this hook
// adds the rtk itself.
func rtkFilters(cmd string) bool {
	words := strings.Fields(cmd)
	if len(words) < 2 || words[0] != "cargo" {
		return false
	}
	switch words[1] {
	case "build", "check", "test", "clippy", "fmt":
		return true
	}
	return false
}

// rtkRewrite is rtk's rewrite of the rest of a pooled command (git, ls and
// the like beside the cargo), so this hook's rewrite is the whole one; the
// command as it is when rtk is missing or rewrites nothing.
func rtkRewrite(command string) string {
	// rtk exits non-zero (3) on some rewrites it prints: the output decides.
	out, _ := exec.Command("rtk", "rewrite", command).Output()
	if r := strings.TrimSpace(string(out)); r != "" {
		return r
	}
	return command
}

// runsBuild says whether a simple command (assignments, then an optional
// `rtk` or `rtk proxy`) runs cargo or h2, whose image build workers
// (emit::budget) draw from the same pool.
func runsBuild(cmd string) bool {
	words := strings.Fields(cmd)
	i := 0
	for i < len(words) && isAssignment(words[i]) {
		i++
	}
	if i < len(words) && words[i] == "rtk" {
		i++
		if i < len(words) && words[i] == "proxy" {
			i++
		}
	}
	return i < len(words) && (words[i] == "cargo" || words[i] == "h2")
}

// compiles gives the offset of a simple command's first word after its
// assignments when the command compiles (cargo, but not `cargo h2` or
// `cargo run`, which start the game; `h2 build`, `h2 emit`). Compiles run
// under nice, so the user's apps and a running game keep their cores while
// the pool's tokens fill the rest.
func compiles(cmd string) (int, bool) {
	at := 0
	var words []string
	rest := cmd
	for {
		trimmed := strings.TrimLeft(rest, " \t")
		at += len(rest) - len(trimmed)
		end := strings.IndexAny(trimmed, " \t")
		if end < 0 {
			end = len(trimmed)
		}
		w := trimmed[:end]
		if w == "" || !isAssignment(w) {
			words = strings.Fields(trimmed)
			break
		}
		at += end
		rest = trimmed[end:]
	}
	i := 0
	if i < len(words) && words[i] == "rtk" {
		i++
		if i < len(words) && words[i] == "proxy" {
			i++
		}
	}
	if i+1 >= len(words) {
		return 0, false
	}
	switch words[i] {
	case "cargo":
		return at, words[i+1] != "h2" && words[i+1] != "run"
	case "h2":
		return at, words[i+1] == "build" || words[i+1] == "emit"
	}
	return 0, false
}

func isAssignment(w string) bool {
	k, _, ok := strings.Cut(w, "=")
	if !ok || k == "" {
		return false
	}
	for _, c := range k {
		if !(c == '_' || c >= 'a' && c <= 'z' || c >= 'A' && c <= 'Z' || c >= '0' && c <= '9') {
			return false
		}
	}
	return true
}
