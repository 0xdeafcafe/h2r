package main

import (
	"maps"
	"os"
	"path/filepath"
	"testing"
)

func placementFixture(t *testing.T, signatures, modules, native string) (map[string]cleanPlace, error) {
	t.Helper()
	dir := t.TempDir()
	write := func(name, data string) string {
		t.Helper()
		path := filepath.Join(dir, name)
		if err := os.WriteFile(path, []byte(data), 0600); err != nil {
			t.Fatal(err)
		}
		return path
	}
	return cleanPlacements(
		write("signatures.tsv", "entry\tmodule\tmangled\tsignature\n"+signatures),
		write("modules.tsv", "module\tcrate\tside\tevidence\tfolder\n"+modules),
		write("native.tsv", "entry\tcrate\trust_path\tevidence\n"+native),
	)
}

func TestCleanPlacements(t *testing.T) {
	got, err := placementFixture(t,
		"0000000a\tlib:actor\tm\tf()\n0000000b\tactor\tn\tg()\n0000000c\tother:actor\to\th()\n",
		"actor\tsim-core\tsimulation\tfact\t\nlib:actor\tsim-ai\tsimulation\tfact\tactor\n",
		"0000000a\tsim-game\tsim_game::old::f\tunproved ledger\n0000000d\tboot\tboot::start\tproved case\n")
	want := map[string]cleanPlace{
		"0000000a": {Crate: "sim-ai", Folder: "actor", Existing: "sim_game::old::f"},
		"0000000b": {Crate: "sim-core"},
		"0000000c": {},
		"0000000d": {Existing: "boot::start"},
	}
	if err != nil || !maps.Equal(got, want) {
		t.Fatalf("got %#v, %v, want %#v", got, err, want)
	}
}

func TestCleanPlacementsRejectInvalidInput(t *testing.T) {
	const sig = "0000000a\tactor\tm\tf()\n"
	const module = "actor\tsim-ai\tsimulation\tfact\tactor\n"
	const owner = "0000000a\tsim-ai\tsim_ai::f\tunproved ledger\n"
	for _, tc := range []struct{ name, signatures, modules, native string }{
		{"duplicate signature", sig + sig, module, owner},
		{"duplicate module", sig, module + module, owner},
		{"duplicate owner", sig, module, owner + owner},
		{"uppercase address", "0000000A\tactor\tm\tf()\n", module, owner},
		{"unsafe module", "0000000a\t../actor\tm\tf()\n", module, owner},
		{"unsafe crate", sig, "actor\t../sim-ai\tsimulation\tfact\tactor\n", owner},
		{"unsafe folder", sig, "actor\tsim-ai\tsimulation\tfact\t..\\escape\n", owner},
		{"unsafe owner", sig, module, "0000000a\tsim-ai\tsim_ai::../f\tunproved\n"},
		{"wrong crate", sig, module, "0000000a\tsim-ai\tboot::f\tunproved\n"},
		{"missing folder column", sig, "actor\tsim-ai\tsimulation\tfact\n", owner},
	} {
		t.Run(tc.name, func(t *testing.T) {
			if got, err := placementFixture(t, tc.signatures, tc.modules, tc.native); err == nil || got != nil {
				t.Fatalf("got %#v, %v", got, err)
			}
		})
	}
}

func TestCleanPointerResults(t *testing.T) {
	got, err := placementFixture(t,
		"00000001\tmail\tm\tchar const * __stdcall sender(struct message const *)\n"+
			"00000002\tmail\tn\tbool __stdcall present(struct message const *)\n"+
			"00000003\tmail\to\tpublic: struct Message & __thiscall Inbox::first(void)\n",
		"mail\tsim-net\tsimulation\tfact\tonline\n", "")
	if err != nil {
		t.Fatal(err)
	}
	if !got["00000001"].PointerResult || got["00000002"].PointerResult || !got["00000003"].PointerResult {
		t.Fatalf("incorrect pointer return classification: %#v", got)
	}
}

func TestScalarResultFromSymbols(t *testing.T) {
	for declaration, want := range map[string]string{
		"short __stdcall select_list":                     "i16",
		"long __stdcall sort_layer":                       "i32",
		"public: static unsigned long __cdecl C::convert": "u32",
		"private: virtual bool __thiscall C::enabled":     "bool",
		"unsigned short __fastcall size":                  "u16",
		"short * __stdcall find":                          "",
		"enum item __stdcall item":                        "",
	} {
		if got := scalarResult(declaration); got != want {
			t.Errorf("%s: got %q, want %q", declaration, got, want)
		}
	}
}

func TestPlaceCopies(t *testing.T) {
	dir := t.TempDir()
	allowed := map[string]bool{"00012000": true, "00012001": true, "00012002": true}
	places := map[string]cleanPlace{"00012000": {Crate: "sim-ai", Folder: "actor"}, "00012002": {Crate: "other", Existing: "other::method"}}
	if placeCopies(dir, allowed, places) == nil {
		t.Fatal("missing analysis accepted")
	}
	for _, parent := range []string{"00012002", "00012003", "00012000"} {
		data := copiesHeader + "\n00012002\tinner\t00012001\tmiddle\t1\n00012001\tmiddle\t" + parent + "\touter\t2\n"
		if err := os.WriteFile(filepath.Join(dir, "entry-copies.tsv"), []byte(data), 0600); err != nil {
			t.Fatal(err)
		}
		err := placeCopies(dir, allowed, places)
		if (err == nil) != (parent == "00012000") {
			t.Fatalf("parent %s: %v", parent, err)
		}
	}
	p := places["00012002"]
	if p.Container != "00012000" || p.Crate != "sim-ai" || p.Folder != "actor" || p.Existing != "other::method" || len(allowed) != 3 {
		t.Fatal(p)
	}
}
