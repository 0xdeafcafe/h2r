package main

import (
	"bytes"
	"encoding/json"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"slices"
	"strings"
	"syscall"
	"testing"
	"time"
)

func TestHookOnlyWrapsDirectBuilds(t *testing.T) {
	for in, want := range map[string]string{
		"cargo check -p a":                                          "pool exec rtk cargo check -p a",
		"cd x && cargo check -p a 2>&1 | tail -5":                   "cd x && pool exec rtk cargo check -p a 2>&1 | tail -5",
		"cargo xtask test -p a -E 'x'":                              "pool exec cargo xtask test -p a -E 'x'",
		"H2_OPT=2 h2 build --out d":                                 "H2_OPT=2 pool exec h2 build --out d",
		"H2_TIER=fast rtk proxy cargo xtask test -p a; cargo check": "H2_TIER=fast pool exec rtk proxy cargo xtask test -p a; pool exec rtk cargo check",
	} {
		got, ok := withPool(in, "pool exec")
		if !ok || got != want {
			t.Errorf("%s -> %s, want %s", in, got, want)
		}
	}
	for _, in := range []string{"scripts/agent-build cargo check", "cargo h2 play x", "cargo run --bin h2", "h2 play x", "H2_AGENT=s h2 agent x", "git commit -m 'run; cargo check'", `echo "a && cargo b"`, "cat > f <<EOF\ncargo check\nEOF", "ls cargo", "h2x build", "CARGO_MAKEFLAGS=x cargo check"} {
		if got, ok := withPool(in, "pool exec"); ok {
			t.Errorf("%q changed to %q", in, got)
		}
	}
}

func TestOfflineHookAndHeartbeat(t *testing.T) {
	t.Setenv("H2_CACHE_DIR", t.TempDir())
	in := `{"tool_input":{"command":"cargo check","timeout":5}}`
	var out bytes.Buffer
	if err := hook(strings.NewReader(in), &out); err != nil || out.Len() != 0 {
		t.Fatal(err, out.String())
	}
	if err := os.MkdirAll(dir(), 0700); err != nil {
		t.Fatal(err)
	}
	path := filepath.Join(dir(), "adaptive.json")
	if err := writeFile(path, []byte(`{"Queue":"/private/q","Budget":3}`)); err != nil {
		t.Fatal(err)
	}
	if err := hook(strings.NewReader(in), &out); err != nil || !strings.Contains(out.String(), `"timeout":5`) {
		t.Fatal(err, out.String())
	}
	past := time.Now().Add(-time.Minute)
	if err := os.Chtimes(path, past, past); err != nil {
		t.Fatal(err)
	}
	if _, err := readStatus(); err == nil {
		t.Fatal("stale daemon")
	}
}

func TestGameDetection(t *testing.T) {
	for _, line := range []string{"target/debug/h2 play disc", "/opt/bin/h2 run --foo", "h2 serve", "./h2 sim x", "h2-play play x", "/Users/a/Library/Application Support/h2recomp/ick-app/h2 play /d/halo2.iso"} {
		if !game.MatchString(line) {
			t.Error(line)
		}
	}
	for _, line := range []string{"h2 build", "h2 agent session.when", "/bin/sh -c /tmp/h2 play x", "cargo run --bin h2 play", "./h2studio", "./h2 replay", "ps -A -o args=", "/Users/a/Library/Application Support/h2recomp/ick-app/h2studio --disc x"} {
		if game.MatchString(line) {
			t.Error(line)
		}
	}
	if budget(10, false) != 8 || budget(10, true) != 3 || budget(1, true) != 1 || budget(32, false) != 8 {
		t.Fatal("headroom")
	}
	if share(10, load{outside: 2}) != 6 || share(10, load{outside: 9}) != 4 || share(10, load{playing: true, outside: 9}) != 1 {
		t.Fatal("share beside other builds")
	}
}

func TestExternalLoad(t *testing.T) {
	got := measure(`10 1 /bin/sh scripts/cargo-after
 11 10 cargo build
 12 11 /opt/bin/rustc --crate-name foo
 13 1 ./replay x
 14 1 /usr/bin/clang a.c
 15 1 target/debug/h2 play disc
 16 1 /bin/sh -c ./replay`, map[int]bool{10: true})
	if !got.playing || got.outside != 2 {
		t.Fatal(got)
	}
	// A boot check inside the queue does not hold the budget down.
	got = measure(`10 1 /bin/sh scripts/ci/xbe-boot.sh
 11 10 target/debug/h2 run disc
 12 11 /usr/bin/clang a.c`, map[int]bool{10: true})
	if got.playing || got.outside != 0 {
		t.Fatal(got)
	}
}

func TestLimitsAndNestedCargo(t *testing.T) {
	for _, flag := range []string{"-j 2", "-j2", "-j=2", "--jobs=2", "--jobs 2"} {
		if requested(strings.Fields("launcher scripts cargo build "+flag), 8) != 2 {
			t.Error(flag)
		}
	}
	if requested([]string{"cargo", "xtask", "test", "-E", "-j1", "--", "-j1"}, 4) != 4 {
		t.Fatal("filter or trailing arguments")
	}
	if !inPool("-j --jobserver-fds=fifo:/q/job-1/tokens --jobserver-auth=fifo:/q/job-1/tokens", "/q") || inPool("--jobserver-auth=3,4", "/q") {
		t.Fatal("inherited jobserver")
	}
}

