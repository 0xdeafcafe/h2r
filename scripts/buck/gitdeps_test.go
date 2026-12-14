package main

import (
	"strings"
	"testing"
)

func TestNormalizeGitRules(t *testing.T) {
	// The URL-only name from the CI generator and the revision-qualified
	// name from Reindeer #118 for the same pinned Terminal Decline checkout.
	const legacy = "terminal-decline-81b5d8aff0d8c2b1"
	const current = "terminal-decline-b7d59305631c9121"
	const rules = `git_fetch(
    name = "ROOT.git",
    repo = "https://github.com/0xdeafcafe/terminal-decline",
    rev = "266927935de5af0205e710078cbb9f81bc571e95",
    visibility = [],
)

cargo.rust_library(
    srcs = [":ROOT.git"],
    crate_root = "ROOT/vendor/vte/src/lib.rs",
    env = {
        "CARGO_MANIFEST_DIR": "ROOT",
    },
)

cargo.rust_library(
    srcs = [":ROOT.git"],
    crate_root = "ROOT/crates/term-core/src/lib.rs",
    env = {
        "CARGO_MANIFEST_DIR": "ROOT",
    },
)

cargo.rust_library(
    crate_root = "other.crate/nested/src/lib.rs",
    env = {
        "CARGO_MANIFEST_DIR": "other.crate",
    },
)
`
	want := strings.Replace(rules, `"ROOT",`, `"ROOT/vendor/vte",`, 1)
	want = strings.Replace(want, `"ROOT",`, `"ROOT/crates/term-core",`, 1)
	want = strings.ReplaceAll(want, "ROOT", current)
	for _, in := range []string{strings.ReplaceAll(rules, "ROOT", legacy), strings.ReplaceAll(rules, "ROOT", current), want} {
		if got := normalizeGitRules(in); got != want {
			t.Errorf("unexpected generated rules:\n%s", got)
		}
	}
}
