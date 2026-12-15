package main

import (
	"bytes"
	"encoding/json"
	"os"
	"path/filepath"
	"testing"
)

func TestFloodgateDamageHint(t *testing.T) {
	const dir = "halo3/levels/solo/050_floodvoi/shaders/"
	for _, tc := range []struct {
		name string
		want int
	}{
		{dir + "cov_blown_open_metal", -1},
		{"halo3\\levels\\solo\\050_floodvoi\\shaders\\cov_blown_open_metal", -1},
		{dir + "cov_open_metal", 0},
		{dir + "cov_metal_hall", 1},
	} {
		r := row{Game: "halo3", Map: "halo3_050_floodvoi", Material: tc.name}
		if v, c := classify(r, true); v != (vec{1}) || c != tc.want {
			t.Fatalf("%s got %v, context %d", tc.name, v, c)
		}
	}
}

func TestInstallationBeamFinish(t *testing.T) {
	const dir = "halo3/levels/solo/120_halo/shaders/"
	r := row{Game: "halo3", Basis: "context", Map: "halo3_120_halo"}
	for _, path := range []string{dir + "halo_metalbeams", "halo3\\levels\\solo\\120_halo\\shaders\\russel\\120_metalbeams"} {
		r.Material = path
		if v, c := classify(r, true); v != (vec{1}) || c != -1 {
			t.Fatalf("%s got %v, context %d", path, v, c)
		}
	}
	for _, path := range []string{dir + "halo_metalflat", dir + "120_metalbeams", dir + "halo_metalbeams_extra"} {
		r.Material = path
		if v, _ := classify(r, true); v != (vec{}) {
			t.Fatalf("unexpected finish for %s", path)
		}
	}
	r.Material, r.Map = dir+"halo_metalbeams", "halo3_070_waste"
	if v, _ := classify(r, true); v != (vec{}) {
		t.Fatal("borrowed shader gained mission-specific finish")
	}
}

func fixture(t *testing.T) aggregate {
	t.Helper()
	dir := t.TempDir()
	input := map[string]string{
		"game.jsonl": `{"game":"halo2","map":"alpha","source":"/private/path","material":"private_shader stone hall","area":5.2,"faction":"forerunner"}
{"game":"halo2","map":"beta","source":"/private/path","material":"private_shader metal","area":3,"faction":"human"}
`,
		"concept.jsonl": `{"id":"book-078","source":"https://private/path","text":"private_note outdoor light and panel","faction":"covenant"}
{"id":"h2-017","source":"https://private/other","text":"private_note dark metal corridor","faction":"covenant"}
`,
	}
	for path, body := range input {
		if err := os.WriteFile(filepath.Join(dir, path), []byte(body), 0600); err != nil {
			t.Fatal(err)
		}
	}
	a := collect(dir)
	if err := a.validate(); err != nil {
		t.Fatal(err)
	}
	return a
}

func TestAggregateRoundTrip(t *testing.T) {
	a := fixture(t)
	path := filepath.Join(t.TempDir(), "cells.json")
	if err := writeJSON(path, a); err != nil {
		t.Fatal(err)
	}
	raw, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	for _, term := range []string{"private", "book-078", "h2-017", "https://"} {
		if bytes.Contains(raw, []byte(term)) {
			t.Fatalf("aggregate leaks %q", term)
		}
	}
	replay, err := load(path)
	if err != nil {
		t.Fatal(err)
	}
	original, err := json.Marshal(reportFor(a))
	if err != nil {
		t.Fatal(err)
	}
	next, err := json.Marshal(reportFor(replay))
	if err != nil {
		t.Fatal(err)
	}
	if !bytes.Equal(original, next) {
		t.Fatal("model, split or metadata changed on replay")
	}
}

