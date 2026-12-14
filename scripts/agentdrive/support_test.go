package main

import (
	"encoding/json"
	"strings"
	"testing"
	"time"
)

func decode(t *testing.T, s string) any {
	t.Helper()
	var v any
	if err := json.Unmarshal([]byte(s), &v); err != nil {
		t.Fatal(err)
	}
	return v
}

func TestGetOptTruthy(t *testing.T) {
	v := decode(t, `{"a":{"b":[1,2,{"c":"x"}]},"n":null,"z":0}`)
	if get(v, "a", "b", 2, "c") != "x" || get(v, "a", "b", -1, "c") != "x" {
		t.Fatal("get")
	}
	if opt(v, "a", "q", "r") != nil || opt(v, "n", "k") != nil {
		t.Fatal("opt")
	}
	if err := try(func() { get(v, "missing") }); err == nil || !strings.Contains(err.Error(), "KeyError") {
		t.Fatalf("want KeyError, got %v", err)
	}
	if truthy(nil) || truthy(0.0) || truthy("") || truthy(Arr{}) || !truthy(Arr{0.0}) || !truthy(1.5) {
		t.Fatal("truthy")
	}
}

func TestTryOnlyCatchesFailure(t *testing.T) {
	defer func() {
		if recover() == nil {
			t.Fatal("a non-Failure panic must pass through")
		}
	}()
	_ = try(func() { panic("bug") })
}

func TestMath(t *testing.T) {
	if d := dist([]float64{0, 0}, []float64{3, 4}); d != 5 {
		t.Fatal(d)
	}
	if err := try(func() { dist([]float64{1}, []float64{1, 2}) }); err == nil {
		t.Fatal("dist of unequal lengths must fail")
	}
	q, r := divmod(2.5, 1)
	if q != 2 || r != 0.5 {
		t.Fatal(q, r)
	}
	if hexInt("0x1F") != 31 || hexInt("ff") != 255 {
		t.Fatal("hexInt")
	}
	if oneLine("a \n b\t c") != "a b c" {
		t.Fatal("oneLine")
	}
}

func TestAgentCallerCommandLine(t *testing.T) {
	var got []string
	runCommand = func(d time.Duration, name string, args ...string) (string, string, error) {
		got = append([]string{name}, args...)
		return `{"ok":true}`, "", nil
	}
	call := agentCaller("h2x", "/s.sock", 60, nil)
	r := call("session.wait", Obj{"timeout_ms": 120000.0})
	if r["ok"] != true {
		t.Fatal(r)
	}
	want := `h2x agent --socket /s.sock --timeout 130 session.wait {"timeout_ms":120000}`
	if strings.Join(got, " ") != want {
		t.Fatalf("got %q want %q", strings.Join(got, " "), want)
	}
	runCommand = func(time.Duration, string, ...string) (string, string, error) {
		return "", "boom\n", errString("exit 1")
	}
	err := try(func() { call("x", nil) })
	if err == nil || err.Error() != "x: boom" {
		t.Fatal(err)
	}
}

type errString string

func (e errString) Error() string { return string(e) }

func TestRpcTimeoutIsNotAParam(t *testing.T) {
	var got []string
	runCommand = func(d time.Duration, name string, args ...string) (string, string, error) {
		got = args
		return `{}`, "", nil
	}
	call := agentCaller("h2", "", 230, nil)
	call("x", Obj{"a": 1.0, "rpc_timeout": 5.0})
	if strings.Join(got, " ") != `agent --timeout 5 x {"a":1}` {
		t.Fatal(strings.Join(got, " "))
	}
}
