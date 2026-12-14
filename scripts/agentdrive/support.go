package main

import (
	"encoding/json"
	"fmt"
	"io"
	"math"
	"os"
	"os/exec"
	"path/filepath"
	"strconv"
	"strings"
	"time"
)

// The scripts this program replaces were Python over JSON replies: dicts,
// lists, floats and exceptions. The port keeps that shape. A reply is a
// decoded JSON value (Obj, Arr, float64, string, bool, nil); a failed call
// or a failed check panics with *Failure, which try() and the case loop
// turn back into an error line. That keeps the ported checks a line-for-line
// match of the originals.

// Obj and Arr are decoded JSON objects and arrays.
type Obj = map[string]any
type Arr = []any

// Call is one agent API call: the result object. It panics with *Failure
// when the call fails (the Python RuntimeError).
type Call func(method string, params Obj) Obj

// Failure is a failed call or check (Python's RuntimeError, ValueError and
// KeyError).
type Failure struct{ Msg string }

func (f *Failure) Error() string { return f.Msg }

// fail panics with a Failure (raise ValueError(...)).
func fail(format string, a ...any) {
	panic(&Failure{Msg: fmt.Sprintf(format, a...)})
}

// try runs fn and returns the Failure it panicked with, or nil. Other
// panics (bugs) pass through.
func try(fn func()) (err error) {
	defer func() {
		if r := recover(); r != nil {
			if f, ok := r.(*Failure); ok {
				err = f
				return
			}
			panic(r)
		}
	}()
	fn()
	return nil
}

// oneLine collapses whitespace, as `' '.join(str(error).split())`.
func oneLine(s string) string { return strings.Join(strings.Fields(s), " ") }

// repr is a value as compact JSON, for messages.
func repr(x any) string {
	b, err := json.Marshal(x)
	if err != nil {
		return fmt.Sprint(x)
	}
	return string(b)
}

// get walks keys (string) and indexes (int) and fails like a KeyError,
// IndexError or TypeError when the path is not there.
func get(x any, path ...any) any {
	for _, p := range path {
		switch k := p.(type) {
		case string:
			m, ok := x.(Obj)
			if !ok {
				fail("TypeError: %s of %s", k, repr(x))
			}
			v, ok := m[k]
			if !ok {
				fail("KeyError: %s", k)
			}
			x = v
		case int:
			a, ok := x.(Arr)
			if !ok {
				fail("TypeError: index %d of %s", k, repr(x))
			}
			if k < 0 {
				k += len(a)
			}
			if k < 0 || k >= len(a) {
				fail("IndexError: %d", k)
			}
			x = a[k]
		default:
			fail("bad path element %v", p)
		}
	}
	return x
}

// opt is get with .get semantics: nil when a key or index is missing or
// the value on the way is not a container.
func opt(x any, path ...any) any {
	for _, p := range path {
		switch k := p.(type) {
		case string:
			m, ok := x.(Obj)
			if !ok {
				return nil
			}
			x = m[k]
		case int:
			a, ok := x.(Arr)
			if !ok {
				return nil
			}
			if k < 0 {
				k += len(a)
			}
			if k < 0 || k >= len(a) {
				return nil
			}
			x = a[k]
		}
	}
	return x
}

// has is `key in x` for an object.
func has(x any, key string) bool {
	m, ok := x.(Obj)
	if !ok {
		return false
	}
	_, ok = m[key]
	return ok
}

func asObj(x any) Obj {
	m, ok := x.(Obj)
	if !ok {
		fail("TypeError: expected an object, got %s", repr(x))
	}
	return m
}

func asArr(x any) Arr {
	a, ok := x.(Arr)
	if !ok {
		fail("TypeError: expected a list, got %s", repr(x))
	}
	return a
}

// num is a number (JSON numbers decode as float64; ints and bools pass).
func num(x any) float64 {
	switch v := x.(type) {
	case float64:
		return v
	case int:
		return float64(v)
	case int64:
		return float64(v)
	case bool:
		if v {
			return 1
		}
		return 0
	}
	fail("TypeError: expected a number, got %s", repr(x))
	return 0
}

func isNum(x any) bool {
	switch x.(type) {
	case float64, int, int64:
		return true
	}
	return false
}