func TestInvalidAggregate(t *testing.T) {
	for label, corrupt := range map[string]func(aggregate){
		"keys":   func(a aggregate) { a.Keys[1] = a.Keys[0] },
		"group":  func(a aggregate) { a.Groups[0][0] = "game/halo2/private/path" },
		"cell":   func(a aggregate) { a.Table[a.Keys[0]].Cell = 6 },
		"weight": func(a aggregate) { a.Table[a.Keys[0]].Weight *= 2 },
		"count":  func(a aggregate) { a.Counts["game.jsonl/eligible"]++ },
		"hash":   func(a aggregate) { delete(a.Hashes, "game.jsonl") },
	} {
		t.Run(label, func(t *testing.T) {
			a := fixture(t)
			corrupt(a)
			if err := a.validate(); err == nil {
				t.Fatal("invalid replay was accepted")
			}
		})
	}
}

func TestEmbeddedSurfaceReplays(t *testing.T) {
	for _, tc := range []struct{ game, cells, profile string }{
		{"", "cells.json", "surface-profiles.json"},
		{"halo2", "halo2-cells.json", "halo2-surfaces.json"},
	} {
		t.Run(tc.profile, func(t *testing.T) {
			a, err := loadFor(tc.cells, tc.game)
			if err != nil {
				t.Fatal(err)
			}
			want, err := os.ReadFile(filepath.Join("..", "..", "..", "content", "incursion", tc.profile))
			if err != nil {
				t.Fatal(err)
			}
			got, err := json.MarshalIndent(reportFor(a), "", "  ")
			if err != nil {
				t.Fatal(err)
			}
			if !bytes.Equal(append(got, '\n'), want) {
				t.Fatalf("%s no longer reproduces %s", tc.cells, tc.profile)
			}
		})
	}
}

func TestGameIsolation(t *testing.T) {
	dir := t.TempDir()
	write := func(file, data string) {
		t.Helper()
		if err := os.WriteFile(filepath.Join(dir, file), []byte(data), 0600); err != nil {
			t.Fatal(err)
		}
	}
	h2 := `{"game":"halo2","source":"surveys/halo2/same.json","map":"same","material":"indoor metal","area":8,"faction":"human"}
{"game":"halo2","source":"surveys/halo2/same.json","map":"same","material":"outdoor panel","area":4,"faction":"unknown"}
`
	write("game.jsonl", h2)
	a := collectFor(dir, "halo2")
	if err := a.validate(); err != nil {
		t.Fatal(err)
	}
	if a.Counts["game.jsonl/unknown_faction"] != 1 {
		t.Fatal("missing count of unknown factions")
	}
	original, err := json.Marshal(a)
	if err != nil {
		t.Fatal(err)
	}
	write("game.jsonl", h2+`{"game":"halo1","source":"surveys/halo1/same.json","map":"same","material":"outdoor stone","area":80,"faction":"covenant"}
{"source":"surveys/halo2/same.json","map":"same","material":"indoor panel","area":80,"faction":"covenant"}
`)
	write("concept.jsonl", `{"id":"h2-123","source":"survey","text":"metal","faction":"forerunner"}`)
	mixed, err := json.Marshal(collectFor(dir, "halo2"))
	if err != nil {
		t.Fatal(err)
	}
	if !bytes.Equal(original, mixed) {
		t.Fatal("other games or notes changed aggregate, hashes or counts")
	}
	report := reportFor(a)
	profiles := report["profiles"].(map[string]map[string]vec)
	if len(profiles) != 1 || len(profiles["human"]) != 1 || profiles["human"]["covered"] == (vec{}) || report["test_game"] != nil {
		t.Fatalf("unsupported cells or holdout synthesized: %v", profiles)
	}
	h3 := collectFor(dir, "halo3")
	if err := h3.validate(); err != nil {
		t.Fatal(err)
	}
	empty := reportFor(h3)
	if empty["available"] != false || empty["weights"] != nil || empty["profiles"] != nil {
		t.Fatal("absent game fell back to another source")
	}
}

