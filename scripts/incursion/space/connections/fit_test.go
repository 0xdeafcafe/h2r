package main

import (
	"bytes"
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestPrepareSplit(t *testing.T) {
	keep, tmp := t.TempDir(), t.TempDir()
	root := filepath.Join(keep, "corpus", "full")
	dir := filepath.Join(tmp, "navstudy-halo3")
	write := func(path string, data []byte) {
		t.Helper()
		if err := os.MkdirAll(filepath.Dir(path), 0755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(path, data, 0600); err != nil {
			t.Fatal(err)
		}
	}
	read := func(name string) []byte {
		t.Helper()
		b, e := os.ReadFile(filepath.Join(root, "paths", "halo3", name))
		if e != nil {
			t.Fatal(e)
		}
		return b
	}
	inventory := []byte(`[{"map":"a","mode":"sp","status":"ok"},{"map":"b","mode":"mp","status":"ok"},{"map":"c","mode":"mp","status":"pending"},{"map":"d","mode":"sp","status":"ok"},{"map":"e","mode":"sp","status":"ok"},{"map":"yoyorast","mode":"mp","status":"ok","custom":true}]`)
	write(filepath.Join(root, "halo3-inventory.json"), inventory)
	save := func(name string, dx float64) {
		g := corridor(4)
		for i := range g {
			g[i].Map = name
			g[i].Center[0] += dx
			for j := range g[i].Ring {
				g[i].Ring[j][0] += dx
			}
		}
		write(filepath.Join(dir, name+".counts"), []byte(`[{"bsp":0,"links":20,"sectors":5,"present":true,"broken":[4]}]`))
		write(filepath.Join(dir, name+".jsonl"), input(g).Bytes())
	}
	save("a", 0)
	save("b", 0)
	save("e", 300)
	save("yoyorast", 300)
	run := func() {
		t.Helper()
		if err := prepare(keep, tmp, "halo3"); err != nil {
			t.Fatal(err)
		}
	}
	run()
	first := read("coverage.json")
	if len(read("mp/stations.jsonl")) != 0 || bytes.Count(read("sp/stations.jsonl"), []byte("\n")) != 4 {
		t.Fatal(string(first))
	}
	var report struct {
		Custom  int `json:"custom_maps_excluded"`
		Removed int `json:"shared_floor_sectors_removed"`
		Maps    []coverage
	}
	if err := json.Unmarshal(first, &report); err != nil || report.Custom != 1 || report.Maps[5].State != "custom_excluded" || report.Removed != 8 || report.Maps[0].Broken != 1 || report.Maps[2].State != "skipped" || report.Maps[3].State != "unavailable" {
		t.Fatal(string(first), err)
	}
	run()
	if !bytes.Equal(first, read("coverage.json")) {
		t.Fatal("rerun drift")
	}
	save("b", 150)
	run()
	mp := read("mp/stations.jsonl")
	if bytes.Count(mp, []byte("\n")) != 4 || !bytes.Contains(mp, []byte(`"game":"halo3"`)) || !bytes.Contains(mp, []byte(`"mode":"mp"`)) {
		t.Fatal(string(mp))
	}
	write(filepath.Join(dir, "b.partial"), nil)
	run()
	if len(read("mp/stations.jsonl")) != 0 || !strings.Contains(string(read("coverage.json")), "capture in progress") {
		t.Fatal("stale output")
	}
}

func TestCapturePairing(t *testing.T) {
	dir := t.TempDir()
	for _, defect := range []string{"duplicate", "wrong game", "wrong map", "omitted", "bad index", "bad link", "broken present"} {
		g := corridor(4)
		switch defect {
		case "duplicate":
			g[2].Sector = 1
		case "wrong game":
			g[0].Game = "halo1"
		case "wrong map":
			g[1].Map = "other"
		case "omitted":
			g = g[:3]
		case "bad index":
			g[1].Index = 3
		case "bad link":
			g[0].Links[1] = 20
		case "broken present":
			g[2].Sector = 4
		}
		if err := os.WriteFile(filepath.Join(dir, "level.counts"), []byte(`[{"bsp":0,"links":20,"sectors":5,"present":true,"broken":[4]}]`), 0600); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(filepath.Join(dir, "level.jsonl"), input(g).Bytes(), 0600); err != nil {
			t.Fatal(err)
		}
		if _, err := capture(dir, "halo2", "level", &coverage{}); err == nil {
			t.Fatal(defect)
		}
	}
}

func TestIndependentNavigation(t *testing.T) {
	keep, tmp := t.TempDir(), t.TempDir()
	root := filepath.Join(keep, "corpus", "full")
	dir := filepath.Join(tmp, "navstudy-halo3")
	for _, p := range []string{root, dir} {
		if err := os.MkdirAll(p, 0755); err != nil {
			t.Fatal(err)
		}
	}
	write := func(name string, b []byte) {
		t.Helper()
		if err := os.WriteFile(name, b, 0600); err != nil {
			t.Fatal(err)
		}
	}
	write(filepath.Join(dir, "level.counts"), []byte(`[{"bsp":0,"links":20,"sectors":5,"present":true,"broken":[4]}]`))
	write(filepath.Join(dir, "level.jsonl"), input(corridor(4)).Bytes())
	const valid = `[{"map":"level","status":"incomplete","mode":"sp","nav_status":"ok","nav_errors":0,"pathfinding":{"sectors":4,"links":20}}]`
	for _, change := range []struct {
		from, to string
		ok       bool
	}{
		{"", "", true},
		{`"sectors":4`, `"sectors":5`, false},
		{`"links":20`, `"links":19`, false},
		{`"nav_errors":0`, `"nav_errors":1`, false},
		{`"nav_errors":0,`, "", false},
		{`"nav_status":"ok",`, "", false},
		{`"nav_status":"ok"`, `"nav_status":"empty"`, false},
		{`"nav_status":"ok"`, `"custom":true,"nav_status":"ok"`, false},
	} {
		write(filepath.Join(root, "halo3-inventory.json"), []byte(strings.Replace(valid, change.from, change.to, 1)))
		if err := prepare(keep, tmp, "halo3"); err != nil {
			t.Fatal(change, err)
		}
		b, err := os.ReadFile(filepath.Join(root, "paths", "halo3", "sp", "stations.jsonl"))
		if err != nil || (len(b) > 0) != change.ok {
			t.Fatal(change, err, string(b))
		}
	}
}

func TestFullFitKeepsEarliestBSPWithoutSplicing(t *testing.T) {
	early, late := group{"level", 1}, group{"level", 3}
	for attempt := 0; attempt < 5; attempt++ {
		groups := map[group]graph{late: corridor(6), early: corridor(4)}
		for k, g := range groups {
			for i := range g {
				g[i].BSP = k.bsp
			}
		}
		rec := map[string]*coverage{"level": {}}
		within, across := pruneFloors(groups, rec)
		if within != 4 || across != 0 || rec["level"].Within != 4 {
			t.Fatal(within, across)
		}
		for k, g := range groups {
			for i, s := range g {
				if s.Floor != (k == early || i >= 4) {
					t.Fatal(k, i, s.Floor)
				}
			}
			var buf bytes.Buffer
			if err := g.extract(json.NewEncoder(&buf)); err != nil {
				t.Fatal(err)
			}
			if k == early && bytes.Count(buf.Bytes(), []byte("\n")) != 4 || k == late && buf.Len() != 0 {
				t.Fatal("BSPs must remain independent", buf.String())
			}
		}
	}
	other := group{"other", 0}
	groups := map[group]graph{early: corridor(4), late: corridor(4), other: corridor(2)}
	rec := map[string]*coverage{"level": {}, "other": {}}
	within, across := pruneFloors(groups, rec)
	if within != 2 || across != 6 || rec["level"].Across != 4 || rec["other"].Across != 2 {
		t.Fatal(within, across)
	}
	for _, g := range groups {
		if g[0].Floor || g[1].Floor {
			t.Fatal("cross-map duplicate survived")
		}
	}
	if excludeShared(map[group]graph{early: corridor(4), late: corridor(4)}) != 8 {
		t.Fatal("strict standalone policy changed")
	}
}
