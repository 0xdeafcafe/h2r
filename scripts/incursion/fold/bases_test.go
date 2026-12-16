package main

import (
	"math"
	"path/filepath"
	"reflect"
	"testing"
)

func TestBaseFit(t *testing.T) {
	var m surfaceMesh
	aiTestFace(&m, 0, point{-140, -110, 8}, point{0, -110, 8}, point{-140, 50, 8})
	g, err := m.aiIndex()
	if err != nil {
		t.Fatal(err)
	}
	b := baseBriefs[1]
	center := point{-85, -71, 8}
	approach := point{-85, -63.5, 8}
	fit := func(area aiArea, c point, want string) {
		t.Helper()
		s, why := b.fit(area, approach, c, math.Pi/2)
		if why != want {
			t.Fatalf("expected %q got %q", want, why)
		}
		if why == "" && (s.Exit == s.Entrance || s.Approach == s.Return || s.Cut+s.Fill > 1e-6) {
			t.Fatalf("bad court %+v", s)
		}
	}
	fit(aiArea{g: g}, center, "")
	fit(aiArea{g: g}, point{-85, -65, 8}, "road")
	fit(aiArea{g: g, scenery: []planting{{Position: wu(center)}}}, center, "scenery")
	fit(aiArea{g: g, plan: scenePlan{Jumps: []runout{{Lip: point{-108, -71, 8}}}}}, center, "reservation")
	// Both endpoints are well outside the plot but the approach crosses it.
	fit(aiArea{g: g, plan: scenePlan{Approach: point{-105, -71, 8}, Pods: []placement{object(6, point{-65, -71, 8}, 0, 0, 0, "pod")}}}, center, "reservation")
	aiTestFace(&m, 3, point{-88, -74, 8}, point{-82, -74, 8}, point{-88, -68, 8})
	wet, err := m.aiIndex()
	if err != nil {
		t.Fatal(err)
	}
	fit(aiArea{g: wet}, center, "obstruction")
}

func TestBaseNoSuitableGround(t *testing.T) {
	var m surfaceMesh
	aiTestFace(&m, 0, point{0, 0, 0}, point{3, 0, 0}, point{0, 3, 0})
	got, err := m.bases(scenePlan{}, nil)
	if err != nil || len(got.Sites) != 0 || len(got.Missing) != 3 {
		t.Fatalf("unavailable roles: %+v, %v", got, err)
	}
	if _, err := m.bases(scenePlan{}, []planting{{}}); err == nil {
		t.Error("accepted a different scene")
	}
}

func TestBaseSavedFold(t *testing.T) {
	if *aiSurvey == "" {
		t.Skip("supply -fold-survey to verify the reopened Fold")
	}
	var m surfaceMesh
	var saved []planting
	var plan scenePlan
	readJSON(filepath.Join(*aiSurvey, "finished-mesh.json"), &m)
	readJSON(filepath.Join(*aiSurvey, "finished-trees.json"), &saved)
	readJSON(filepath.Join(*aiSurvey, "rules-73.json"), &plan)
	report, err := m.bases(plan, saved)
	if err != nil {
		t.Fatal(err)
	}
	if len(report.Sites) != 3 || len(report.Missing) != 0 {
		t.Fatalf("incomplete Fold survey: %+v", report)
	}
	again, err := m.bases(plan, saved)
	if err != nil || !reflect.DeepEqual(again, report) {
		t.Fatal("unstable Fold choices")
	}
	g, err := m.aiIndex()
	if err != nil {
		t.Fatal(err)
	}
	a := aiArea{g, plan, saved}
	for i, s := range report.Sites {
		t.Logf("%s %.1f x %.1f at %.2f %.2f cut %.2f fill %.2f", s.Form, s.Width, s.Depth, s.Center.X, s.Center.Y, s.Cut, s.Fill)
		if s.Role != baseBriefs[2*i].role || s.ApproachGrade > math.Tan(math.Pi/12) {
			t.Fatalf("wrong role or grade %+v", s)
		}
		for _, ends := range [][2]point{{s.Entrance, s.Approach}, {s.Exit, s.Return}} {
			if _, why := a.walk(ends[0], ends[1]); why != "" {
				t.Fatalf("%s cannot return: %s", s.ID, why)
			}
		}
	}
}
