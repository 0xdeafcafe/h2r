package main

import (
	"slices"
	"strings"
	"testing"
)

// door calls code, hooked and shared. A table holds worker, which only
// code reaches, and beside; far is in another table. Rust hooks hooked. other also calls shared.
func impactFixture() *lift {
	l := &lift{
		inv:     &Inventory{Methods: map[string]*Method{}},
		calls:   map[string][]string{"door": {"code", "hooked", "shared"}, "code": {"worker"}, "worker": {"helper", "code"}, "other": {"shared"}},
		callers: map[string][]string{},
		stored:  map[string][]string{"worker": {"1000"}, "beside": {"1030", "1060"}, "far": {"2000"}},
		rust:    map[string]bool{"door": true, "hooked": true},
		found:   map[string]bool{"other": true},
	}
	for from, callees := range l.calls {
		for _, callee := range callees {
			l.callers[callee] = append(l.callers[callee], from)
		}
	}
	for _, name := range []string{"door", "code", "worker", "helper", "hooked", "shared", "other", "beside", "far"} {
		l.inv.Methods[name] = &Method{Entry: name, Bytes: 10}
	}
	return l
}

func TestImpact(t *testing.T) {
	var out strings.Builder
	l := impactFixture()
	l.calls["worker"] = []string{"helper"}
	l.callers["code"] = []string{"door"}
	if err := l.impact(&out, []string{"door"}); err != nil {
		t.Fatal(err)
	}
	want := strings.Fields(`removed: 2 functions, 20 bytes code 10 door 10
		held by something other than a call: 4 functions, 40 bytes
		beside 10 [data at 1030 1060] helper 10 hooked 10 [Rust call or hook] worker 10 [data at 1000]`)
	if got := strings.Fields(out.String()); !slices.Equal(got, want) {
		t.Fatalf("got:\n%s", out.String())
	}
	if l.impact(&out, []string{"absent"}) == nil {
		t.Fatal("an unknown entry was accepted")
	}
}

func TestRankCountsLoops(t *testing.T) {
	var out strings.Builder
	impactFixture().rank(&out, 1)
	if !strings.Contains(out.String(), "door\t10\t5\t50\t") {
		t.Fatalf("got:\n%s", out.String())
	}
}
