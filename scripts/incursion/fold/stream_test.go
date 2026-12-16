package main

import (
	"fmt"
	"os"
	"path/filepath"
	"testing"
)

func TestStreamNoLatePublication(t *testing.T) {
	b := streamBatch{footprints: []streamFootprint{{at: point{X: 90}, radius: 2}, {at: point{X: 100}, radius: 2}}}
	hidden := func(streamFootprint) bool { return false }
	for _, tc := range []struct {
		name string
		s    streamSample
	}{
		{"visible before publication", streamSample{}},
		{"missing observation", streamSample{lost: true}},
		{"occupied", streamSample{occupants: []point{{X: 100}}}},
		{"occupied", streamSample{at: point{X: 85}}},
	} {
		v := streamVisit{}
		v.observe(b, streamSample{}, .5, hidden)
		if v.Staged == nil || v.Published != nil {
			t.Fatalf("bad stage %+v", v)
		}
		tc.s.seconds = .5
		v.observe(b, tc.s, .5, func(f streamFootprint) bool { return tc.name == "visible before publication" && f.at.X == 100 })
		v.observe(b, streamSample{seconds: 4}, .5, hidden)
		if v.Quiet != tc.name || v.Published != nil {
			t.Fatalf("expected %s, got %+v", tc.name, v)
		}
	}
}

func TestStreamReverseAndReturn(t *testing.T) {
	hidden := func(streamFootprint) bool { return false }
	b := streamBatch{footprints: []streamFootprint{{at: point{X: 140}}}}
	var v streamVisit
	v.observe(b, streamSample{}, .5, hidden)
	v.observe(b, streamSample{seconds: .3, at: point{X: -130}}, .5, hidden)
	if v.Staged != nil {
		t.Fatal("unpublished work persisted out of range")
	}
	v.observe(b, streamSample{seconds: 1}, .5, hidden)
	v.observe(b, streamSample{seconds: 1.6}, .5, hidden)
	v.observe(b, streamSample{seconds: 2}, .5, func(streamFootprint) bool { return true })
	v.observe(b, streamSample{seconds: 4, lost: true}, .5, hidden)
	v.observe(b, streamSample{seconds: 8}, .5, hidden)
	if v.Published == nil || *v.Published != 1.6 || v.FirstSight == nil || *v.FirstSight != 2 || v.Quiet != "" {
		t.Fatalf("changed committed visit %+v", v)
	}
}

func TestStreamTour(t *testing.T) {
	route := streamTour()
	type edge [2]point
	seen := map[edge]bool{}
	for i := 1; i < len(route); i++ {
		seen[edge{route[i-1], route[i]}] = true
	}
	for _, road := range drives {
		for i := 1; i < len(road); i++ {
			if !seen[edge{road[i-1], road[i]}] || !seen[edge{road[i], road[i-1]}] {
				t.Fatalf("missing segment %v", road[i-1:i+1])
			}
		}
	}
}

// Opt in with Studio's local geometry and scene exports. Keep those
// assets outside the repository.
func TestStreamExports(t *testing.T) {
	dir := os.Getenv("FOLD_EXPORTS")
	if dir == "" {
		t.Skip("set FOLD_EXPORTS to the directory holding Fold exports")
	}
	for _, seed := range []int{73, 42} {
		out := filepath.Join(t.TempDir(), "trace.json")
		stream(filepath.Join(dir, "finished-mesh.json"), filepath.Join(dir, fmt.Sprintf("rules-%d.json", seed)), out)
		var report struct {
			Seed int
			Runs []streamReplay
		}
		readJSON(out, &report)
		if report.Seed != seed || len(report.Runs) != 2 {
			t.Fatal("missing replay")
		}
		for _, r := range report.Runs {
			if r.Published == 0 || r.Revealed == 0 || r.Revisited == 0 || r.Quiet == 0 {
				t.Fatalf("seed %d missing replay cases", seed)
			}
			for _, v := range r.Visits {
				if v.Published != nil && (v.Staged == nil || *v.Published-*v.Staged < r.LatencySeconds || v.Quiet != "" || (v.FirstSight != nil && *v.FirstSight <= *v.Published)) {
					t.Fatalf("unsafe publication %+v", v)
				}
			}
		}
	}
}
