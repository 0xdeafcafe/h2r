package main

import (
	"bytes"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"runtime"
	"slices"
	"strconv"
	"strings"
	"syscall"
	"time"
)

func budget(cores int, playing bool) int {
	n := min(8, max(1, cores-2))
	if playing {
		return min(n, 3)
	}
	return n
}

// share is what is left of the budget beside `outside` workers the queue does
// not run. Those builds never yield to the queue, so with nobody playing it
// keeps half: giving way entirely left every queued build one worker.
func share(cores int, l load) int {
	n := budget(cores, l.playing)
	if l.playing {
		return max(1, n-l.outside)
	}
	return max(1, n/2, n-l.outside)
}

// Match the executable and verb, never a shell or agent mentioning a command.
// A game Studio starts lives in "Application Support", so its path has a space.
// A missing process list gets the play budget.
var game = regexp.MustCompile(`^(?:\S+/|/[^\n]*/Application Support/h2recomp/\S*)?(?:h2|h2-play)\s+(?:play|run|serve|sim)(?:\s|$)|^/[^\n]*\.app/Contents/MacOS/h2(?:\s+-psn_\S+)?$`)

type load struct {
	playing bool
	outside int
}

// Older worktrees and the owner's builds can have independent workers.
// Leave them untouched and subtract them from our available capacity.
// Exclude descendants of registered launchers so we never count them twice.
// A game one of them started is a check, not somebody playing.
func measure(list string, roots map[int]bool) load {
	var result load
	parents := map[int]int{}
	var workers, games []int
	for _, line := range strings.Split(list, "\n") {
		cols := strings.Fields(line)
		if len(cols) < 3 {
			continue
		}
		pid, _ := strconv.Atoi(cols[0])
		parents[pid], _ = strconv.Atoi(cols[1])
		switch filepath.Base(cols[2]) {
		case "rustc", "clang", "clang++", "ld", "ld64.lld", "rust-lld", "replay":
			workers = append(workers, pid)
		}
		if strings.Contains(line, "h2") && game.MatchString(line[strings.Index(line, cols[2]):]) {
			games = append(games, pid)
		}
	}
	registered := func(pid int) bool {
		for n := 0; n < len(parents) && pid > 1 && !roots[pid]; n++ {
			pid = parents[pid]
		}
		return roots[pid]
	}
	for _, pid := range workers {
		if !registered(pid) {
			result.outside++
		}
	}
	for _, pid := range games {
		if !registered(pid) {
			result.playing = true
		}
	}
	return result
}

func (s *service) measure() load {
	// macOS can leave ps in an uninterruptible wait, where a kill does not
	// reach it. Its goroutine is left behind and the service goes on.
	type answer struct {
		out []byte
		err error
	}
	listed := make(chan answer, 1)
	go func() {
		out, err := exec.Command("ps", "-A", "-o", "pid=,ppid=,args=").Output()
		listed <- answer{out, err}
	}()
	var out []byte
	select {
	case a := <-listed:
		if a.err != nil {
			return load{playing: true}
		}
		out = a.out
	case <-time.After(5 * time.Second):
		return load{playing: true}
	}
	roots := map[int]bool{}
	for _, j := range s.jobs {
		roots[j.pid] = true
	}
	return measure(string(out), roots)
}

type request struct {
	Start   int64
	Session string
	Limit   int
}
type job struct {
	request
	path string
	pid  int
	fd   int
	// issued includes the implicit worker. Zero means still waiting.
	issued int
}

func (j *job) resize(want int) error {
	if j.issued == want {
		return nil
	}
	if want < j.issued {
		// Retire only returned tokens. Busy workers finish normally. Never take
		// a running command's implicit worker, even when the game starts.
		n, err := syscall.Read(j.fd, make([]byte, j.issued-max(1, want)))
		if errors.Is(err, syscall.EAGAIN) || errors.Is(err, syscall.EINTR) {
			return nil
		}
		if err != nil {
			return err
		}
		j.issued -= n
	} else {
		extra := want - max(1, j.issued)
		if extra > 0 {
			if _, err := syscall.Write(j.fd, bytes.Repeat([]byte{'+'}, extra)); err != nil {
				return err
			}
		}
		j.issued = want
	}
	return writeFile(filepath.Join(j.path, "grant"), []byte(strconv.Itoa(j.issued)))
}

// Within a session admit older commands first. Interleave sessions so a
// series of one-worker replays can't take every newly freed slot.
func order(jobs []*job) {
	slices.SortFunc(jobs, func(a, b *job) int { return strings.Compare(a.path, b.path) })
	slices.SortStableFunc(jobs, func(a, b *job) int {
		if a.Start < b.Start {
			return -1
		}
		if a.Start > b.Start {
			return 1
		}
		return 0
	})
	rank := map[*job]int{}
	count := map[string]int{}
	for _, j := range jobs {
		if j.Session != "" {
			rank[j] = count[j.Session]
			count[j.Session]++
		}
	}
	slices.SortStableFunc(jobs, func(a, b *job) int { return rank[a] - rank[b] })
}