func intv(x any) int { return int(num(x)) }

func str(x any) string {
	s, ok := x.(string)
	if !ok {
		fail("TypeError: expected a string, got %s", repr(x))
	}
	return s
}

// strOr is a string, or "" for nil or a non-string (`x or ""`).
func strOr(x any) string {
	s, _ := x.(string)
	return s
}

// truthy is Python truthiness: not None, False, 0, "", [] or {}.
func truthy(x any) bool {
	switch v := x.(type) {
	case nil:
		return false
	case bool:
		return v
	case float64:
		return v != 0
	case int:
		return v != 0
	case string:
		return v != ""
	case Arr:
		return len(v) > 0
	case Obj:
		return len(v) > 0
	}
	return true
}

// vec is a list of numbers.
func vec(x any) []float64 {
	a := asArr(x)
	out := make([]float64, len(a))
	for i, v := range a {
		out[i] = num(v)
	}
	return out
}

// vecs is a list of vectors.
func vecs(x any) [][]float64 {
	a := asArr(x)
	out := make([][]float64, len(a))
	for i, v := range a {
		out[i] = vec(v)
	}
	return out
}

// floats turns Go floats into a JSON list value.
func floats(v ...float64) Arr {
	out := make(Arr, len(v))
	for i, f := range v {
		out[i] = f
	}
	return out
}

// dist is math.dist: it fails when the lengths differ.
func dist(a, b []float64) float64 {
	if len(a) != len(b) {
		fail("ValueError: both points must have the same number of dimensions")
	}
	s := 0.0
	for i := range a {
		d := a[i] - b[i]
		s += d * d
	}
	return math.Sqrt(s)
}

func allFinite(v []float64) bool {
	for _, f := range v {
		if math.IsNaN(f) || math.IsInf(f, 0) {
			return false
		}
	}
	return true
}

func finite(f float64) bool { return !math.IsNaN(f) && !math.IsInf(f, 0) }

// divmod is Python's divmod for floats: floor quotient and remainder.
func divmod(a, b float64) (float64, float64) {
	q := math.Floor(a / b)
	return q, a - q*b
}

// hexInt parses "0x1f" or "1f" (Python int(s, 16)).
func hexInt(x any) int64 {
	s := strings.TrimPrefix(strings.TrimPrefix(strings.ToLower(str(x)), "0x"), "0X")
	n, err := strconv.ParseInt(s, 16, 64)
	if err != nil {
		fail("ValueError: invalid hex id %q", s)
	}
	return n
}

// writeJSON writes v as JSON and a newline. indent is the Python indent=2
// form; otherwise one compact line. Object keys come out sorted.
func writeJSON(path string, v any, indent bool) {
	var b []byte
	var err error
	if indent {
		b, err = json.MarshalIndent(v, "", "  ")
	} else {
		b, err = json.Marshal(v)
	}
	if err != nil {
		fail("encode %s: %v", path, err)
	}
	if err := os.WriteFile(path, append(b, '\n'), 0o644); err != nil {
		fail("write %s: %v", path, err)
	}
}

// copyFile is shutil.copyfile.
func copyFile(src, dst string) {
	in, err := os.Open(src)
	if err != nil {
		fail("copy %s: %v", src, err)
	}
	defer in.Close()
	out, err := os.Create(dst)
	if err != nil {
		fail("copy to %s: %v", dst, err)
	}
	if _, err := io.Copy(out, in); err != nil {
		out.Close()
		fail("copy to %s: %v", dst, err)
	}
	if err := out.Close(); err != nil {
		fail("copy to %s: %v", dst, err)
	}
}

// join is filepath.Join, for brevity in the ports.
func join(p ...string) string { return filepath.Join(p...) }

// h2Binary is the h2 executable: $H2_BIN, else "h2".
func h2Binary(override string) string {
	if override != "" {
		return override
	}
	if v := os.Getenv("H2_BIN"); v != "" {
		return v
	}
	return "h2"
}

