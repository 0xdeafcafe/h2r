package main

import (
	"os"
	"path/filepath"
	"runtime"
	"testing"
	"time"
)

func TestAKeptCopyIsMendedAndUsedAgain(t *testing.T) {
	if runtime.GOOS != "darwin" {
		t.Skip("copies share their blocks on APFS alone")
	}
	top := t.TempDir()
	from := filepath.Join(top, "tags")
	write := func(dir, name, text string) {
		t.Helper()
		p := filepath.Join(dir, name)
		if err := os.MkdirAll(filepath.Dir(p), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(p, []byte(text), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	files := map[string]string{"a/same": "1", "a/edited": "2", "a/sly": "3", "b/gone": "4", "b/c/lost": "5", "turned": "6"}
	for name, text := range files {
		write(from, name, text)
	}
	take := func(c *Copies, to string, want int) {
		t.Helper()
		if n, err := c.take(to); err != nil || n != want {
			t.Fatalf("take: %d %v, want %d", n, err, want)
		}
	}
	one := &Copies{from: from}
	first := filepath.Join(top, "first")
	take(one, first, -1)
	kept, err := os.Stat(filepath.Join(first, "a/same"))
	if err != nil {
		t.Fatal(err)
	}

	// What a run may do to its copy.
	time.Sleep(10 * time.Millisecond)
	write(first, "a/edited", "longer")
	st, _ := os.Stat(filepath.Join(first, "a/sly"))
	write(first, "a/sly", "x") // the same size, and its old time put back
	os.Chtimes(filepath.Join(first, "a/sly"), st.ModTime(), st.ModTime())
	os.Remove(filepath.Join(first, "b/gone"))
	os.RemoveAll(filepath.Join(first, "b/c"))
	write(first, "new/deep/file", "7")
	os.Remove(filepath.Join(first, "turned"))
	write(first, "turned/into", "a folder")
	if err := one.give(first); err != nil {
		t.Fatal(err)
	}
	// And the folder itself moves on meanwhile.
	files["a/later"] = "8"
	write(from, "a/later", "8")

	two, three := &Copies{from: from}, &Copies{from: from}
	second, third := filepath.Join(top, "second"), filepath.Join(top, "third")
	take(two, second, 7)
	take(three, third, -1) // the one copy is taken
	again, err := os.Stat(filepath.Join(second, "a/same"))
	if err != nil || !os.SameFile(kept, again) {
		t.Fatalf("an untouched file was written again: %v", err)
	}
	found := map[string]string{}
	filepath.Walk(second, func(p string, st os.FileInfo, err error) error {
		if err != nil {
			t.Fatal(err)
		}
		if !st.IsDir() {
			b, _ := os.ReadFile(p)
			name, _ := filepath.Rel(second, p)
			found[name] = string(b)
		}
		return nil
	})
	if len(found) != len(files) {
		t.Fatalf("found %v, want %v", found, files)
	}
	for name, text := range files {
		if found[name] != text {
			t.Errorf("%s is %q, want %q", name, found[name], text)
		}
	}
	// Mended once, it needs nothing the next time.
	if err := two.give(second); err != nil {
		t.Fatal(err)
	}
	take(two, second, 0)
}

func TestImportsAreCopiedBesideTheTags(t *testing.T) {
	from, to := t.TempDir(), t.TempDir()
	put := func(path, text string) {
		t.Helper()
		if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(path, []byte(text), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	put(filepath.Join(from, "lightmaps", "made-bsp0", "light"), "theirs")
	put(filepath.Join(from, "materials", "made-bsp0", "water"), "theirs")
	put(filepath.Join(to, "lightmaps", "made-bsp0", "light"), "own")
	if err := copyImports(from, to); err != nil {
		t.Fatal(err)
	}
	for path, want := range map[string]string{"lightmaps/made-bsp0/light": "own", "materials/made-bsp0/water": "theirs"} {
		if got, _ := os.ReadFile(filepath.Join(to, path)); string(got) != want {
			t.Errorf("%s is %q", path, got)
		}
	}
	if err := copyImports(filepath.Join(from, "nowhere"), t.TempDir()); err == nil {
		t.Error("a folder with no imports is an error")
	}
}

func TestOnlySoManyCopiesAreKept(t *testing.T) {
	c := &Copies{from: filepath.Join(t.TempDir(), "tags")}
	for i := range keptCopies + 1 {
		c.at = time.Unix(int64(i+1), 0)
		to := filepath.Join(filepath.Dir(c.from), "run")
		if err := os.MkdirAll(to, 0o755); err != nil {
			t.Fatal(err)
		}
		if err := c.give(to); err != nil {
			t.Fatal(err)
		}
	}
	kept, _ := os.ReadDir(c.dir())
	if len(kept) != keptCopies {
		t.Fatalf("%d kept", len(kept))
	}
}
