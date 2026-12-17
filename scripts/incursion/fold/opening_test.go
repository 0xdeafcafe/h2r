package main

import (
	"math"
	"path/filepath"
	"testing"
)

func TestOpeningUsesExistingStartAndKeepsLoadout(t *testing.T) {
	var mesh surfaceMesh
	aiTestFace(&mesh, 0, point{0, 0, 4}, point{180, 0, 4}, point{0, 140, 4})
	g, err := mesh.aiIndex()
	if err != nil {
		t.Fatal(err)
	}
	pods := []planting{
		{Label: "425: hev", Position: wu(point{80, 18, 6})},
		{Label: "426: hev", Position: wu(point{92, 18, 6})},
	}
	edits, err := openingStage(g, pods)
	if err != nil {
		t.Fatal(err)
	}
	if len(edits) != 2 || edits[0].Method != "scenario.move" || edits[1].Method != "scenario.set" ||
		edits[1].Params["field"] != "facing" {
		t.Fatalf("unexpected start edits %v", edits)
	}
	for _, edit := range edits {
		if edit.Params["block"] != "starting_locations" || edit.Params["index"] != 0 {
			t.Fatalf("unexpected subject %v", edit)
		}
	}
	pos := edits[0].Params["position"].([3]float64)
	if math.Abs(pos[2]-4/metres-.04) > 1e-6 {
		t.Fatalf("player feet %v do not match the saved surface", pos)
	}
	if _, err := openingStage(g, pods[:1]); err == nil {
		t.Fatal("missing pod accepted")
	}
	if _, err := openingStage(g, append(pods, planting{Position: pos})); err == nil {
		t.Fatal("occupied start accepted")
	}
}

func TestOpeningViewDetectsVerticalWallsButAllowsOverheadCover(t *testing.T) {
	var mesh surfaceMesh
	aiTestFace(&mesh, 5, point{4, -2, 0}, point{4, 2, 0}, point{4, 0, 4})
	aiTestFace(&mesh, 5, point{0, -6, 8}, point{10, -6, 8}, point{5, 6, 8})
	g, err := mesh.aiIndex()
	if err != nil {
		t.Fatal(err)
	}
	if g.openingView(point{0, 0, 2}, point{8, 0, 2}) || !g.openingView(point{0, 0, 5}, point{8, 0, 5}) {
		t.Fatal("incorrect line of sight")
	}
}

func TestOpeningSurvey(t *testing.T) {
	if *aiSurvey == "" {
		t.Skip("supply -fold-survey to verify the reopened start")
	}
	var m surfaceMesh
	var props []planting
	readJSON(filepath.Join(*aiSurvey, "finished-mesh.json"), &m)
	readJSON(filepath.Join(*aiSurvey, "finished-trees.json"), &props)
	g, err := m.aiIndex()
	if err != nil {
		t.Fatal(err)
	}
	edits, err := openingStage(g, props)
	if err != nil {
		t.Fatal(err)
	}
	eye := fromWU(edits[0].Params["position"].([3]float64)).add(point{Z: .56 * metres})
	yaw := edits[1].Params["value"].(float64)
	check := func(label string, target point) {
		t.Helper()
		d := dist(eye, target)
		offset := math.Remainder(math.Atan2(target.Y-eye.Y, target.X-eye.X)-yaw, 2*math.Pi)
		t.Logf("%s %.1f m away, %.1f° across, %.1f° up", label, d, offset*180/math.Pi, math.Atan2(target.Z-eye.Z, d)*180/math.Pi)
		if math.Abs(offset) > 33*math.Pi/180 || !g.openingView(eye, target) {
			t.Errorf("%s outside opening view", label)
		}
	}
	for _, prop := range props {
		if prop.Label == "425: hev" || prop.Label == "426: hev" {
			check(prop.Label, fromWU(prop.Position))
		}
	}
	check("bend", drives[1][7].add(point{Z: .6 * metres}))
	check("ford", fromWU([3]float64{-9, -12, 1.6}))
	check("aircraft approach", fromWU([3]float64{-47, -12, 27}))
	check("aircraft hover", fromWU([3]float64{-9, -12, 14}))
}
