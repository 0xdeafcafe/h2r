package main

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// Use the actual graph tests. A single expected-family row cannot exercise
// the order in which the image test restores native callers and callees.
func wireBootSources(t *testing.T) (string, map[string]string) {
	t.Helper()
	dir := t.TempDir()
	original := make(map[string]string)
	for _, rel := range []string{"Cargo.toml", "src/lib.rs", "src/registration/tests.rs", "src/registration/prune_check.rs"} {
		b, err := os.ReadFile(filepath.Join("../../crates/apps/boot", rel))
		if err != nil {
			t.Fatal(err)
		}
		path := filepath.Join(dir, rel)
		if err := os.MkdirAll(filepath.Dir(path), 0700); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(path, b, 0600); err != nil {
			t.Fatal(err)
		}
		original[rel] = string(b)
	}
	return dir, original
}

func TestWireBootGraphReplay(t *testing.T) {
	dir, original := wireBootSources(t)
	const tests = "src/registration/tests.rs"
	const audio = "src/registration/prune_check.rs"
	const code = "// generated family\n"
	if err := wire(dir, "/export/with spaces", code, 4096, 1234567); err != nil {
		t.Fatal(err)
	}
	read := func(rel string) string {
		t.Helper()
		b, err := os.ReadFile(filepath.Join(dir, rel))
		if err != nil {
			t.Fatal(err)
		}
		return string(b)
	}
	if read("src/oxidised_boundary.rs") != code {
		t.Fatal("generated source changed")
	}
	for rel, fragments := range map[string][]string{
		"Cargo.toml": {`oxidised = { path = "/export/with spaces" }`, `callback-tests = { path = "../../runtime/callback-tests" }`},
		"src/lib.rs": {"mod oxidised_boundary;", "native_callbacks(&oxidised_boundary::FAMILY)"},
		tests: {
			`("host:oxidised", 4096, 1234567),`,
			"assert_eq!(removed, addresses.into_iter().collect());",
			"assert_eq!(removed.iter().map(|pc| after.dropped[pc].bytes).sum::<u32>(), bytes);",
			"plan.calls = super::profiles::profile_calls(&super::profiles::profile_plans());",
			"plan.calls.extend(targets.filter(|pc| !plan.entries.contains_key(pc)));",
		},
		audio: {
			"c.keep.dropped.contains_key(&pc) && available.insert(pc)",
			"assert_eq!(available, baseline.keep_graph(c.x, &c.graph).keep.kept);",
			"available.contains(&entry)", "available.contains(&next)",
		},
	} {
		src := read(rel)
		for _, fragment := range fragments {
			if strings.Count(src, fragment) != 1 {
				t.Errorf("%s: expected exactly one %q", rel, fragment)
			}
		}
	}
	src := read(tests)
	pos := 0
	for _, anchor := range []string{
		"crate::install_table_callbacks(&mut dispatch, &xbe, &roots)",
		"let mut after = plan.keep_graph", "families.remove(index)", "restore_oxidised(&mut plan)",
		"assert!(new.is_subset(&old));", "assert_eq!(removed, addresses.into_iter().collect());",
		"after = before;", "let link = super::profiles::XNET_LINK_STATUS;",
		"families.pop()", "fn the_base_displacement_rule_drops_only_the_named_functions()",
		"restore_oxidised(&mut replaced)", "let cut = |rule: bool| {", "fn numbers_inside_the_configuration_insert_do_not_keep_it()",
		"restore_oxidised(&mut plan)", "let all = numbers.len();",
	} {
		at := strings.Index(src[pos:], anchor)
		if at < 0 {
			t.Fatalf("missing or out of order: %s", anchor)
		}
		pos += at + len(anchor)
	}
	// The entire original replay, including the absent/added exceptions,
	// remains byte-for-byte identical after the overlay has been restored.
	const start = "    // Restore only the section-based treatment"
	const end = "    assert!(differences.is_empty()"
	_, replay, ok := strings.Cut(original[tests], start)
	body, _, complete := strings.Cut(replay, end)
	if !ok || !complete || !strings.Contains(src, start+body+end) {
		t.Fatal("changed the original exact graph replays")
	}
}

func TestWireRejectsGraphDriftBeforeWriting(t *testing.T) {
	dir, original := wireBootSources(t)
	const rel = "src/registration/tests.rs"
	original[rel] = strings.ReplaceAll(original[rel], "let mut after = plan.keep_graph", "let mut changed = plan.keep_graph")
	if err := os.WriteFile(filepath.Join(dir, rel), []byte(original[rel]), 0600); err != nil {
		t.Fatal(err)
	}
	if err := wire(dir, "/export", "generated", 2, 20); err == nil || !strings.Contains(err.Error(), rel) {
		t.Fatalf("expected a registration source error, got %v", err)
	}
	for name, want := range original {
		if got, err := os.ReadFile(filepath.Join(dir, name)); err != nil || string(got) != want {
			t.Errorf("changed %s on refusal: %v", name, err)
		}
	}
	if _, err := os.Stat(filepath.Join(dir, "src/oxidised_boundary.rs")); !os.IsNotExist(err) {
		t.Fatalf("unexpected generated module on refusal: %v", err)
	}
}
