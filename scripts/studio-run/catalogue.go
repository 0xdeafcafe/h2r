package main

import (
	"encoding/json"
	"fmt"
	"io/fs"
	"os"
	"path/filepath"
	"regexp"
	"sort"
	"strings"
)

// A Method is one call as the source lists it: its name and, for ick, the
// JSON that describes its params.
type Method struct {
	Name, Params string
	Planned      bool
}

var (
	constText = regexp.MustCompile(`const ([A-Z][A-Z0-9_]*): &(?:'static )?str =\s*`)
	defCall   = regexp.MustCompile(`\b(\w*def|planned|method|later)\(`)
	defStruct = regexp.MustCompile(`MethodDef \{\s*name: `)
	field     = regexp.MustCompile(`(?s)^(\w+):\s*(.*)$`)
	lastPart  = regexp.MustCompile(`.*::`)
	quoted    = regexp.MustCompile(`"([a-z_0-9]+(?:\.[a-z_0-9]+)+)"`)
)

func rustFiles(root string, dirs ...string) ([]string, error) {
	var out []string
	for _, d := range dirs {
		err := filepath.WalkDir(filepath.Join(root, d), func(p string, e fs.DirEntry, err error) error {
			if err != nil {
				return err
			}
			if e.IsDir() && (e.Name() == "tests" || e.Name() == "target") {
				return fs.SkipDir
			}
			if strings.HasSuffix(p, ".rs") && !strings.HasSuffix(p, "tests.rs") {
				out = append(out, p)
			}
			return nil
		})
		if err != nil {
			return nil, err
		}
	}
	return out, nil
}

// ickMethods reads every method definition out of ick's source.
func ickMethods(root string) (map[string]Method, error) {
	files, err := rustFiles(root, "crates/apps/studio/src", "crates/apps/studio-proto/src")
	if err != nil {
		return nil, err
	}
	src := map[string]string{}
	texts, here := map[string]string{}, map[string]string{}
	proto := map[string]string{} // `m::NAME`, the names both sides share
	for _, f := range files {
		b, err := os.ReadFile(f)
		if err != nil {
			return nil, err
		}
		s := string(b)
		src[f] = s
		for _, m := range constText.FindAllStringSubmatchIndex(s, -1) {
			if v, ok := literal(s[m[1]:]); ok {
				name := s[m[2]:m[3]]
				if _, had := texts[name]; !had {
					texts[name] = v
				}
				here[f+":"+name] = v
				if strings.Contains(f, "studio-proto") {
					proto[name] = v
				}
			}
		}
	}
	out := map[string]Method{}
	for _, f := range files {
		s := src[f]
		if !strings.Contains(f, "/api") && !strings.Contains(s, "MethodDef") {
			continue
		}
		read := func(a string) string {
			a = strings.TrimSpace(a)
			if v, ok := literal(a); ok {
				return v
			}
			n := lastPart.ReplaceAllString(a, "")
			if v, ok := proto[n]; ok && strings.HasPrefix(a, "m::") {
				return v
			}
			if v, ok := here[f+":"+n]; ok {
				return v
			}
			return texts[n]
		}
		add := func(name, params string, planned bool) {
			if _, had := out[name]; methodName.MatchString(name) && !had {
				out[name] = Method{name, params, planned}
			}
		}
		for _, m := range defCall.FindAllStringSubmatchIndex(s, -1) {
			a := arguments(s, m[1])
			if len(a) >= 3 && !strings.HasSuffix(s[:m[0]], "fn ") {
				add(read(a[0]), read(a[2]), s[m[2]:m[3]] == "planned")
			}
		}
		for _, m := range defStruct.FindAllStringIndex(s, -1) {
			got := map[string]string{}
			for _, a := range arguments(s, m[0]+len("MethodDef {")) {
				if x := field.FindStringSubmatch(strings.TrimSpace(a)); x != nil {
					got[x[1]] = x[2]
				}
			}
			add(read(got["name"]), read(got["params"]), strings.HasPrefix(got["planned"], "Some"))
		}
	}
	return out, nil
}

// gameMethods takes every text of the agent's source that is shaped as a
// method; its definitions have no one form.
func gameMethods(root string) (map[string]Method, error) {
	files, err := rustFiles(root, "crates/extensions/agent/src", "crates/extensions/agent-proto/src",
		"crates/extensions/agent-proto-render/src", "crates/extensions/game/src", "crates/extensions/debug-menu/src/sources")
	if err != nil {
		return nil, err
	}
	out := map[string]Method{}
	for _, f := range files {
		b, err := os.ReadFile(f)
		if err != nil {
			return nil, err
		}
		for _, m := range quoted.FindAllStringSubmatch(string(b), -1) {
			out[m[1]] = Method{Name: m[1]}
		}
	}
	return out, nil
}

