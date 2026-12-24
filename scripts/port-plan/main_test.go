package main

import (
	"bytes"
	"strings"
	"testing"
)

func TestEveryEntryHasOneOwner(t *testing.T) {
	inv := &Inventory{Methods: map[string]*Method{
		"00010000": {Entry: "00010000", Module: "physics", Bytes: 16, Callees: []string{"00011000", "00020000"}, Status: "generated"},
		"00011000": {Entry: "00011000", Module: "physics", Bytes: 24, Status: "skipped", Blocker: "00020000", Shared: []string{"00500000"}},
		"00020000": {Entry: "00020000", Section: ".text", Bytes: 6, Status: "absent", Callees: []string{"00010000"}, Rust: []string{"00020000"}},
	}}
	out := reports(inv)
	for k, v := range reports(inv) {
		if !bytes.Equal(v, out[k]) {
			t.Errorf("%s changed between runs", k)
		}
	}
	rows := strings.Split(strings.TrimSpace(string(out["methods.tsv"])), "\n")
	if len(rows) != 4 {
		t.Fatalf("expected 3 methods: %v", rows)
	}
	for i, key := range []string{"00010000", "00011000", "00020000"} {
		if !strings.HasPrefix(rows[i+1], key+"\t") {
			t.Fatalf("unexpected owner order %s", rows[i+1])
		}
	}
	if !strings.Contains(rows[3], "unassigned/.text/0002\t\t6\tentry and resume ownership") || !strings.Contains(rows[2], "shared state ownership") {
		t.Fatal(rows)
	}
	if got := string(out["dependencies.tsv"]); strings.Count(got, "\n") != 3 || strings.Contains(got, "00011000") {
		t.Fatal(got)
	}
	if !strings.Contains(string(out["modules.tsv"]), "physics\t2\t40\t1\t0\t1\t1\t1\t0\tunassigned/.text/0002") {
		t.Fatal(string(out["modules.tsv"]))
	}
}
