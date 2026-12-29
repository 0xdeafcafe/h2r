package main

import (
	"context"
	"errors"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"slices"
	"strings"
	"syscall"
	"time"
)

// A Program is ick or the game: started by the runner, spoken to over one
// kept connection, and ended by the pid the runner started, never by name.
type Program struct {
	name   string
	cmd    *exec.Cmd
	stdin  io.WriteCloser
	socket string
	log    string
	conn   *Conn
	ended  chan error
	build  func() (*exec.Cmd, error)
	starts int
	dials  int
}

func (p *Program) start(limit time.Duration) error {
	cmd, err := p.build()
	if err != nil {
		return err
	}
	log, err := os.OpenFile(p.log, os.O_CREATE|os.O_APPEND|os.O_WRONLY, 0o644)
	if err != nil {
		return err
	}
	defer log.Close()
	fmt.Fprintf(log, "\n== start %d: %s\n", p.starts+1, strings.Join(cmd.Args, " "))
	cmd.Stdout, cmd.Stderr = log, log
	// A Ctrl-C is for the runner alone, which then ends what it started.
	cmd.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	if p.stdin, err = cmd.StdinPipe(); err != nil {
		return err
	}
	os.Remove(p.socket)
	if err := cmd.Start(); err != nil {
		return err
	}
	p.cmd, p.ended = cmd, make(chan error, 1)
	p.starts++
	go func(ended chan error) { ended <- cmd.Wait() }(p.ended)
	end := time.Now().Add(limit)
	for time.Now().Before(end) {
		select {
		case err := <-p.ended:
			p.ended <- err
			return fmt.Errorf("%s ended while starting (%v)\n%s", p.name, err, tail(p.log, 8))
		case <-time.After(50 * time.Millisecond):
		}
		if p.conn, err = dial(p.socket); err == nil {
			p.dials++
			_, err = p.conn.call("session.status", []byte("{}"), time.Until(end))
			return err
		}
	}
	p.stop()
	return fmt.Errorf("%s did not answer in %v\n%s", p.name, limit, tail(p.log, 8))
}

// join talks to the newest game that ick started itself. Its socket is one
// of those pattern names; a game started since is another.
func (p *Program) join(pattern string) error {
	found, _ := filepath.Glob(pattern)
	newest, when := "", time.Time{}
	for _, path := range found {
		st, err := os.Stat(path)
		if err == nil && st.Mode()&os.ModeSocket != 0 && st.ModTime().After(when) {
			newest, when = path, st.ModTime()
		}
	}
	if newest == "" {
		return errors.New("ick has no game of its own running")
	}
	if p.conn != nil && p.socket == newest {
		return nil
	}
	if p.conn != nil {
		p.conn.c.Close()
	}
	conn, err := dial(newest)
	if err != nil {
		p.conn = nil
		return err
	}
	p.conn, p.socket = conn, newest
	p.dials++
	return nil
}

// gone says whether the program has ended by itself, and how.
func (p *Program) gone() (string, bool) {
	select {
	case err := <-p.ended:
		p.ended <- err
		if err == nil {
			return "it ended by itself", true
		}
		return err.Error(), true
	default:
		return "", false
	}
}

// stop ends the program as closing it does, and kills it when it stays.
func (p *Program) stop() {
	if p == nil || p.cmd == nil {
		return
	}
	if p.conn != nil {
		p.conn.c.Close()
	}
	p.cmd.Process.Signal(syscall.SIGTERM)
	select {
	case <-p.ended:
	case <-time.After(8 * time.Second):
		p.cmd.Process.Kill()
		<-p.ended
	}
	p.stdin.Close()
	p.cmd = nil
}

func tail(path string, n int) string {
	f, err := os.Open(path)
	if err != nil {
		return ""
	}
	defer f.Close()
	if st, err := f.Stat(); err == nil && st.Size() > 16<<10 {
		f.Seek(-16<<10, io.SeekEnd)
	}
	b, _ := io.ReadAll(f)
	lines := strings.Split(strings.TrimSpace(string(b)), "\n")
	return strings.Join(lines[max(0, len(lines)-n):], "\n")
}

