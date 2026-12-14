package main

import (
	"fmt"
	"os"
	"os/exec"
	"regexp"
	"strings"
)

// platforms are the targets first-party `[target.'cfg(..)'.dependencies]`
// are evaluated for, keyed by the constraint a select() names, in the order
// the rules list them.
var platforms = []struct{ constraint, triple string }{
	{"config//os:linux", "x86_64-unknown-linux-gnu"},
	{"config//os:macos", "aarch64-apple-darwin"},
	{"config//os:windows", "x86_64-pc-windows-msvc"},
}

type cfgValue struct {
	key, value string
	hasValue   bool
}

// Cfg evaluates Cargo `cfg(..)` target expressions against `rustc --print cfg`.
type Cfg struct {
	values map[string]map[cfgValue]bool
	triple map[string]string
}

func newCfg(repo string) *Cfg {
	c := &Cfg{values: map[string]map[cfgValue]bool{}, triple: map[string]string{}}
	for _, p := range platforms {
		cmd := exec.Command("rustc", "--print", "cfg", "--target", p.triple)
		cmd.Dir = repo
		cmd.Stderr = os.Stderr
		out, err := cmd.Output()
		if err != nil {
			fatalf("rustc --print cfg --target %s: %v", p.triple, err)
		}
		set := map[cfgValue]bool{}
		for _, line := range strings.Split(string(out), "\n") {
			line = strings.TrimRight(line, "\r")
			if line == "" {
				continue
			}
			key, value, has := strings.Cut(line, "=")
			if has && value != "" {
				set[cfgValue{key, strings.Trim(value, `"`), true}] = true
			} else {
				set[cfgValue{key: key}] = true
			}
		}
		c.values[p.constraint] = set
		c.triple[p.constraint] = p.triple
	}
	return c
}

type cfgToken struct {
	lparen, rparen, comma, eq bool
	str                       string
	hasStr                    bool
	ident                     string
}

var cfgTokenRe = regexp.MustCompile(`\s*(?:(\()|(\))|(,)|(=)|"([^"]*)"|([A-Za-z_][A-Za-z0-9_]*))`)

func (c *Cfg) matches(target, constraint string) bool {
	if !strings.HasPrefix(target, "cfg(") {
		return target == c.triple[constraint]
	}
	text := target[len("cfg"):]
	var tokens []cfgToken
	for _, m := range cfgTokenRe.FindAllStringSubmatchIndex(text, -1) {
		group := func(i int) (string, bool) {
			if m[2*i] < 0 {
				return "", false
			}
			return text[m[2*i]:m[2*i+1]], true
		}
		var t cfgToken
		_, t.lparen = group(1)
		_, t.rparen = group(2)
		_, t.comma = group(3)
		_, t.eq = group(4)
		t.str, t.hasStr = group(5)
		t.ident, _ = group(6)
		tokens = append(tokens, t)
	}
	values := c.values[constraint]
	position, result := cfgExpr(tokens, 1, values)
	if position != len(tokens)-1 {
		fatalf("unparsed cfg expression: %s", target)
	}
	return result
}

func cfgExpr(tokens []cfgToken, position int, values map[cfgValue]bool) (int, bool) {
	name := tokens[position].ident
	if (name == "all" || name == "any" || name == "not") && tokens[position+1].lparen {
		position += 2
		var results []bool
		for !tokens[position].rparen {
			var result bool
			position, result = cfgExpr(tokens, position, values)
			results = append(results, result)
			if tokens[position].comma {
				position++
			}
		}
		position++
		switch name {
		case "all":
			for _, r := range results {
				if !r {
					return position, false
				}
			}
			return position, true
		case "any":
			for _, r := range results {
				if r {
					return position, true
				}
			}
			return position, false
		}
		return position, !results[0]
	}
	if position+1 < len(tokens) && tokens[position+1].eq {
		return position + 3, values[cfgValue{name, tokens[position+2].str, true}]
	}
	return position + 1, values[cfgValue{key: name}]
}

func fatalf(format string, args ...any) {
	fmt.Fprintf(os.Stderr, format+"\n", args...)
	os.Exit(1)
}
