package main

import (
	"encoding/json"
	"fmt"
	"math"
	"os"
	"reflect"
	"strconv"
	"strings"
)

// A path into an answer: `.controls[0].id`, `.items[-1]` the last,
// `.items[name=warthog].id` the first whose name is that, `[name~wart]`
// whose name holds it, `.items.#` how many, `.` the whole answer.

// cutPath takes the path off the front of a want line. Blanks count inside
// brackets only.
func cutPath(s string) (path, rest string) {
	depth := 0
	for i, r := range s {
		switch {
		case r == '[':
			depth++
		case r == ']':
			depth--
		case r == ' ' && depth == 0:
			return s[:i], strings.TrimSpace(s[i:])
		}
	}
	return s, ""
}

func checkPath(p string) error {
	_, err := parts(p)
	return err
}

// closing is where the bracket that s starts with ends: what a place is
// matched against may have brackets of its own ([path=a[0].b]).
func closing(s string) int {
	depth := 0
	for i, c := range s {
		switch c {
		case '[':
			depth++
		case ']':
			if depth--; depth == 0 {
				return i
			}
		}
	}
	return -1
}

func parts(p string) ([]string, error) {
	if p == "" || (p[0] != '.' && p[0] != '[') {
		return nil, fmt.Errorf("a path starts with a dot: %q", p)
	}
	var out []string
	for i := 0; i < len(p); {
		switch p[i] {
		case '.':
			j := i + 1
			for j < len(p) && p[j] != '.' && p[j] != '[' {
				j++
			}
			if j > i+1 {
				out = append(out, p[i+1:j])
			}
			i = j
		case '[':
			j := closing(p[i:])
			if j < 0 {
				return nil, fmt.Errorf("no ] in %q", p)
			}
			out = append(out, p[i:i+j])
			i += j + 1
		default:
			return nil, fmt.Errorf("path %q", p)
		}
	}
	return out, nil
}

func look(v any, path string) (any, error) {
	ps, err := parts(path)
	if err != nil {
		return nil, err
	}
	for _, p := range ps {
		switch {
		case p == "#":
			switch t := v.(type) {
			case []any:
				v = float64(len(t))
			case map[string]any:
				v = float64(len(t))
			case string:
				v = float64(len(t))
			case nil:
				v = 0.0
			default:
				return nil, fmt.Errorf("%s: nothing to count", path)
			}
		case p[0] == '[':
			list, ok := v.([]any)
			if !ok {
				return nil, fmt.Errorf("%s: not a list at %s]", path, p)
			}
			in := p[1:]
			if n, err := strconv.Atoi(in); err == nil {
				if n < 0 {
					n += len(list)
				}
				if n < 0 || n >= len(list) {
					return nil, fmt.Errorf("%s: only %d in the list", path, len(list))
				}
				v = list[n]
				continue
			}
			at := strings.IndexAny(in, "=~")
			if at < 0 {
				return nil, fmt.Errorf("%s: [%s] is no place in a list", path, in)
			}
			key, val, found := in[:at], strings.Trim(in[at+1:], `"`), false
			for _, x := range list {
				m, _ := x.(map[string]any)
				got := plain(m[key])
				if key == "" {
					got = plain(x)
				}
				if (in[at] == '=' && got == val) || (in[at] == '~' && strings.Contains(strings.ToLower(got), strings.ToLower(val))) {
					v, found = x, true
					break
				}
			}
			if !found {
				return nil, fmt.Errorf("%s: none in the list with %s", path, in)
			}
		default:
			m, ok := v.(map[string]any)
			if !ok {
				return nil, fmt.Errorf("%s: nothing named %s", path, p)
			}
			if v, ok = m[p]; !ok {
				return nil, fmt.Errorf("%s: the answer has no %s", path, p)
			}
		}
	}
	return v, nil
}

func plain(v any) string {
	if s, ok := v.(string); ok {
		return s
	}
	b, _ := json.Marshal(v)
	return string(b)
}