// ick is one private ick with no window: its own data, cache and settings
// folders, private game discovery and no account.
func ick(o *Options, dir string) *Program {
	data := o.data
	p := &Program{name: "ick", socket: filepath.Join(dir, "s"), log: filepath.Join(o.out, "ick.log")}
	p.build = func() (*exec.Cmd, error) {
		cmd := exec.Command(o.studio, "--serve", "--isolated", "--with-stdin", "--socket", p.socket, "--data", data, "--disc", o.disc)
		cmd.Env = append(clean(os.Environ()),
			"H2_DATA="+data, "H2_CACHE_ROOT="+filepath.Join(dir, "c"), "H2_CONFIG_ROOT="+filepath.Join(dir, "f"),
			"H2_DISC="+o.disc, "H2_CODEX="+filepath.Join(dir, "no-codex"))
		if h2 := filepath.Join(filepath.Dir(o.studio), "h2"); isFile(h2) {
			cmd.Env = append(cmd.Env, "H2_BIN="+h2)
		}
		return cmd, nil
	}
	return p
}

// structure cuts one structure of the disc into the pack in ick's data folder,
// as a person does with `h2 structures pack`. An ick with no window makes none
// by itself.
func (o *Options) structure(key string, limit time.Duration) error {
	h2 := filepath.Join(filepath.Dir(o.studio), "h2")
	if !isFile(h2) {
		h2 = o.game
	}
	if h2 == "" {
		return errors.New("a structure is cut by h2: there is none beside --studio, and no --game")
	}
	ctx, end := context.WithTimeout(context.Background(), limit)
	defer end()
	cmd := exec.CommandContext(ctx, h2, "structures", "pack", "--only", key, "--data", o.data, "--disc", o.disc)
	cmd.Env = append(clean(os.Environ()), "H2_DATA="+o.data, "H2_DISC="+o.disc)
	said, err := cmd.CombinedOutput()
	if ctx.Err() != nil {
		return fmt.Errorf("h2 structures pack was not done inside its limit (%v)", limit)
	}
	if err != nil {
		return fmt.Errorf("h2 structures pack: %v: %s", err, short(strings.TrimSpace(string(said)), 400))
	}
	return nil
}

// game is one game with no window, drawn on the GPU, for the `g` lines.
func game(o *Options, dir string) *Program {
	p := &Program{name: "the game", socket: filepath.Join(dir, "g"), log: filepath.Join(o.out, "game.log")}
	p.build = func() (*exec.Cmd, error) {
		if o.game == "" || o.image == "" {
			return nil, errors.New("a step needs the game: give --game H2 and --image DIR")
		}
		// The data folder is ick's: the game plays the packages ick just wrote.
		data, more := o.data, strings.Fields(o.gameArgs)
		if !slices.Contains(more, "--data") {
			more = append(more, "--data", data, "--settings", data)
		}
		cmd := exec.Command(o.game, append([]string{"serve", o.disc, "--out", o.image, "--socket", p.socket}, more...)...)
		cmd.Env = append(clean(os.Environ()),
			"H2_DATA="+data, "H2_CACHE_ROOT="+filepath.Join(dir, "gc"), "H2_CONFIG_ROOT="+filepath.Join(dir, "gf"),
			"H2_BOOT_GFX="+filepath.Join(dir, "gfx"), "H2_BOOT_GFX_EVERY=never", "H2_BOOT_REALTIME=1")
		return cmd, os.MkdirAll(data, 0o755)
	}
	return p
}

// clean takes out what would tie a private program to the person's own.
func clean(env []string) []string {
	var out []string
	for _, e := range env {
		name, _, _ := strings.Cut(e, "=")
		switch name {
		case "H2_STUDIO", "H2_STUDIO_AGENT", "H2_AGENT", "H2_DATA", "H2_TAGS", "H2_CACHE_ROOT", "H2_CONFIG_ROOT", "H2_BIN", "H2_DISC":
		default:
			out = append(out, e)
		}
	}
	return out
}

func isFile(p string) bool {
	st, err := os.Stat(p)
	return err == nil && !st.IsDir()
}
