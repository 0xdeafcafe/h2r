// h2-jobpool shares one adaptive jobserver budget across agent commands.
// The launchd service alone needs process visibility. Clients register by
// creating a private directory in the shared Git directory, which is writable
// even in worktree sandboxes with separate TMPDIRs and no local sockets.
package main

import (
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

const label = "red.forbes.h2recomp.jobpool"

func cacheDir() string {
	if d := os.Getenv("H2_CACHE_DIR"); d != "" {
		return d
	}
	home, _ := os.UserHomeDir()
	return filepath.Join(home, "Library", "Caches", "h2recomp")
}

func dir() string { return filepath.Join(cacheDir(), "jobpool") }

func main() {
	var err error
	args := os.Args[1:]
	if len(args) == 0 {
		args = []string{"help"}
	}
	switch args[0] {
	case "run":
		err = run()
	case "status":
		err = status()
	case "install":
		err = install()
	case "hook":
		err = hook(os.Stdin, os.Stdout)
	case "exec", "worker":
		err = launch(args[1:], args[0] == "worker")
	default:
		fmt.Println("h2-jobpool run|status|install|hook|exec COMMAND...|worker COMMAND...")
	}
	if err != nil {
		fmt.Fprintln(os.Stderr, "h2-jobpool:", err)
		os.Exit(1)
	}
}

func writeFile(path string, data []byte) error {
	if err := os.WriteFile(path+".new", data, 0600); err != nil {
		return err
	}
	return os.Rename(path+".new", path)
}

// The service publishes a heartbeat outside the queue so sandboxed clients
// can distinguish a dead daemon from a full pool without signalling its PID.
type snapshot struct {
	Queue                                        string
	Budget, Allocated, Running, Waiting, Outside int
	Playing                                      bool
}

func readStatus() (snapshot, error) {
	var s snapshot
	name := filepath.Join(dir(), "adaptive.json")
	st, err := os.Stat(name)
	if err != nil || time.Since(st.ModTime()) > 6*time.Second {
		return s, errors.New("adaptive service unavailable")
	}
	b, err := os.ReadFile(name)
	if err != nil {
		return s, err
	}
	err = json.Unmarshal(b, &s)
	return s, err
}

func status() error {
	s, err := readStatus()
	if err != nil {
		return err
	}
	fmt.Printf("agent-build: %d/%d workers allocated, %d commands running, %d waiting, game active: %t, %d external workers\n", s.Allocated, s.Budget, s.Running, s.Waiting, s.Playing, s.Outside)
	return nil
}

// How long a queued command outlasts a missing or late heartbeat. The service
// writes one every 2 seconds, but `ps` and the disk can hold a tick up for much
// longer while builds fill the machine, and launchd restarts a dead service.
var patience = time.Minute

// Register before exec. The PID survives taskpolicy, cargo-after and Cargo,
// so a signal or a failed exec releases the whole reservation on the next tick.
func register(s snapshot, limit int) (string, error) {
	path, err := os.MkdirTemp(s.Queue, fmt.Sprintf("job-%d-", os.Getpid()))
	if err != nil {
		return "", err
	}
	fifo := filepath.Join(path, "tokens")
	if err := syscall.Mkfifo(fifo, 0600); err != nil {
		return "", err
	}
	req := request{Limit: limit, Session: os.Getenv("RUSH_SESSION"), Start: time.Now().UnixNano()}
	b, _ := json.Marshal(req)
	if err := writeFile(filepath.Join(path, "request"), b); err != nil {
		return "", err
	}
	ticker := time.NewTicker(100 * time.Millisecond)
	defer ticker.Stop()
	seen := time.Now()
	for {
		<-ticker.C
		if _, err := os.Stat(filepath.Join(path, "grant")); err == nil {
			return fifo, nil
		}
		if current, err := readStatus(); err == nil {
			if current.Queue != s.Queue {
				return "", errors.New("the queue moved while waiting")
			}
			seen = time.Now()
		} else if time.Since(seen) > patience {
			return "", errors.New("service stopped while waiting")
		}
		if _, err := os.Stat(path); err != nil {
			return "", err
		}
	}
}

// Cargo ignores explicit -j with an external jobserver. Cap the request
// itself, including when a launcher or rtk sits before Cargo.
func requested(args []string, limit int) int {
	for i := 0; i < len(args); i++ {
		arg := args[i]
		switch {
		case arg == "--":
			return limit
		case arg == "-E" || arg == "--filterset" || arg == "--filter":
			i++
			continue
		case arg == "-j" || arg == "--jobs":
			i++
			if i >= len(args) {
				return limit
			}
			arg = args[i]
		case strings.HasPrefix(arg, "--jobs="):
			arg = arg[len("--jobs="):]
		case strings.HasPrefix(arg, "-j"):
			arg = strings.TrimPrefix(arg[2:], "=")
		default:
			continue
		}
		if n, _ := strconv.Atoi(arg); n > 0 {
			limit = min(n, limit)
		}
	}
	return limit
}

func inPool(flags, queue string) bool {
	for _, arg := range strings.Fields(flags) {
		if strings.HasPrefix(arg, "--jobserver-auth=fifo:"+queue+"/job-") {
			return true
		}
	}
	return false
}

func launch(args []string, worker bool) error {
	if len(args) == 0 {
		return errors.New("missing command")
	}
	program, err := exec.LookPath(args[0])
	if err != nil {
		return err
	}
	s, err := readStatus()
	limit := requested(args, budget(runtime.NumCPU(), false))
	if n, _ := strconv.Atoi(os.Getenv("CARGO_BUILD_JOBS")); n > 0 {
		limit = min(n, limit)
	}
	if worker {
		limit = 1
	}
	// Nested launchers use the parent's implicit seat and FIFO.
	inherited := err == nil && inPool(os.Getenv("CARGO_MAKEFLAGS"), s.Queue)
	if !inherited && err == nil {
		var fifo string
		fifo, err = register(s, limit)
		if err == nil {
			os.Setenv("CARGO_MAKEFLAGS", "--jobserver-auth=fifo:"+fifo)
		}
	}
	if err != nil {
		if s.Queue != "" {
			return fmt.Errorf("join shared budget: %w", err)
		}
		fmt.Fprintln(os.Stderr, "agent-build:", err, "using one worker")
		limit = 1
	}
	os.Setenv("CARGO_BUILD_JOBS", strconv.Itoa(limit))
	// Test processes don't take jobserver tokens. Use the implicit worker
	// for the test phase, and allow the compile phase to borrow spare tokens.
	for _, k := range []string{"RUST_TEST_THREADS", "NEXTEST_TEST_THREADS"} {
		os.Setenv(k, "1")
	}
	if worker {
		os.Setenv("RAYON_NUM_THREADS", "1")
	}
	// A build the owner is waiting on keeps its place in the queue and runs at
	// normal priority: at utility QoS any other build on the Mac starves it.
	if !inherited && os.Getenv("H2_BUILD_PRIORITY") != "normal" {
		// Sandboxes may deny setpriority even for our own PID. The macOS QoS
		// ceiling applies to descendants too, including the compiler behind kache.
		if err := syscall.Setpriority(syscall.PRIO_PROCESS, 0, 10); err != nil && runtime.GOOS != "darwin" {
			fmt.Fprintln(os.Stderr, "agent-build: priority:", err)
		}
		if runtime.GOOS == "darwin" {
			return syscall.Exec("/usr/sbin/taskpolicy", append([]string{"taskpolicy", "-c", "utility", program}, args[1:]...), os.Environ())
		}
	}
	return syscall.Exec(program, args, os.Environ())
}

func install() error {
	common, err := exec.Command("git", "rev-parse", "--path-format=absolute", "--git-common-dir").Output()
	if err != nil {
		return fmt.Errorf("install from the h2recomp checkout: %w", err)
	}
	queue := filepath.Join(strings.TrimSpace(string(common)), "h2-jobpool")
	if strings.ContainsAny(queue, " \t\n") {
		return errors.New("jobserver path cannot contain whitespace")
	}
	if err := os.MkdirAll(queue, 0700); err != nil {
		return err
	}

	bin := filepath.Join(cacheDir(), "bin")
	if err := os.MkdirAll(bin, 0o755); err != nil {
		return err
	}
	if err := os.MkdirAll(dir(), 0o755); err != nil {
		return err
	}
	if err := writeFile(filepath.Join(dir(), "queue"), []byte(queue)); err != nil {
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
	os.Remove(filepath.Join(dir(), "adaptive.json"))
	// bootout returns before the old service is gone, and bootstrap fails until
	// it is.
	for try := 0; ; try++ {
		out, err := exec.Command("launchctl", "bootstrap", domain, plist).CombinedOutput()
		if err == nil {
			break
		}
		if try == 20 {
			return fmt.Errorf("launchctl bootstrap: %v: %s", err, out)
		}
		time.Sleep(250 * time.Millisecond)
	}
	for range 20 {
		if _, err := readStatus(); err == nil {
			return status()
		}
		time.Sleep(250 * time.Millisecond)
	}
	return fmt.Errorf("launchd started it but it is not up; see %s", filepath.Join(dir(), "daemon.log"))
}

type event struct {
	ToolInput map[string]any `json:"tool_input"`
}

func hook(in io.Reader, out io.Writer) error {
	var e event
	if err := json.NewDecoder(in).Decode(&e); err != nil || e.ToolInput == nil {
		return nil
	}
	command, _ := e.ToolInput["command"].(string)
	if _, err := readStatus(); err != nil {
		return nil
	}
	exe, err := os.Executable()
	if err != nil {
		return err
	}
	pooled, ok := withPool(command, "'"+strings.ReplaceAll(exe, "'", "'\\''")+"' exec")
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

// Wrap only direct build commands. Leave play, run and the agent launcher alone.
func withPool(command, prefix string) (string, bool) {
	if prefix == "" || strings.Contains(command, "CARGO_MAKEFLAGS") || strings.Contains(command, "<<") {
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
		if word, ok := compiles(command[at:]); ok {
			sb.WriteString(command[last : at+word])
			sb.WriteString(prefix + " ")
			if rtkFilters(command[at+word:]) {
				sb.WriteString("rtk ")
			}
			last = at + word
			changed = true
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

// compiles returns the offset after leading assignments.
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
		switch words[i+1] {
		case "check", "test", "build", "xtask", "clippy", "rustc", "nextest":
			return at, true
		}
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
