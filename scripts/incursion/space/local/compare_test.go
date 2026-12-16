package main

import (
	"bytes"
	"crypto/sha256"
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"sort"
	"testing"
)

// TestCompareSpace is an opt-in experiment. OLD_SPACE is the original survey,
// NEW_SPACE the expanded training set, TEST_SPACE an optional unthinned survey.
func TestCompareSpace(t *testing.T) {
	if os.Getenv("OLD_SPACE") == "" || os.Getenv("NEW_SPACE") == "" {
		t.Skip("set OLD_SPACE, NEW_SPACE and COMPARE_OUT to compare surveys")
	}
	out := os.Getenv("COMPARE_OUT")
	if out == "" {
		t.Fatal("set COMPARE_OUT to the report path")
	}
	inputs := dict{}
	read := func(key string) []point {
		t.Helper()
		path := os.Getenv(key)
		if !filepath.IsAbs(path) {
			t.Fatalf("%s must be an absolute path", key)
		}
		if filepath.Clean(path) == filepath.Clean(out) {
			t.Fatalf("COMPARE_OUT would overwrite %s", key)
		}
		data, err := os.ReadFile(path)
		if err != nil {
			t.Fatal(err)
		}
		var rows []point
		if key == "TEST_SPACE" {
			// A raw collection may repeat sample IDs across BSPs or surveys.
			// Parse each observation independently, keeping its multiplicity.
			for i, line := range bytes.Split(data, []byte("\n")) {
				if len(bytes.TrimSpace(line)) == 0 {
					continue
				}
				p, err := parse(line)
				if err != nil {
					t.Fatalf("%s line %d: %v", key, i+1, err)
				}
				rows = append(rows, p...)
			}
			if len(rows) == 0 {
				t.Fatal("empty TEST_SPACE")
			}
		} else {
			rows, err = parse(data)
			if err != nil {
				t.Fatalf("%s: %v", key, err)
			}
		}
		inputs[key] = dict{"rows": len(rows), "sha256": fmt.Sprintf("%x", sha256.Sum256(data))}
		return rows
	}

	old, expanded := read("OLD_SPACE"), read("NEW_SPACE")
	original, added := byMap(old), byMap(expanded)
	if len(original) < 2 {
		t.Fatal("need at least two original maps for holdout")
	}
	for name := range original {
		if len(added[name]) == 0 {
			t.Fatalf("expanded survey missing original map %q", name)
		}
		// Original folds score the very same old observations, even if
		// thinning changed their representation in the expanded survey.
		delete(added, name)
	}
	if len(added) == 0 {
		t.Fatal("no entirely new maps in NEW_SPACE")
	}
	var natural map[string][]point
	if os.Getenv("TEST_SPACE") != "" {
		natural = byMap(read("TEST_SPACE"))
		for name := range natural {
			if original[name] == nil && added[name] == nil {
				t.Fatalf("TEST_SPACE map %q absent from both surveys", name)
			}
		}
	}

	frozen := train(old, "").weights
	report := dict{"inputs": inputs, "seed": seed, "epochs": epochs,
		"evaluation": "Paired Brier scores averaged equally over maps. Delta is expanded minus old. Both fits exclude each original test map. On new maps the old fit is frozen. Natural folds reuse the same fits."}
	for group, tests := range map[string]map[string][]point{"original_maps": original, "new_maps": added} {
		var names []string
		for name := range tests {
			names = append(names, name)
		}
		sort.Strings(names)
		var primary, raw comparison
		for _, name := range names {
			base := frozen
			if original[name] != nil {
				base = train(old, name).weights
			}
			candidate := train(expanded, name).weights
			primary.add(name, tests[name], base, candidate)
			if rows := natural[name]; len(rows) != 0 {
				raw.add(name, rows, base, candidate)
			}
		}
		scores := primary.report()
		if len(raw.folds) != 0 {
			scores["natural"] = raw.report()
		}
		report[group] = scores
	}
	final := train(expanded, "").weights
	var probes []dict
	for _, rays := range [][2]float64{{7.4, 7.4}, {1.25, 9.5}, {34, 2}} {
		_, p := final.predict(observe("", rays[0], rays[1], 0).x)
		probes = append(probes, dict{"rays": rays, "probability": p})
	}
	report["predictions"] = probes
	data, err := json.MarshalIndent(report, "", "  ")
	if err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(out, append(data, '\n'), 0644); err != nil {
		t.Fatal(err)
	}
}

func byMap(rows []point) map[string][]point {
	groups := make(map[string][]point)
	for _, p := range rows {
		groups[p.level] = append(groups[p.level], p)
	}
	return groups
}

type comparison struct {
	folds         []dict
	rows          int
	old, expanded float64
}

func (c *comparison) add(name string, test []point, old, expanded net) {
	var a, b, hits float64
	for _, p := range test {
		_, x := old.predict(p.x)
		_, y := expanded.predict(p.x)
		a += (x - p.hit) * (x - p.hit)
		b += (y - p.hit) * (y - p.hit)
		hits += p.hit
	}
	a /= float64(len(test))
	b /= float64(len(test))
	c.folds = append(c.folds, dict{"map": name, "rows": len(test), "hits": hits,
		"old_brier": a, "expanded_brier": b, "delta": b - a})
	c.rows += len(test)
	c.old += a
	c.expanded += b
}

func (c comparison) report() dict {
	n := float64(len(c.folds))
	return dict{"maps": len(c.folds), "rows": c.rows, "folds": c.folds,
		"macro_brier": dict{"old": c.old / n, "expanded": c.expanded / n, "delta": (c.expanded - c.old) / n}}
}