// literal reads the Rust text at the front of s.
func literal(s string) (string, bool) {
	if strings.HasPrefix(s, `r#"`) {
		if e := strings.Index(s, `"#`); e > 0 {
			return s[3:e], true
		}
	}
	if !strings.HasPrefix(s, `"`) {
		return "", false
	}
	var out strings.Builder
	for i := 1; i < len(s); i++ {
		switch s[i] {
		case '"':
			return out.String(), true
		case '\\':
			i++
			if i < len(s) && s[i] == '\n' {
				for i+1 < len(s) && strings.IndexByte(" \t\n", s[i+1]) >= 0 {
					i++
				}
			} else if i < len(s) {
				out.WriteByte(s[i])
			}
		default:
			out.WriteByte(s[i])
		}
	}
	return "", false
}

// arguments splits what stands from i to the bracket that closes it.
func arguments(s string, i int) []string {
	var out []string
	from, depth := i, 0
	add := func(to int) {
		if t := strings.TrimSpace(s[from:to]); t != "" {
			out = append(out, t)
		}
	}
	for i < len(s) {
		switch c := s[i]; {
		case strings.HasPrefix(s[i:], `r#"`):
			e := strings.Index(s[i+3:], `"#`)
			if e < 0 {
				return out
			}
			i += e + 5
			continue
		case c == '"':
			for i++; i < len(s) && s[i] != '"'; i++ {
				if s[i] == '\\' {
					i++
				}
			}
		case strings.HasPrefix(s[i:], "//"):
			for i < len(s) && s[i] != '\n' {
				i++
			}
			continue
		case c == '(' || c == '[' || c == '{':
			depth++
		case c == ')' || c == ']' || c == '}':
			if depth == 0 {
				add(i)
				return out
			}
			depth--
		case c == ',' && depth == 0:
			add(i)
			from = i + 1
		}
		i++
	}
	return out
}

// dry checks every file against the source, starting nothing.
func dry(o *Options, files []*File) []error {
	var bad []error
	ickHas, err := ickMethods(o.repo)
	if err != nil {
		return []error{err}
	}
	gameHas, err := gameMethods(o.repo)
	if err != nil {
		return []error{err}
	}
	fmt.Printf("%d methods of ick, %d names of the game in the source\n", len(ickHas), len(gameHas))
	book := readBook(o)
	for _, f := range files {
		known := map[string]bool{}
		for _, g := range given {
			known[g] = true
		}
		fail := func(line int, form string, a ...any) {
			bad = append(bad, fmt.Errorf("%s.steps:%d: %s", f.Name, line, fmt.Sprintf(form, a...)))
		}
		names := func(line int, s string) {
			for _, m := range varName.FindAllStringSubmatch(s, -1) {
				if !known[m[1]] {
					fail(line, "$%s was not set before", m[1])
				}
			}
		}
		if len(book.areas) > 0 && !book.areas[f.Area] {
			fail(1, "the book has no area %q", f.Area)
		}
		before := map[int]bool{}
		optional := map[int]bool{}
		check := func(steps []*Step) {
			for _, s := range steps {
				if s.Kind == "c" || s.Kind == "g" {
					has := ickHas
					if s.Kind == "g" {
						has = gameHas
					}
					m, there := has[s.Method]
					switch {
					case !there:
						fail(s.Line, "no method %s", s.Method)
					case m.Planned:
						fail(s.Line, "%s is planned, not made", s.Method)
					}
					names(s.Line, s.Params)
					got, err := checkJSON(s.Params)
					if err != nil {
						fail(s.Line, "JSON: %v", err)
					} else if there {
						for _, w := range checkKeys(m, got) {
							fail(s.Line, "%s", w)
						}
					}
				}
				for _, l := range s.After {
					names(l.Line, l.Path)
					names(l.Line, l.Value)
					switch l.Kind {
					case "set":
						known[l.Name] = true
					case "pic":
						if l.Value != "" && o.design != "" && !isFile(filepath.Join(o.design, l.Value+".png")) {
							fail(l.Line, "no drawing %s", l.Value)
						}
					}
				}
			}
		}
		check(f.Setup)
		for _, ft := range f.Features {
			for _, n := range append([]int{ft.Num}, ft.Also...) {
				if len(book.areas) > 0 && book.find(f.Area, n) == nil {
					fail(ft.Line, "the book has no feature %d of %s", n, f.Area)
				}
			}
			for _, n := range ft.Needs {
				if optional[n] && !ft.Optional {
					fail(ft.Line, "needs %d, which is optional", n)
				}
				if !before[n] {
					fail(ft.Line, "needs %d, which does not stand before it", n)
				}
			}
			check(ft.Steps)
			before[ft.Num] = true
			optional[ft.Num] = ft.Optional
		}
	}
	return bad
}

// checkKeys sets a call's params beside what the source says it takes.
func checkKeys(m Method, got map[string]any) []string {
	var says map[string]any
	if json.Unmarshal([]byte(m.Params), &says) != nil {
		return nil
	}
	var bad []string
	for k := range got {
		_, a := says[k]
		_, b := says[k+"?"]
		if !a && !b {
			bad = append(bad, fmt.Sprintf("%s takes no %q", m.Name, k))
		}
	}
	for k := range says {
		if _, there := got[k]; !there && !strings.HasSuffix(k, "?") && !strings.HasSuffix(plain(says[k]), "?") {
			bad = append(bad, fmt.Sprintf("%s needs %q", m.Name, k))
		}
	}
	sort.Strings(bad)
	return bad
}
