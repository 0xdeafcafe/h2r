package main

import (
	"errors"
	"fmt"
	"io/fs"
	"os"
	"os/exec"
	"path/filepath"
	"strconv"
	"sync"
	"time"
)

// keptCopies is how many copies of a tags folder wait for the next runs.
const keptCopies = 6

// Copies keeps the copies of a tags folder that runs are done with. Taking
// 400,000 files away tells macOS of each one and holds fseventsd at a whole
// core for minutes; a rename tells it of one. A copy waits in FROM.copies
// under the time it last matched FROM, and a run takes it by renaming it, so
// no two runs have the same one.
type Copies struct {
	from string
	at   time.Time // when the copy taken last matched from
}

func (c *Copies) dir() string { return c.from + ".copies" }

// take puts a copy of the folder at to: one kept from an earlier run, made to
// match again, or else a new one. It says how many entries it had to mend, or
// -1 for a new copy.
func (c *Copies) take(to string) (int, error) {
	kept, _ := os.ReadDir(c.dir())
	for _, k := range kept {
		nanos, err := strconv.ParseInt(k.Name(), 10, 64)
		if err != nil || os.Rename(filepath.Join(c.dir(), k.Name()), to) != nil {
			continue // not a copy, or another run was first
		}
		n, err := mend(c.from, to, time.Unix(0, nanos))
		if err == nil {
			c.at = time.Now()
			return n, nil
		}
		fmt.Fprintln(os.Stderr, "a kept copy of the tags could not be mended, making a new one:", err)
		if err := os.RemoveAll(to); err != nil {
			return 0, err
		}
		break
	}
	if err := copyTree(c.from, to); err != nil {
		return 0, err
	}
	c.at = time.Now()
	return -1, nil
}

// give keeps the copy at to for a later run. One too many, or one that will
// not move, stays where it is and goes with the run's folder.
func (c *Copies) give(to string) error {
	if err := os.MkdirAll(c.dir(), 0o755); err != nil {
		return err
	}
	kept, err := os.ReadDir(c.dir())
	if err != nil || len(kept) >= keptCopies {
		return err
	}
	return os.Rename(to, filepath.Join(c.dir(), strconv.FormatInt(c.at.UnixNano(), 10)))
}

// copyImports copies what an import writes beside the tags from the data folder
// from: the light, pictures and water of Halo 3 levels
// (docs/dev/game-import.md). What to has of its own stays.
func copyImports(from, to string) error {
	for _, name := range []string{"lightmaps", "materials"} {
		own := filepath.Join(to, name)
		if _, err := os.Stat(own); err == nil {
			continue
		}
		if err := copyTree(filepath.Join(from, name), own); err != nil {
			return err
		}
	}
	return nil
}

func copyTree(from, to string) error {
	if clone(from, to) == nil {
		return nil
	}
	if out, err := exec.Command("cp", "-cR", from, to).CombinedOutput(); err != nil {
		return fmt.Errorf("copying %s: %v: %s", from, err, out)
	}
	return nil
}

// mend makes the folder to hold what from holds, writing only what differs,
// and counts that. A file changed after at is taken again even if its size and
// time say otherwise.
func mend(from, to string, at time.Time) (int, error) {
	var (
		wg   sync.WaitGroup
		mu   sync.Mutex
		n    int
		errs []error
		room = make(chan struct{}, 8)
	)
	done := func(mended int, err error) {
		mu.Lock()
		defer mu.Unlock()
		n += mended
		if err != nil {
			errs = append(errs, err)
		}
	}
	var folder func(from, to string)
	folder = func(from, to string) {
		defer wg.Done()
		room <- struct{}{}
		defer func() { <-room }()
		want, err := infos(from)
		if err != nil {
			done(0, err)
			return
		}
		have, err := infos(to)
		if err != nil {
			done(0, err)
			return
		}
		for name := range have {
			if want[name] == nil {
				done(1, os.RemoveAll(filepath.Join(to, name)))
			}
		}
		for name, w := range want {
			a, b, h := filepath.Join(from, name), filepath.Join(to, name), have[name]
			if h != nil && w.IsDir() && h.IsDir() && w.Mode() == h.Mode() {
				wg.Add(1)
				go folder(a, b)
				continue
			}
			if h != nil && untouched(w, h, at) {
				continue
			}
			err := os.RemoveAll(b)
			if err == nil {
				err = copyTree(a, b)
			}
			done(1, err)
		}
	}
	wg.Add(1)
	go folder(from, to)
	wg.Wait()
	return n, errors.Join(errs...)
}

func untouched(want, have fs.FileInfo, at time.Time) bool {
	return want.Mode() == have.Mode() && want.Mode().IsRegular() && want.Size() == have.Size() &&
		want.ModTime().Equal(have.ModTime()) && !changed(have).After(at)
}

func infos(dir string) (map[string]fs.FileInfo, error) {
	entries, err := os.ReadDir(dir)
	if err != nil {
		return nil, err
	}
	all := make(map[string]fs.FileInfo, len(entries))
	for _, e := range entries {
		if all[e.Name()], err = e.Info(); err != nil {
			return nil, err
		}
	}
	return all, nil
}
