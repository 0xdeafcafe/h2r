package main

import (
	"bufio"
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"regexp"
	"sort"
	"strconv"
	"strings"
	"time"
)

// A File is one steps file: what its area needs first, then its features.
type File struct {
	Path, Name string // 07-home.steps and 07-home
	Area       string
	Setup      []*Step // the lines before the first feature
	Features   []*Feature
}

// A Feature is a line `feature N words` and the steps under it.
type Feature struct {
	Num      int
	Words    string
	Also     []int // other features the same steps prove
	Needs    []int // features whose work this one stands on
	Steps    []*Step
	Optional bool // done only with --all
	Line     int
}

// A Step is one thing to do and the lines about it that follow.
type Step struct {
	Kind   string // c, g, left, reset, restart, structure, note
	Method string // of a structure line, its key
	Params string // JSON as written, with its $NAMEs
	Why    string // of a left line
	All    bool   // of `reset all`: the packages of earlier areas off too
	Limit  time.Duration
	Until  bool    // asked again until its wants hold, inside the limit
	After  []*Line // set, want, pic and see, in the order written
	Line   int
}

// A Line is one set, want, pic or see.
type Line struct {
	Kind, Name, Path, Op, Value string
	Line                        int
}

const usualLimit = 15 * time.Second

// A script of presses waits up to 20 s for a part to be drawn, and then says
// what is on screen instead: longer than that, or the answer is lost.
const pressLimit = 45 * time.Second

var (
	methodName = regexp.MustCompile(`^[a-z_0-9]+(\.[a-z_0-9]+)+$`)
	varName    = regexp.MustCompile(`\$([A-Z][A-Z0-9_]*)`)
	wholeVar   = regexp.MustCompile(`^[A-Z][A-Z0-9_]*$`)
	operators  = map[string]bool{"==": true, "!=": true, ">=": true, "<=": true, ">": true, "<": true, "~": true, "has": true, "hasnt": true}
	// What the runner itself knows: its out folder, ick's data folder, the game's
	// socket, the disc, the area's file name.
	given = []string{"O", "GAME", "DATA", "DISC", "H2_DISC", "AREA"}
)

func readSteps(dir, only string, from int) ([]*File, []error) {
	names, _ := filepath.Glob(filepath.Join(dir, "*.steps"))
	if st, err := os.Stat(dir); err == nil && !st.IsDir() {
		names = []string{dir}
	}
	sort.Strings(names)
	var files []*File
	var bad []error
	for _, n := range names {
		f, errs := parseFile(n)
		bad = append(bad, errs...)
		num, _ := strconv.Atoi(strings.SplitN(f.Name, "-", 2)[0])
		if num < from || !f.is(only) {
			continue
		}
		files = append(files, f)
	}
	if len(files) == 0 {
		bad = append(bad, fmt.Errorf("no steps file in %s fits", dir))
	}
	return files, bad
}

// is says whether --only names this file: its number, its name or its area.
func (f *File) is(only string) bool {
	if only == "" {
		return true
	}
	for _, o := range strings.Split(only, ",") {
		num, name, _ := strings.Cut(f.Name, "-")
		if o == f.Name || o == num || o == name || strings.EqualFold(o, f.Area) {
			return true
		}
	}
	return false
}