// value reads the right side of a want: JSON, or the words as they stand.
func value(s string) any {
	var v any
	if json.Unmarshal([]byte(s), &v) == nil {
		return v
	}
	return s
}

// judge says why a want does not hold, or nothing when it does.
func judge(l *Line, answer any, right string) string {
	switch l.Op {
	case "file", "nofile":
		st, err := os.Stat(right)
		there := err == nil && (st.IsDir() || st.Size() > 0)
		if there != (l.Op == "file") {
			return map[bool]string{true: "the file is there: ", false: "no such file, or it is empty: "}[there] + right
		}
		return ""
	}
	got, err := look(answer, l.Path)
	if l.Op == "hasnt" && err != nil && strings.Contains(err.Error(), "none in the list") {
		return ""
	}
	if err != nil {
		return err.Error()
	}
	want := value(right)
	ok := false
	switch l.Op {
	case "there":
		ok = got != nil && got != false && got != "" && !empty(got)
		if !ok {
			return fmt.Sprintf("%s is %s", l.Path, short(plain(got), 200))
		}
		return ""
	case "==":
		ok = same(got, want)
	case "!=":
		ok = !same(got, want)
	case "~":
		ok = near(got, want)
	case "has":
		ok = has(got, want)
	case "hasnt":
		ok = !has(got, want)
	default:
		a, aok := got.(float64)
		b, bok := want.(float64)
		if !aok || !bok {
			return fmt.Sprintf("%s is %s, not a number to set beside %s", l.Path, short(plain(got), 200), right)
		}
		switch l.Op {
		case ">=":
			ok = a >= b
		case "<=":
			ok = a <= b
		case ">":
			ok = a > b
		case "<":
			ok = a < b
		}
	}
	if ok {
		return ""
	}
	return fmt.Sprintf("%s is %s, wanted %s %s", l.Path, short(plain(got), 200), l.Op, short(right, 200))
}

func empty(v any) bool {
	switch t := v.(type) {
	case []any:
		return len(t) == 0
	case map[string]any:
		return len(t) == 0
	}
	return false
}

// same holds for a number written as text too, as `want .id == 7` of "7".
func same(a, b any) bool {
	if reflect.DeepEqual(a, b) {
		return true
	}
	_, at := a.(string)
	_, bt := b.(string)
	return at != bt && plain(a) == plain(b)
}

// near allows a hundredth, or a thousandth of the value when that is more.
func near(a, b any) bool {
	switch x := a.(type) {
	case float64:
		y, ok := b.(float64)
		return ok && math.Abs(x-y) <= math.Max(0.01, math.Abs(y)/1000)
	case []any:
		y, ok := b.([]any)
		if !ok || len(x) != len(y) {
			return false
		}
		for i := range x {
			if !near(x[i], y[i]) {
				return false
			}
		}
		return true
	}
	return same(a, b)
}

// has: a text holds the words, a list holds the thing or a row with it as a
// value, an object holds the key or the value.
func has(v, want any) bool {
	switch t := v.(type) {
	case string:
		return strings.Contains(strings.ToLower(t), strings.ToLower(plain(want)))
	case []any:
		for _, x := range t {
			if same(x, want) {
				return true
			}
			if m, ok := x.(map[string]any); ok {
				for _, y := range m {
					if same(y, want) {
						return true
					}
				}
			}
			if s, ok := x.(string); ok && strings.Contains(strings.ToLower(s), strings.ToLower(plain(want))) {
				return true
			}
		}
	case map[string]any:
		if s, ok := want.(string); ok {
			if _, ok := t[s]; ok {
				return true
			}
		}
		for _, y := range t {
			if same(y, want) {
				return true
			}
		}
	}
	return false
}

func short(s string, n int) string {
	r := []rune(s)
	if len(r) <= n {
		return s
	}
	return string(r[:n]) + "..."
}
