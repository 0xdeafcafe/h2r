package main

// Warm a linked macOS Cargo target with registry dependencies only.
//
//	scripts/agent-hook seed-target <worktree> [<seed worktree> [profile]]
//
// A worktree whose `target` is a symlink to a sibling directory (the
// Builds volume layout of target-on-builds.sh) gets the registry
// dependencies of the seed worktree's target (default: the main checkout)
// cloned into its `<profile>` directory, with `cp -c` APFS clones, so the first
// build there starts warm. Workspace crates are never copied. A profile
// directory Cargo has already started is left alone.
// (docs/dev/build-speed.md, "2. Target directories".)

import (
	"bufio"
	"errors"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
	"syscall"
)

// registryNames are the Cargo.lock packages from a registry, less any name
// shared with a local package, even at a different version.
func registryNames(lock string) (map[string]bool, error) {
	f, err := os.Open(lock)
	if err != nil {
		return nil, err
	}
	defer f.Close()
	registry, other := map[string]bool{}, map[string]bool{}
	var name, source string
	have := false
	flush := func() {
		if have {
			if strings.HasPrefix(source, "registry+") {
				registry[name] = true
			} else {
				other[name] = true
			}
		}
		name, source, have = "", "", false
	}
	sc := bufio.NewScanner(f)
	sc.Buffer(make([]byte, 1<<20), 1<<20)
	for sc.Scan() {
		line := strings.TrimSpace(sc.Text())
		switch {
		case line == "[[package]]":
			flush()
			have = true
		case strings.HasPrefix(line, "["):
			flush()
		case have && strings.HasPrefix(line, "name = "):
			name = unquoteTOML(line[len("name = "):])
		case have && strings.HasPrefix(line, "source = "):
			source = unquoteTOML(line[len("source = "):])
		}
	}
	flush()
	for n := range other {
		delete(registry, n)
	}
	return registry, sc.Err()
}

func unquoteTOML(s string) string {
	return strings.Trim(strings.TrimSpace(s), `"`)
}

// cloneInto clones srcs into the directory dstDir with `cp -c` (APFS
// clones, a few files per process). Unlike a bare `cp -c` it fails when the
// two sit on different volumes, where cp would silently copy the bytes.
func cloneInto(srcs []string, dstDir string) error {
	if len(srcs) == 0 {
		return nil
	}
	var dd syscall.Stat_t
	if err := syscall.Stat(dstDir, &dd); err != nil {
		return err
	}
	for _, s := range srcs {
		var sd syscall.Stat_t
		if err := syscall.Lstat(s, &sd); err != nil {
			return err
		}
		if sd.Dev != dd.Dev {
			return fmt.Errorf("%s is on another volume than %s: not cloning", s, dstDir)
		}
	}
	const batch = 400
	for len(srcs) > 0 {
		n := min(batch, len(srcs))
		args := append([]string{"-c", "-R"}, srcs[:n]...)
		if out, err := exec.Command("cp", append(args, dstDir+"/")...).CombinedOutput(); err != nil {
			return fmt.Errorf("cp -c: %v: %s", err, strings.TrimSpace(string(out)))
		}
		srcs = srcs[n:]
	}
	return nil
}

func exists(p string) bool {
	_, err := os.Stat(p)
	return err == nil
}

func isDir(p string) bool {
	st, err := os.Stat(p)
	return err == nil && st.IsDir()
}

// seedProfile publishes a complete profile only if Cargo hasn't started one.
func seedProfile(src, dst string, packages map[string]bool, copyFn func(srcs []string, dstDir string) error) error {
	if exists(dst) || !isDir(filepath.Join(src, ".fingerprint")) {
		return nil
	}
	tmp, err := os.MkdirTemp(filepath.Dir(dst), ".seed-")
	if err != nil {
		return err
	}
	defer os.RemoveAll(tmp)
	stage := filepath.Join(tmp, filepath.Base(dst))
	for _, n := range []string{".fingerprint", "deps", "build"} {
		if err := os.MkdirAll(filepath.Join(stage, n), 0o755); err != nil {
			return err
		}
	}
	hashes := map[string]bool{}
	var prints, builds, libs []string
	units, err := os.ReadDir(filepath.Join(src, ".fingerprint"))
	if err != nil {
		return err
	}
	for _, u := range units {
		name := u.Name()
		i := strings.LastIndex(name, "-")
		if i < 0 {
			continue
		}
		pkg, key := name[:i], name[i+1:]
		if !packages[pkg] || len(key) != 16 {
			continue
		}
		hashes[key] = true
		prints = append(prints, filepath.Join(src, ".fingerprint", name))
		if b := filepath.Join(src, "build", name); isDir(b) {
			builds = append(builds, b)
		}
	}
	deps, err := os.ReadDir(filepath.Join(src, "deps"))
	if err != nil {
		return err
	}
	for _, e := range deps {
		ext := filepath.Ext(e.Name())
		stem := strings.TrimSuffix(e.Name(), ext)
		i := strings.LastIndex(stem, "-")
		if (ext == ".rlib" || ext == ".rmeta" || ext == ".dylib" || ext == ".d") && hashes[stem[i+1:]] {
			libs = append(libs, filepath.Join(src, "deps", e.Name()))
		}
	}
	for _, c := range []struct {
		from []string
		to   string
	}{{prints, ".fingerprint"}, {builds, "build"}, {libs, "deps"}} {
		if err := copyFn(c.from, filepath.Join(stage, c.to)); err != nil {
			return err
		}
	}
	if len(hashes) > 0 && !exists(dst) {
		return os.Rename(stage, dst)
	}
	return nil
}

// seedTarget warms worktree's linked target. Nothing to do is no error.
func seedTarget(worktree, source, profile string) error {
	root, err := filepath.Abs(worktree)
	if err != nil {
		return err
	}
	if root, err = filepath.EvalSymlinks(root); err != nil {
		return err
	}
	target := filepath.Join(root, "target")
	if profile == "" {
		profile = "debug"
	}
	st, err := os.Lstat(target)
	if runtime.GOOS != "darwin" || err != nil || st.Mode()&os.ModeSymlink == 0 ||
		(profile != "debug" && profile != "release" && profile != "play") {
		return nil
	}
	if source == "" {
		common := gitOut(root, "rev-parse", "--path-format=absolute", "--git-common-dir")
		if common == "" {
			return errors.New("not a git worktree")
		}
		source = filepath.Dir(common)
	}
	src, err := filepath.EvalSymlinks(filepath.Join(source, "target"))
	if err != nil {
		return err
	}
	dst, err := filepath.EvalSymlinks(target)
	if err != nil {
		return err
	}
	if src == dst || filepath.Dir(dst) != filepath.Dir(src) || exists(filepath.Join(dst, profile)) {
		return nil
	}
	if err := os.MkdirAll(dst, 0o755); err != nil {
		return err
	}
	pkgs, err := registryNames(filepath.Join(root, "Cargo.lock"))
	if err != nil {
		return err
	}
	return seedProfile(filepath.Join(src, profile), filepath.Join(dst, profile), pkgs, cloneInto)
}

func runSeedTarget(args []string) error {
	if len(args) < 1 || len(args) > 3 {
		return errors.New("usage: seed-target WORKTREE [SEED_WORKTREE [PROFILE]]")
	}
	var source, profile string
	if len(args) > 1 {
		source = args[1]
	}
	if len(args) > 2 {
		profile = args[2]
	}
	if err := seedTarget(args[0], source, profile); err != nil {
		fmt.Fprintf(os.Stderr, "seed-target: skipped (%v)\n", err)
	}
	return nil
}