// runCommand is exec with a hard deadline; the tests replace it.
var runCommand = func(timeout time.Duration, name string, args ...string) (string, string, error) {
	cmd := exec.Command(name, args...)
	var out, errb strings.Builder
	cmd.Stdout, cmd.Stderr = &out, &errb
	if err := cmd.Start(); err != nil {
		return "", "", err
	}
	done := make(chan error, 1)
	go func() { done <- cmd.Wait() }()
	select {
	case err := <-done:
		return out.String(), errb.String(), err
	case <-time.After(timeout):
		_ = cmd.Process.Kill()
		<-done
		return out.String(), errb.String(), fmt.Errorf("timed out after %s", timeout)
	}
}

// agentCaller calls `h2 agent [--socket S] --timeout N method params`, the
// same command line an agent types. socket may be empty (the default
// endpoint). timeout is the CLI's own deadline in seconds; a call's
// "timeout_ms" param raises it, as the Python scripts did when they passed
// only a bigger timeout. adjust may rewrite a call's params first.
func agentCaller(h2, socket string, timeout int, adjust func(method string, params Obj) Obj) Call {
	return agentCallerOpts(h2, socket, timeout, adjust, false)
}

// agentCallerOpts is agentCaller; with tolerant a reply that is not JSON
// comes back as {"raw": text} instead of failing.
func agentCallerOpts(h2, socket string, timeout int, adjust func(method string, params Obj) Obj, tolerant bool) Call {
	return func(method string, params Obj) Obj {
		if params == nil {
			params = Obj{}
		}
		if adjust != nil {
			params = adjust(method, params)
		}
		t := timeout
		if ms, ok := params["timeout_ms"]; ok && isNum(ms) {
			if need := int(math.Ceil(num(ms)/1000)) + 10; need > t {
				t = need
			}
		}
		// "rpc_timeout" is not a game parameter: it is the CLI deadline for
		// this call alone (the Python scripts' rpc_timeout keyword).
		if rt, ok := params["rpc_timeout"]; ok {
			clean := Obj{}
			for k, v := range params {
				if k != "rpc_timeout" {
					clean[k] = v
				}
			}
			params = clean
			if isNum(rt) && num(rt) > 0 {
				t = int(num(rt))
			}
		}
		body, err := json.Marshal(params)
		if err != nil {
			fail("%s: %v", method, err)
		}
		args := []string{"agent"}
		if socket != "" {
			args = append(args, "--socket", socket)
		}
		args = append(args, "--timeout", strconv.Itoa(t), method, string(body))
		stdout, stderr, err := runCommand(time.Duration(t+5)*time.Second, h2Binary(h2), args...)
		if err != nil {
			msg := strings.TrimSpace(stderr)
			if msg == "" {
				msg = strings.TrimSpace(stdout)
			}
			if msg == "" {
				msg = err.Error()
			}
			fail("%s: %s", method, msg)
		}
		if tolerant {
			var v any
			if json.Unmarshal([]byte(stdout), &v) != nil {
				return Obj{"raw": stdout}
			}
		}
		return decodeReply(method, stdout)
	}
}

// decodeReply decodes a reply. The agent returns an object; anything else
// (a list) is returned under "tags"-style callers' own handling via
// decodeAny, so here a non-object is wrapped as {"_": value}.
func decodeReply(method, text string) Obj {
	var v any
	if err := json.Unmarshal([]byte(text), &v); err != nil {
		fail("%s: bad reply: %v", method, err)
	}
	if m, ok := v.(Obj); ok {
		return m
	}
	return Obj{"_": v}
}

// Ticks is `session.wait` for n more ticks.
func waitTicks(call Call, n int, timeoutMs int) Obj {
	return call("session.wait", Obj{"until": Obj{"ticks": n}, "timeout_ms": timeoutMs})
}

// sleepMs sleeps.
func sleepMs(ms int) { time.Sleep(time.Duration(ms) * time.Millisecond) }

// waitFor polls check every 250 ms until it returns a truthy value or the
// deadline passes (the Python wait()); it fails "Timed out waiting for X".
func waitFor(description string, seconds float64, check func() any) any {
	deadline := time.Now().Add(time.Duration(seconds * float64(time.Second)))
	for time.Now().Before(deadline) {
		if v := check(); truthy(v) {
			return v
		}
		sleepMs(250)
	}
	fail("Timed out waiting for %s", description)
	return nil
}
