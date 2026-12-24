package main

import (
	"os"
	"path/filepath"
	"reflect"
	"strings"
	"testing"
)

func oxRow(header string, set map[int]string) string {
	row := make([]string, strings.Count(header, "\t")+1)
	for i, v := range set {
		row[i] = v
	}
	return strings.Join(row, "\t")
}

// oxExport writes a small export, with the named files replaced.
func oxExport(t *testing.T, replace map[string]string) string {
	t.Helper()
	table := func(header string, rows ...map[int]string) string {
		out := header + "\n"
		for _, row := range rows {
			out += oxRow(header, row) + "\n"
		}
		return out
	}
	files := map[string]string{
		"index.tsv": table(oxIndexHeader,
			map[int]string{0: "00012130", 3: "crates/a/src/x.rs", 4: "7"}),
		"entries.tsv": table(oxEntriesHeader,
			map[int]string{0: "00012130", 1: "emitted", 2: "sub_00012130"},
			map[int]string{0: "00012000", 1: "skipped", 2: `unsupported "callee"`, 11: "002d5d0a"}),
		"ownership.tsv": table(oxOwnershipHeader,
			map[int]string{0: "00400008", 1: "unknown", 2: "00012000", 3: "00012000,00012130"},
			map[int]string{0: "00400000", 1: "unknown", 6: "00012000", 7: "00099999"},
			map[int]string{0: "00400004", 1: "read_only", 3: "00012000"}),
	}
	dir := t.TempDir()
	for name, content := range files {
		if r, ok := replace[name]; ok {
			content = r
		}
		if err := os.WriteFile(filepath.Join(dir, name), []byte(content), 0o600); err != nil {
			t.Fatal(err)
		}
	}
	return dir
}

func oxInventory() *Inventory {
	inv := &Inventory{Methods: map[string]*Method{}}
	for _, va := range []string{"00012000", "00012130", "00099999", "12130"} {
		inv.Methods[va] = &Method{Entry: va, Name: "n", Status: "absent", Callees: []string{"real"}}
	}
	return inv
}

func TestOxAnnotate(t *testing.T) {
	inv := oxInventory()
	if err := annotate(oxExport(t, nil), inv); err != nil {
		t.Fatal(err)
	}
	want := oxInventory()
	skipped := want.Methods["00012000"]
	skipped.Status, skipped.Reason, skipped.Blocker = "skipped", `unsupported "callee"`, "002d5d0a"
	skipped.Shared = []string{"00400000", "00400008"}
	generated := want.Methods["00012130"]
	generated.Status, generated.File, generated.Line = "generated", "crates/a/src/x.rs", "7"
	generated.Shared = []string{"00400008"}
	for va, method := range want.Methods {
		if !reflect.DeepEqual(inv.Methods[va], method) {
			t.Errorf("%s: got %+v, want %+v", va, inv.Methods[va], method)
		}
	}
}

func TestOxAnnotateRefusesBadExportsUnchanged(t *testing.T) {
	index := func(file, line string) string {
		return oxIndexHeader + "\n" + oxRow(oxIndexHeader, map[int]string{0: "00012130", 3: file, 4: line}) + "\n"
	}
	duplicate := index("a.rs", "1") + oxRow(oxIndexHeader, map[int]string{0: "00012130"}) + "\n"
	for name, replace := range map[string]map[string]string{
		"header":    {"index.tsv": "entry\n"},
		"columns":   {"entries.tsv": oxEntriesHeader + "\n00012000\tskipped\n"},
		"address":   {"ownership.tsv": oxOwnershipHeader + "\n" + oxRow(oxOwnershipHeader, map[int]string{0: "0040000A"}) + "\n"},
		"duplicate": {"index.tsv": duplicate},
		"escape":    {"index.tsv": index("../a.rs", "1")},
		"absolute":  {"index.tsv": index("/a.rs", "1")},
		"line":      {"index.tsv": index("a.rs", "0")},
		"conflict": {"entries.tsv": oxEntriesHeader + "\n" +
			oxRow(oxEntriesHeader, map[int]string{0: "00012130", 1: "skipped"}) + "\n"},
	} {
		inv := oxInventory()
		if err := annotate(oxExport(t, replace), inv); err == nil {
			t.Errorf("%s: accepted", name)
		}
		if !reflect.DeepEqual(inv, oxInventory()) {
			t.Errorf("%s: inventory changed", name)
		}
	}
}