func parseFile(path string) (*File, []error) {
	name := strings.TrimSuffix(filepath.Base(path), ".steps")
	f := &File{Path: path, Name: name}
	src, err := os.Open(path)
	if err != nil {
		return f, []error{err}
	}
	defer src.Close()
	var bad []error
	in := bufio.NewScanner(src)
	in.Buffer(nil, 4<<20)
	limit := usualLimit
	until := false
	n := 0
	fail := func(form string, a ...any) {
		bad = append(bad, fmt.Errorf("%s:%d: %s", filepath.Base(path), n, fmt.Sprintf(form, a...)))
	}
	var last *Step
	add := func(s *Step) {
		s.Line, s.Limit, s.Until = n, limit, until
		if s.Method == "shell.press" {
			s.Limit = max(limit, pressLimit)
		}
		limit, until = usualLimit, false
		last = s
		if len(f.Features) == 0 {
			f.Setup = append(f.Setup, s)
			return
		}
		ft := f.Features[len(f.Features)-1]
		ft.Steps = append(ft.Steps, s)
	}
	for in.Scan() {
		n++
		text := strings.TrimSpace(in.Text())
		if text == "" || text[0] == '#' {
			continue
		}
		word, rest, _ := strings.Cut(text, " ")
		rest = strings.TrimSpace(rest)
		if !takesText[word] {
			rest = dropRemark(rest)
		}
		switch word {
		case "area":
			f.Area = rest
		case "feature":
			num, words, _ := strings.Cut(rest, " ")
			k, err := strconv.Atoi(num)
			if err != nil {
				fail("a feature starts with its number in the book: %s", rest)
			}
			f.Features = append(f.Features, &Feature{Num: k, Words: strings.TrimSpace(words), Line: n})
			last = nil
		case "also", "needs":
			if len(f.Features) == 0 {
				fail("%s stands under a feature", word)
				continue
			}
			ft := f.Features[len(f.Features)-1]
			for _, x := range strings.FieldsFunc(rest, func(r rune) bool { return r == ' ' || r == ',' }) {
				k, err := strconv.Atoi(x)
				if err != nil {
					fail("%s takes numbers: %s", word, rest)
				} else if word == "also" {
					ft.Also = append(ft.Also, k)
				} else {
					ft.Needs = append(ft.Needs, k)
				}
			}
		case "optional":
			if len(f.Features) == 0 {
				fail("optional stands under a feature")
				continue
			}
			f.Features[len(f.Features)-1].Optional = true
		case "c", "g":
			method, params, _ := strings.Cut(rest, " ")
			params = strings.TrimSpace(params)
			if params == "" {
				params = "{}"
			}
			if !methodName.MatchString(method) {
				fail("not a method: %s", method)
			}
			add(&Step{Kind: word, Method: method, Params: params})
		case "limit", "until":
			s, err := strconv.ParseFloat(rest, 64)
			if err != nil || s <= 0 {
				fail("%s takes seconds: %s", word, rest)
				continue
			}
			limit, until = time.Duration(s*float64(time.Second)), word == "until"
		case "reset", "restart":
			if rest != "" && (word != "reset" || rest != "all") {
				fail("%s takes nothing but all, after reset: %s", word, rest)
			}
			add(&Step{Kind: word, All: rest == "all"})
		case "structure":
			if !structureKey.MatchString(rest) {
				fail("structure takes the key of one in recipes/structures.toml: %s", rest)
				continue
			}
			add(&Step{Kind: word, Method: rest})
		case "left":
			add(&Step{Kind: word, Why: strings.Trim(rest, `"`)})
			last = nil
		case "set", "want", "pic", "see":
			l, err := parseLine(word, rest)
			if err != nil {
				fail("%v", err)
				continue
			}
			l.Line = n
			if last == nil {
				if word == "pic" || word == "see" || l.Op == "=" {
					add(&Step{Kind: "note"})
				} else {
					fail("%s stands after the call it is about", word)
					continue
				}
			}
			last.After = append(last.After, l)
		default:
			fail("not a word of a steps file: %s", word)
		}
	}
	if err := in.Err(); err != nil {
		bad = append(bad, err)
	}
	if f.Area == "" {
		n = 1
		fail("no area line")
	}
	return f, bad
}

var structureKey = regexp.MustCompile(`^[a-z0-9][a-z0-9-]*$`)

var takesText = map[string]bool{"area": true, "feature": true, "see": true, "left": true, "c": true, "g": true, "want": true}