func TestGameReplayIdentity(t *testing.T) {
	for _, tc := range []struct{ cells, game string }{{"cells.json", "halo2"}, {"halo2-cells.json", "halo1"}, {"halo2-cells.json", ""}} {
		if _, err := loadFor(tc.cells, tc.game); err == nil {
			t.Errorf("accepted %q for game %q", tc.cells, tc.game)
		}
	}
	for name, corrupt := range map[string]func(*aggregate){
		"relabel":       func(a *aggregate) { a.Game = "halo1" },
		"missing_game":  func(a *aggregate) { a.Game = "" },
		"concept_hash":  func(a *aggregate) { a.Hashes["concept.jsonl"] = digest(nil) },
		"foreign_count": func(a *aggregate) { a.Counts["concept.jsonl/total"] = 1 },
		"unknown_game":  func(a *aggregate) { a.Game = "other" },
	} {
		t.Run(name, func(t *testing.T) {
			a, err := loadFor("halo2-cells.json", "halo2")
			if err != nil {
				t.Fatal(err)
			}
			corrupt(&a)
			if err := a.validate(); err == nil {
				t.Fatal("invalid replay was accepted")
			}
		})
	}
}

func TestHoldoutOnlySupport(t *testing.T) {
	dir := t.TempDir()
	data := `{"game":"halo1","source":"surveys/halo1/a.json","map":"a","material":"outdoor steel","area":10,"faction":"human"}
{"game":"halo1","source":"surveys/halo1/b.json","map":"b","material":"indoor panel","area":20,"faction":"forerunner"}
`
	if err := os.WriteFile(filepath.Join(dir, "game.jsonl"), []byte(data), 0600); err != nil {
		t.Fatal(err)
	}
	a := collectFor(dir, "halo1")
	if err := a.validate(); err != nil {
		t.Fatal(err)
	}
	r := reportFor(a)
	if r["test_game"] != nil || r["unsupported_holdout_cells"] != 1 || len(r["profiles"].(map[string]map[string]vec)) != 1 {
		t.Fatal("holdout-only cell produced a prediction or score")
	}
}

func TestLinkedMissionsShareHalo2Split(t *testing.T) {
	a, err := loadFor("halo2-cells.json", "halo2")
	if err != nil {
		t.Fatal(err)
	}
	r := reportFor(a)
	held := r["held_out"].(map[string]bool)
	for _, pair := range [][2]string{
		{"01a_tutorial", "01b_spacestation"},
		{"05a_deltaapproach", "05b_deltatowers"},
		{"06a_sentinelwalls", "06b_floodzone"},
		{"07a_highcharity", "07b_forerunnership"},
	} {
		maps := []string{"game/halo2/" + pair[0], "game/halo2/" + pair[1]}
		if len(splitUnits("halo2", maps)) != 1 || held[maps[0]] != held[maps[1]] {
			t.Errorf("linked missions split across folds: %v", pair)
		}
		if len(splitUnits("", maps)) != 2 {
			t.Errorf("legacy grouping changed for %v", pair)
		}
	}
	units := r["split_units"].([][]string)
	if len(units) != len(a.Groups[0])-4 || !held["game/halo2/01a_tutorial"] || !held["game/halo2/01b_spacestation"] {
		t.Errorf("unexpected split of %d units: %v", len(units), held)
	}
}

func TestModeReplayIdentity(t *testing.T) {
	dir := t.TempDir()
	data := `{"game":"halo3","mode":"mp","source":"halo3/halo3_guardian.json","map":"halo3_guardian","material":"guardian_metal_a","area":10,"faction":"forerunner","basis":"context"}
`
	if err := os.WriteFile(filepath.Join(dir, "game.jsonl"), []byte(data), 0600); err != nil {
		t.Fatal(err)
	}
	a := collectSplit(dir, "halo3", "mp")
	if err := a.validate(); err != nil {
		t.Fatal(err)
	}
	path := filepath.Join(dir, "cells.json")
	if err := writeJSON(path, a); err != nil {
		t.Fatal(err)
	}
	if _, err := loadSplit(path, "halo3", "mp"); err != nil {
		t.Fatal(err)
	}
	for _, mode := range []string{"", "sp"} {
		if _, err := loadSplit(path, "halo3", mode); err == nil {
			t.Errorf("accepted mismatched mode %q", mode)
		}
	}
	a.Mode = "sp"
	if err := a.validate(); err == nil {
		t.Fatal("relabeled aggregate accepted")
	}
}

