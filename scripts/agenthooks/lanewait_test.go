package main

import (
	"strings"
	"testing"
)

func bash(cmd string, background bool) map[string]any {
	in := map[string]any{"command": cmd}
	if background {
		in["run_in_background"] = true
	}
	return map[string]any{"tool_name": "Bash", "tool_input": in, "agent_id": "a1"}
}

func TestLaneRefuses(t *testing.T) {
	refused := []string{
		"sleep 5",
		"while true; do ls; done",
		"until false; do :; done",
		"rush watch x",
		"cargo build -p a",
		"cargo test",
		"cargo xtask test -p a",
		"cargo check",
		"cargo check -p a; cargo build",
		"cargo check -p a\ncargo build",
		"h2 run x",
		"make",
		"cd x && h2 build disc",
		"FOO=1 rtk proxy cargo run",
	}
	allowed := []string{
		"cargo check -p game --tests",
		"cargo check -p a -p b --all-features",
		"cd crates/x && cargo check -p a 2>&1 | tail -20",
		"CARGO_MAKEFLAGS=--jobserver-auth=fifo:/x nice -n 10 cargo check -p a -q",
		"git commit -m 'wait for it, sleep well'",
		"cat > f <<'EOF'\nsleep 1\nEOF",
		"ls",
		`echo "cargo build"`,
	}
	for _, c := range refused {
		if !laneRefuses(bash(c, false)) {
			t.Errorf("should refuse: %q", c)
		}
	}
	for _, c := range allowed {
		if laneRefuses(bash(c, false)) {
			t.Errorf("should allow: %q", c)
		}
	}
	if !laneRefuses(bash("ls", true)) {
		t.Error("background refused")
	}
}

func TestLaneOnly(t *testing.T) {
	main := map[string]any{"tool_name": "Bash", "tool_input": map[string]any{"command": "cargo build"}}
	if laneRefuses(main) {
		t.Error("a main session is never a lane")
	}
	for _, tool := range []string{"Monitor", "ScheduleWakeup", "TaskOutput"} {
		if !laneRefuses(map[string]any{"tool_name": tool, "agent_type": "general-purpose"}) {
			t.Errorf("%s refused in a lane", tool)
		}
		if laneRefuses(map[string]any{"tool_name": tool}) {
			t.Errorf("%s fine in main", tool)
		}
	}
	var out strings.Builder
	if code := runLaneNoWait(strings.NewReader(`{"tool_name":"Monitor","agent_id":"x"}`), &out); code != 2 || !strings.HasPrefix(out.String(), "refused: lanes never wait") {
		t.Errorf("code %d %q", code, out.String())
	}
}
