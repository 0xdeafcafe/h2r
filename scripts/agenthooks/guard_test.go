package main

import (
	"strings"
	"testing"
)

func TestGuard(t *testing.T) {
	blocked := []string{
		"cargo test -p game",
		"cd x && cargo test -q -p cli --bin h2 lab::",
		"cargo +nightly test",
		"cargo nextest run -p bots",
		"cargo install -q --path crates/apps/cli --locked",
		"cargo install --locked --path crates/apps/h2-tools",
		"RUSTC_WRAPPER= cargo build",
		"export CARGO_TARGET_DIR=/tmp/t; cargo check",
		"SCCACHE_DIR=x cargo check",
	}
	allowed := []string{
		"cargo xtask test -p game -p bots",
		"cargo xtask test",
		"cargo h2 play disc/halo2.iso",
		"cargo h2-tools firefight kit beavercreek",
		"H2_OPT=2 H2_OBJ_CACHE=~/Library/Caches/h2recomp/obj cargo h2 build d",
		"cargo check -p game --tests",
		"cargo clippy -q -p game --all-targets -- -D warnings",
		"git log --oneline -3",
		"grep -n 'cargo test' docs/dev/build-speed.md",
	}
	for _, c := range blocked {
		if guardCheck(c) == "" {
			t.Errorf("should block: %s", c)
		}
	}
	for _, c := range allowed {
		if r := guardCheck(c); r != "" {
			t.Errorf("should allow: %s (%s)", c, r)
		}
	}
	if r := guardCheck("SCCACHE_DIR=x cargo check"); !strings.Contains(r, "don't set SCCACHE_DIR") {
		t.Errorf("reason names the variable: %s", r)
	}
}

func TestGuardWorktree(t *testing.T) {
	for _, c := range []struct{ cmd, cwd, want string }{
		{"cargo check -p a", "/w", "/w"},
		{"cd /x/y && cargo check", "/w", "/x/y"},
		{"cd sub; cargo check", "/w", "/w/sub"},
	} {
		if got := worktreeDir(c.cmd, c.cwd); got != c.want {
			t.Errorf("worktreeDir(%q) = %q, want %q", c.cmd, got, c.want)
		}
	}
	if !cargoRe.MatchString("nice -n 10 cargo check -q") || cargoRe.MatchString("rg cargo-guard docs") {
		t.Error("cargo detection")
	}
}

func TestGuardHook(t *testing.T) {
	var out strings.Builder
	if code := runCargoGuard(strings.NewReader(`{"tool_input":{"command":"cargo test"}}`), &out); code != 2 || !strings.Contains(out.String(), "cargo xtask test") {
		t.Errorf("code %d out %q", code, out.String())
	}
	if code := runCargoGuard(strings.NewReader(`not json`), &out); code != 0 {
		t.Errorf("bad input must pass, got %d", code)
	}
	if code := runCargoGuard(strings.NewReader(`{"tool_input":{"command":"ls"}}`), &out); code != 0 {
		t.Errorf("ls must pass, got %d", code)
	}
}

func TestPruneBuildDetection(t *testing.T) {
	yes := []string{"cargo check -p a", "cd x && cargo build", "H2_OPT=2 h2 build disc", "/usr/local/bin/h2 emit x"}
	no := []string{"git status", "cargo xtask prune", "scripts/prune-target-after .", "scripts/cargo-after build", "h2 run x"}
	yes = append(yes, "scripts/agent-build h2 build disc", "scripts/agent-build cargo check && cargo build")
	no = append(no, "scripts/agent-build cargo check", "cd lane && ./scripts/agent-build cargo xtask test --dry-run")
	for _, c := range yes {
		if !isBuild(c) {
			t.Errorf("build: %s", c)
		}
	}
	for _, c := range no {
		if isBuild(c) {
			t.Errorf("not a build: %s", c)
		}
	}
}