func balance(jobs []*job, capacity int) error {
	order(jobs)
	targets := make([]int, len(jobs))
	left := capacity
	for i, j := range jobs {
		if j.issued > 0 {
			targets[i] = 1
			left--
		}
	}
	// Give everyone a first seat before splitting the spare capacity.
	for round := 1; round <= capacity && left > 0; round++ {
		for i, j := range jobs {
			if left > 0 && targets[i] < round && j.Limit >= round {
				targets[i]++
				left--
			}
		}
	}
	free := capacity
	for i, j := range jobs {
		if j.issued > targets[i] {
			if err := j.resize(targets[i]); err != nil {
				return err
			}
		}
		free -= j.issued
	}
	for round := 1; round <= capacity && free > 0; round++ {
		for i, j := range jobs {
			if free > 0 && j.issued < round && j.issued < targets[i] {
				if err := j.resize(j.issued + 1); err != nil {
					return err
				}
				free--
			}
		}
	}
	return nil
}

type service struct {
	queue string
	jobs  map[string]*job
}

func (s *service) scan() error {
	entries, err := os.ReadDir(s.queue)
	if err != nil {
		return err
	}
	for _, entry := range entries {
		if !entry.IsDir() || !strings.HasPrefix(entry.Name(), "job-") {
			continue
		}
		name := entry.Name()
		pidText, _, ok := strings.Cut(name[4:], "-")
		pid, err := strconv.Atoi(pidText)
		if !ok || err != nil || pid <= 1 {
			continue
		}
		path := filepath.Join(s.queue, name)
		if errors.Is(syscall.Kill(pid, 0), syscall.ESRCH) {
			if j := s.jobs[path]; j != nil {
				syscall.Close(j.fd)
				delete(s.jobs, path)
			}
			for _, file := range []string{"grant", "grant.new", "tokens", "request", "request.new"} {
				os.Remove(filepath.Join(path, file))
			}
			os.Remove(path)
			continue
		}
		if s.jobs[path] != nil {
			continue
		}
		data, err := os.ReadFile(filepath.Join(path, "request"))
		if err != nil {
			continue
		}
		j := &job{path: path, pid: pid}
		if json.Unmarshal(data, &j.request) != nil || j.Limit <= 0 {
			continue
		}
		pipe := filepath.Join(path, "tokens")
		st, err := os.Lstat(pipe)
		if err != nil || st.Mode()&os.ModeNamedPipe == 0 {
			continue
		}
		fd, err := syscall.Open(pipe, syscall.O_RDWR|syscall.O_NONBLOCK|syscall.O_NOFOLLOW|syscall.O_CLOEXEC, 0)
		if err != nil {
			return err
		}
		j.fd = fd
		// Preserve outstanding reservations across service restarts.
		if b, err := os.ReadFile(filepath.Join(path, "grant")); err == nil {
			n, _ := strconv.Atoi(string(b))
			j.issued = min(8, max(1, n))
		}
		s.jobs[path] = j
	}
	return nil
}

func (s *service) update(current load) (snapshot, error) {
	state := snapshot{Queue: s.queue, Budget: share(runtime.NumCPU(), current), Playing: current.playing, Outside: current.outside}
	jobs := make([]*job, 0, len(s.jobs))
	for _, j := range s.jobs {
		jobs = append(jobs, j)
	}
	if err := balance(jobs, state.Budget); err != nil {
		return state, err
	}
	for _, j := range jobs {
		state.Allocated += j.issued
		if j.issued > 0 {
			state.Running++
		} else {
			state.Waiting++
		}
	}
	return state, nil
}

func run() error {
	b, err := os.ReadFile(filepath.Join(dir(), "queue"))
	if err != nil {
		return err
	}
	s := service{queue: string(b), jobs: map[string]*job{}}
	ticker := time.NewTicker(250 * time.Millisecond)
	defer ticker.Stop()
	var last snapshot
	var current load
	var observed, reported time.Time
	for {
		if err := s.scan(); err != nil {
			return err
		}
		if time.Since(observed) >= 5*time.Second || len(s.jobs) > 0 && (last.Running == 0 || time.Since(observed) >= time.Second) {
			current = s.measure()
			observed = time.Now()
		}
		state, err := s.update(current)
		if err != nil {
			return err
		}
		if state != last || time.Since(reported) > 2*time.Second {
			b, _ := json.Marshal(state)
			if err := writeFile(filepath.Join(dir(), "adaptive.json"), b); err != nil {
				return fmt.Errorf("publish budget: %w", err)
			}
			reported = time.Now()
		}
		last = state
		<-ticker.C
	}
}
