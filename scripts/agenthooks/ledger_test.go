package main

import (
	"os"
	"os/exec"
	"path/filepath"
	"testing"
)

const ledgerBase = "# header\n[objects]\ntick = 10\nspawn = 5\n\n[players]\ntick = 7\n"

func TestLedgerMergeTakesLowerCount(t *testing.T) {
	if _, err := exec.LookPath("git"); err != nil {
		t.Skip("no git")
	}
	dir := t.TempDir()
	write := func(name, text string) string {
		p := filepath.Join(dir, name)
		if err := os.WriteFile(p, []byte(text), 0o644); err != nil {
			t.Fatal(err)
		}
		return p
	}
	base := write("base", ledgerBase)
	ours := write("ours", "# header\n[objects]\ntick = 8\nspawn = 5\n\n[players]\ntick = 7\n")
	theirs := write("theirs", "# header edited\n[objects]\ntick = 9\nspawn = 4\n\n[players]\ntick = 9\n")
	if err := ledgerMerge(base, ours, theirs); err != nil {
		t.Fatal(err)
	}
	got, _ := os.ReadFile(ours)
	want := "# header edited\n[objects]\ntick = 8\nspawn = 4\n\n[players]\ntick = 7\n"
	if string(got) != want {
		t.Errorf("got:\n%s\nwant:\n%s", got, want)
	}
	if left, _ := filepath.Glob(filepath.Join(dir, "*.ledger-blank")); len(left) != 0 {
		t.Errorf("blank files left: %v", left)
	}
}

func TestLedgerCounts(t *testing.T) {
	c := ledgerCounts("tick = 1\n[a]\nx = 2\n  y_z = 3  \n# c = 4\n[b]\nx = 5\n")
	if len(c) != 3 || c[ledgerKey{"a", "x"}] != 2 || c[ledgerKey{"a", "y_z"}] != 3 || c[ledgerKey{"b", "x"}] != 5 {
		t.Errorf("%v", c)
	}
	if got := ledgerBlank("[a]\nx = 2\n"); got != "[a]\nx = @\n" {
		t.Errorf("%q", got)
	}
}
