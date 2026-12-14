package main

import (
	"os"
	"path/filepath"
	"testing"
)

func writeFile(t *testing.T, p, text string) {
	t.Helper()
	if err := os.MkdirAll(filepath.Dir(p), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(p, []byte(text), 0o644); err != nil {
		t.Fatal(err)
	}
}

func copyInto(srcs []string, dstDir string) error {
	for _, s := range srcs {
		if err := copyTree(s, filepath.Join(dstDir, filepath.Base(s))); err != nil {
			return err
		}
	}
	return nil
}

func copyTree(src, dst string) error {
	st, err := os.Stat(src)
	if err != nil {
		return err
	}
	if !st.IsDir() {
		b, err := os.ReadFile(src)
		if err != nil {
			return err
		}
		return os.WriteFile(dst, b, 0o644)
	}
	if err := os.MkdirAll(dst, 0o755); err != nil {
		return err
	}
	es, _ := os.ReadDir(src)
	for _, e := range es {
		if err := copyTree(filepath.Join(src, e.Name()), filepath.Join(dst, e.Name())); err != nil {
			return err
		}
	}
	return nil
}

func TestRegistryNamesExcludeLocalNames(t *testing.T) {
	lock := filepath.Join(t.TempDir(), "Cargo.lock")
	writeFile(t, lock, `version = 4

[[package]]
name = "serde"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "x"

[[package]]
name = "game"
version = "0.1.0"
dependencies = [
 "serde",
]

[[package]]
name = "shared"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"

[[package]]
name = "shared"
version = "0.2.0"
`)
	got, err := registryNames(lock)
	if err != nil {
		t.Fatal(err)
	}
	if len(got) != 1 || !got["serde"] {
		t.Errorf("%v", got)
	}
}

func TestSeedCopiesOnlyRegistryUnits(t *testing.T) {
	root := t.TempDir()
	src, dst := filepath.Join(root, "src"), filepath.Join(root, "dst")
	h := "0123456789abcdef"
	writeFile(t, filepath.Join(src, ".fingerprint", "serde-"+h, "f"), "1")
	writeFile(t, filepath.Join(src, ".fingerprint", "game-"+h, "f"), "1")
	writeFile(t, filepath.Join(src, ".fingerprint", "serde-short", "f"), "1")
	writeFile(t, filepath.Join(src, "build", "serde-"+h, "out"), "1")
	writeFile(t, filepath.Join(src, "deps", "libserde-"+h+".rlib"), "1")
	writeFile(t, filepath.Join(src, "deps", "libserde-"+h+".txt"), "1")
	writeFile(t, filepath.Join(src, "deps", "libgame-fedcba9876543210.rlib"), "1")
	if err := seedProfile(src, dst, map[string]bool{"serde": true}, copyInto); err != nil {
		t.Fatal(err)
	}
	for p, want := range map[string]bool{
		".fingerprint/serde-" + h:            true,
		".fingerprint/game-" + h:             false,
		".fingerprint/serde-short":           false,
		"build/serde-" + h:                   true,
		"deps/libserde-" + h + ".rlib":       true,
		"deps/libserde-" + h + ".txt":        false,
		"deps/libgame-fedcba9876543210.rlib": false,
	} {
		if exists(filepath.Join(dst, p)) != want {
			t.Errorf("%s present = %v, want %v", p, !want, want)
		}
	}
	// A started profile is left alone.
	writeFile(t, filepath.Join(src, "deps", "libserde-"+h+".d"), "1")
	if err := seedProfile(src, dst, map[string]bool{"serde": true}, copyInto); err != nil || exists(filepath.Join(dst, "deps", "libserde-"+h+".d")) {
		t.Errorf("reseeded: %v", err)
	}
}

func TestCloneIntoClonesFilesAndTrees(t *testing.T) {
	d := t.TempDir()
	writeFile(t, filepath.Join(d, "src", "a"), "hello")
	writeFile(t, filepath.Join(d, "src", "unit", "f"), "x")
	if err := os.MkdirAll(filepath.Join(d, "out"), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := cloneInto([]string{filepath.Join(d, "src", "a"), filepath.Join(d, "src", "unit")}, filepath.Join(d, "out")); err != nil {
		t.Fatal(err)
	}
	if b, _ := os.ReadFile(filepath.Join(d, "out", "a")); string(b) != "hello" {
		t.Errorf("%q", b)
	}
	if !exists(filepath.Join(d, "out", "unit", "f")) {
		t.Error("tree not cloned")
	}
}
