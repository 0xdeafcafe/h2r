package main

import (
	"bytes"
	"encoding/json"
	"strings"
	"testing"
)

const (
	f = "--jobserver-auth=fifo:/p/lane"
	n = " nice -n 10 "
)

func TestEachCargoCommandGetsThePool(t *testing.T) {
	cases := map[string]string{
		"cargo check -p a":                                          "CARGO_MAKEFLAGS=" + f + n + "rtk cargo check -p a",
		"cd x && cargo check -p a 2>&1 | tail -5":                   "cd x && CARGO_MAKEFLAGS=" + f + n + "rtk cargo check -p a 2>&1 | tail -5",
		"cargo xtask test -p a -E 'x'":                              "CARGO_MAKEFLAGS=" + f + n + "cargo xtask test -p a -E 'x'",
		"H2_OPT=2 h2 build --out d":                                 "CARGO_MAKEFLAGS=" + f + " H2_OPT=2" + n + "h2 build --out d",
		"H2_AGENT=s h2 play x":                                      "CARGO_MAKEFLAGS=" + f + " H2_AGENT=s h2 play x",
		"cargo h2 play x":                                           "CARGO_MAKEFLAGS=" + f + " cargo h2 play x",
		"H2_TIER=fast rtk proxy cargo xtask test -p a; cargo check": "CARGO_MAKEFLAGS=" + f + " H2_TIER=fast" + n + "rtk proxy cargo xtask test -p a; CARGO_MAKEFLAGS=" + f + n + "rtk cargo check",
	}
	for in, want := range cases {
		got, ok := withPool(in, f)
		if !ok || got != want {
			t.Errorf("withPool(%q) = %q, %v; want %q", in, got, ok, want)
		}
	}
}

func TestTextAndOtherCommandsAreLeftAlone(t *testing.T) {
	for _, in := range []string{
		"git commit -m 'run; cargo check'",
		`echo "a && cargo b"`,
		"cat > f <<EOF\ncargo check\nEOF",
		"ls cargo",
		"h2x build",
		"CARGO_MAKEFLAGS=x cargo check",
	} {
		if got, ok := withPool(in, f); ok {
			t.Errorf("withPool(%q) changed it to %q", in, got)
		}
	}
	if _, ok := withPool("cargo check", ""); ok {
		t.Error("a down pool changed the command")
	}
}

func TestLanesAndTheCoordinatorGetTheirPools(t *testing.T) {
	cases := []struct {
		e    event
		want string
	}{
		{event{AgentID: "a", Cwd: "/r"}, "lane"},
		{event{Cwd: "/r/.claude/worktrees/agent-x/crates"}, "lane"},
		{event{Cwd: "/r/.claude/worktrees/coord-integ"}, "batch"},
		{event{Cwd: "/r"}, "batch"},
	}
	for _, c := range cases {
		if got := pool(c.e); got != c.want {
			t.Errorf("pool(%+v) = %s; want %s", c.e, got, c.want)
		}
	}
}

func TestTheHookKeepsTheOtherInputs(t *testing.T) {
	t.Setenv("H2_CACHE_DIR", t.TempDir())
	in := `{"cwd":"/r","tool_input":{"command":"cargo check","timeout":5}}`
	var out bytes.Buffer
	if err := hook(strings.NewReader(in), &out); err != nil {
		t.Fatal(err)
	}
	// No daemon in the temp cache: the hook leaves the command alone.
	if out.Len() != 0 {
		t.Fatalf("hook wrote %q with the pool down", out.String())
	}
	var e event
	if err := json.Unmarshal([]byte(in), &e); err != nil || e.ToolInput["timeout"] == nil {
		t.Fatal("fixture")
	}
}