func TestCampaignReturnsStayTogether(t *testing.T) {
	for _, pair := range [][3]string{
		{"halo1", "a10", "halo1_d40"}, {"halo1", "halo1_a50", "halo1_d20"}, {"halo1", "b40", "c40"},
		{"halo2", "01a_tutorial", "01b_spacestation"}, {"halo2", "05a_deltaapproach", "05b_deltatowers"},
		{"halo2", "03a_oldmombasa", "03b_newmombasa"}, {"halo2", "04a_gasgiant", "04b_floodlab"},
		{"halo2", "00a_introduction", "07a_highcharity"}, {"halo2", "00a_introduction", "halo2_07b_forerunnership"},
		{"halo2", "08a_deltacliffs", "08b_deltacontrol"},
		{"halo3", "halo3_040_voi", "halo3_050_floodvoi"}, {"halo3", "050_floodvoi", "halo3_110_hc"},
		{"halo3", "halo3_040_voi", "110_hc"},
	} {
		game := pair[0]
		for _, mode := range []string{"sp", "mp"} {
			prefix := "game/" + game + "/" + mode + "/"
			units := splitUnits(game, []string{prefix + pair[1], prefix + pair[2], prefix + "other"})
			if (mode == "sp" && len(units) != 2) || (mode == "mp" && len(units) != 3) {
				t.Errorf("wrong split for %v %s: %v", pair, mode, units)
			}
		}
	}
}

func TestLegacySurfaceHoldoutsKeepIndividualMissions(t *testing.T) {
	var maps []string
	for _, name := range []string{"00a_introduction", "07a_highcharity", "03a_oldmombasa", "03b_newmombasa", "04a_gasgiant", "04b_floodlab", "08a_deltacliffs", "08b_deltacontrol"} {
		maps = append(maps, "game/halo2/"+name)
	}
	if len(splitUnits("halo2", maps)) != len(maps) {
		t.Fatal("legacy holdouts changed")
	}
}

func TestModeReportsDirectSupportWithoutChangingScoring(t *testing.T) {
	dir := t.TempDir()
	data := `{"game":"halo2","mode":"mp","source":"halo2/a.json","map":"a","material":"human metal","area":8,"faction":"human","basis":"token"}
{"game":"halo2","mode":"mp","source":"halo2/a.json","map":"a","material":"human panel ext","area":4,"faction":"human","basis":"token"}
{"game":"halo2","mode":"mp","source":"halo2/a.json","map":"a","material":"human floor ext metal","area":2,"faction":"human","basis":"token"}
{"game":"halo2","mode":"mp","source":"halo2/b.json","map":"b","material":"human metal","area":8,"faction":"human","basis":"token"}
{"game":"halo2","mode":"mp","source":"halo2/b.json","map":"b","material":"human panel ext","area":4,"faction":"human","basis":"token"}
`
	if err := os.WriteFile(filepath.Join(dir, "game.jsonl"), []byte(data), 0600); err != nil {
		t.Fatal(err)
	}
	a := collectSplit(dir, "halo2", "mp")
	if err := a.validate(); err != nil {
		t.Fatal(err)
	}
	report := reportFor(a)
	support := report["support"].(map[string]string)
	direct := report["direct_context_groups"].(map[string]int)
	if len(direct) != 6 || direct["human/open"] != 1 || support["human/open"] != "trained" ||
		direct["human/covered"] != 0 || support["human/covered"] != "indirect_only" ||
		support["covenant/open"] != "absent" {
		t.Fatalf("unexpected training evidence %v %v", direct, support)
	}
	if len(report["profiles"].(map[string]map[string]vec)["human"]) != 2 ||
		report["test_game"].(dict)["group_cells"] != 2 || report["unsupported_holdout_cells"] != 0 {
		t.Fatal("indirect cells lost predictions or scoring")
	}
}