func fakeJob(t *testing.T, start int64, session string, limit int) *job {
	t.Helper()
	path := t.TempDir()
	pipe := filepath.Join(path, "tokens")
	if err := syscall.Mkfifo(pipe, 0600); err != nil {
		t.Fatal(err)
	}
	fd, err := syscall.Open(pipe, syscall.O_RDWR|syscall.O_NONBLOCK, 0)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { syscall.Close(fd) })
	return &job{request: request{Limit: limit, Session: session, Start: start}, path: path, fd: fd}
}

func check(t *testing.T, capacity int, jobs []*job, want ...int) {
	t.Helper()
	if err := balance(slices.Clone(jobs), capacity); err != nil {
		t.Fatal(err)
	}
	for i, j := range jobs {
		if j.issued != want[i] {
			t.Errorf("worker %d got %d want %d", i, j.issued, want[i])
		}
	}
}

func TestGameStartsDuringBuild(t *testing.T) {
	a := fakeJob(t, 1, "a", 8)
	b := fakeJob(t, 2, "b", 8)
	c := fakeJob(t, 3, "c", 1)
	check(t, 8, []*job{a}, 8)
	// The compiler is still holding five of seven tokens when play starts.
	held := make([]byte, 5)
	if n, err := syscall.Read(a.fd, held); err != nil || n != 5 {
		t.Fatal(n, err)
	}
	jobs := []*job{a, b, c}
	check(t, 3, jobs, 6, 0, 0)
	if _, err := syscall.Write(a.fd, held); err != nil {
		t.Fatal(err)
	}
	check(t, 3, jobs, 1, 1, 1)
	check(t, 8, jobs, 4, 3, 1)
	check(t, 8, []*job{b, c}, 7, 1)
}

func TestFirstWorkersCountAndSessionsTakeTurns(t *testing.T) {
	a := fakeJob(t, 1, "a", 8)
	replay := fakeJob(t, 2, "a", 1)
	b := fakeJob(t, 3, "b", 8)
	check(t, 2, []*job{replay, b, a}, 0, 1, 1)
	check(t, 3, []*job{replay, b, a}, 1, 1, 1)
	check(t, 1, []*job{replay, b, a}, 1, 1, 1)
	check(t, 8, []*job{replay, b, a}, 1, 3, 4)
}

func TestDeadClientReturnsAllSeats(t *testing.T) {
	cmd := exec.Command("cat")
	stdin, err := cmd.StdinPipe()
	if err != nil {
		t.Fatal(err)
	}
	if err := cmd.Start(); err != nil {
		t.Fatal(err)
	}
	defer stdin.Close()
	s := service{queue: t.TempDir(), jobs: map[string]*job{}}
	path := filepath.Join(s.queue, fmt.Sprintf("job-%d-test", cmd.Process.Pid))
	if err := os.Mkdir(path, 0700); err != nil {
		t.Fatal(err)
	}
	if err := syscall.Mkfifo(filepath.Join(path, "tokens"), 0600); err != nil {
		t.Fatal(err)
	}
	b, _ := json.Marshal(request{Limit: 8})
	if err := writeFile(filepath.Join(path, "request"), b); err != nil {
		t.Fatal(err)
	}
	if err := s.scan(); err != nil {
		t.Fatal(err)
	}
	if state, err := s.update(load{}); err != nil || state.Running != 1 {
		t.Fatal(state, err)
	}
	if err := cmd.Process.Kill(); err != nil {
		t.Fatal(err)
	}
	cmd.Wait()
	if err := s.scan(); err != nil || len(s.jobs) != 0 {
		t.Fatal("leaked seat", err)
	}
	if _, err := os.Stat(path); !os.IsNotExist(err) {
		t.Fatal("stale FIFO", err)
	}
}

func TestAQueuedCommandOutlastsALateHeartbeat(t *testing.T) {
	t.Setenv("H2_CACHE_DIR", t.TempDir())
	if err := os.MkdirAll(dir(), 0700); err != nil {
		t.Fatal(err)
	}
	s := snapshot{Queue: t.TempDir()}
	b, _ := json.Marshal(s)
	status := filepath.Join(dir(), "adaptive.json")
	late := time.Now().Add(-time.Minute)
	if err := writeFile(status, b); err != nil {
		t.Fatal(err)
	}
	if err := os.Chtimes(status, late, late); err != nil {
		t.Fatal(err)
	}
	go func() {
		time.Sleep(400 * time.Millisecond)
		jobs, _ := filepath.Glob(filepath.Join(s.Queue, "job-*"))
		for _, j := range jobs {
			writeFile(filepath.Join(j, "grant"), []byte("1"))
		}
	}()
	if _, err := register(s, 1); err != nil {
		t.Fatal("dropped on a late heartbeat:", err)
	}
	defer func(d time.Duration) { patience = d }(patience)
	patience = 200 * time.Millisecond
	if _, err := register(s, 1); err == nil {
		t.Fatal("waited for a dead service")
	}
}