func dropRemark(s string) string {
	if i := strings.Index(s, " #"); i >= 0 {
		return strings.TrimSpace(s[:i])
	}
	return s
}

func parseLine(kind, rest string) (*Line, error) {
	l := &Line{Kind: kind}
	switch kind {
	case "see":
		l.Value = rest
	case "pic":
		name, like, _ := strings.Cut(rest, " like ")
		l.Name, l.Value = strings.TrimSpace(name), strings.TrimSpace(like)
		if l.Name == "" || strings.ContainsAny(l.Name, `/\ `) {
			return nil, fmt.Errorf("pic takes a short name: %q", rest)
		}
	case "set":
		name, from, _ := strings.Cut(rest, " ")
		if !wholeVar.MatchString(name) {
			return nil, fmt.Errorf("a kept value has a NAME in capitals: %s", name)
		}
		l.Name, from = name, strings.TrimSpace(from)
		if v, ok := strings.CutPrefix(from, "= "); ok {
			l.Op, l.Value = "=", strings.TrimSpace(v)
			return l, nil
		}
		l.Path = from
		return l, checkPath(from)
	case "want":
		switch word, more, _ := strings.Cut(rest, " "); word {
		case "ok":
			l.Op = "ok"
			return l, nil
		case "refused", "file", "nofile":
			l.Op, l.Value = word, strings.TrimSpace(more)
			return l, nil
		}
		path, tail := cutPath(rest)
		l.Path = path
		if err := checkPath(path); err != nil {
			return nil, err
		}
		if tail == "" {
			l.Op = "there"
			return l, nil
		}
		op, value, _ := strings.Cut(tail, " ")
		if !operators[op] {
			return nil, fmt.Errorf("want has no %q: == != >= <= > < ~ has hasnt", op)
		}
		l.Op, l.Value = op, strings.TrimSpace(value)
		if l.Value == "" {
			return nil, fmt.Errorf("want %s %s what?", path, op)
		}
	}
	return l, nil
}

// checkJSON reads params with a stand-in for each $NAME.
func checkJSON(params string) (map[string]any, error) {
	filled := fill(params, func(string) (any, bool) { return "x", true }, nil)
	var v any
	if err := json.Unmarshal([]byte(filled), &v); err != nil {
		return nil, err
	}
	m, ok := v.(map[string]any)
	if !ok {
		return nil, fmt.Errorf("params are an object")
	}
	return m, nil
}

// fill puts the values in for the $NAMEs of a line of JSON. A name alone
// between quotes gives way, quotes and all, to a value that is not a text.
func fill(s string, get func(string) (any, bool), missing *[]string) string {
	var out strings.Builder
	inside := false
	for i := 0; i < len(s); i++ {
		switch {
		case s[i] == '\\' && inside && i+1 < len(s):
			out.WriteString(s[i : i+2])
			i++
			continue
		case s[i] == '"':
			if m := varName.FindStringSubmatchIndex(s[i+1:]); !inside && m != nil && m[0] == 0 && i+1+m[1] < len(s) && s[i+1+m[1]] == '"' {
				if v, ok := get(s[i+2 : i+1+m[1]]); ok {
					b, _ := json.Marshal(v)
					out.Write(b)
					i += m[1] + 1
					continue
				}
			}
			inside = !inside
		case s[i] == '$':
			if m := varName.FindStringSubmatchIndex(s[i:]); m != nil && m[0] == 0 {
				name := s[i+1 : i+m[1]]
				v, ok := get(name)
				if !ok {
					if missing != nil {
						*missing = append(*missing, name)
					}
					break
				}
				b, _ := json.Marshal(v)
				if t, is := v.(string); is && inside {
					b, _ = json.Marshal(t)
					b = b[1 : len(b)-1]
				}
				out.Write(b)
				i += m[1] - 1
				continue
			}
		}
		out.WriteByte(s[i])
	}
	return out.String()
}
