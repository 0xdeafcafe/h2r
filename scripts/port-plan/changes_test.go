package main

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestChangesAccountForAdditionsAndResizedBodies(t *testing.T) {
	base := &Inventory{Keep: "a", Methods: map[string]*Method{
		"00001000": {Entry: "00001000", Module: "units", Name: "old", Bytes: 24},
		"00002000": {Entry: "00002000", Module: "world", Name: "kept", Bytes: 3},
		"00003000": {Entry: "00003000", Module: "world", Name: "split", Bytes: 32},
	}}
	current := &Inventory{Keep: "b", Methods: map[string]*Method{
		"00002000": {Entry: "00002000", Module: "level", Name: "renamed", Bytes: 3},
		"00003000": {Entry: "00003000", Module: "world", Name: "split", Bytes: 16},
		"00003010": {Entry: "00003010", Section: ".text", Bytes: 16},
	}}
	rows, totals := changes(base, current)
	want := "00001000\tremoved\tunits\told\t24\t0\n" +
		"00003000\tresized\tworld\tsplit\t32\t16\n" +
		"00003010\tadded\tunassigned/.text/0000\t\t0\t16\n"
	if _, data, ok := strings.Cut(string(rows), "\n"); !ok || data != want {
		t.Fatalf("unexpected changes:\n%s", rows)
	}
	if !strings.HasSuffix(string(totals), "a\t3\t59\t0\t0\t0\nb\t3\t35\t1\t1\t1\n") || len(base.Methods) != 3 {
		t.Fatalf("unexpected totals:\n%s", totals)
	}
}

func TestBaselineMustMatchImageBeforeWriting(t *testing.T) {
	current := discoveryWrite(t, discoveryFixture())
	files := discoveryFixture()
	files["summary.json"] = strings.ReplaceAll(files["summary.json"], strings.Repeat("ab", 32), strings.Repeat("cd", 32))
	out := filepath.Join(t.TempDir(), "report")
	if err := run(current, "", discoveryWrite(t, files), out); err == nil || !strings.Contains(err.Error(), "baseline image") {
		t.Fatalf("expected image mismatch, got %v", err)
	}
	if _, err := os.Stat(out); !os.IsNotExist(err) {
		t.Fatalf("output created for an unrelated image: %v", err)
	}
	if err := run(current, "", current, out); err != nil {
		t.Fatal(err)
	}
	if data, err := os.ReadFile(filepath.Join(out, "changes.tsv")); err != nil || strings.Count(string(data), "\n") != 1 {
		t.Fatalf("identical inputs: %s (%v)", data, err)
	}
}
