package main

import (
	"math"
	"os"
	"path/filepath"
	"testing"
)

func TestPanelUV(t *testing.T) {
	a := corner{point: point{-84, -94, 32}}
	b := corner{point: point{-74, -94, 32}}
	c := corner{point: point{-74, -89, 94}}
	d := corner{point: point{-84, -89, 94}}
	s, r := finPanel([3]corner{a, b, c}), finPanel([3]corner{a, c, d})
	if s[0].uv != r[0].uv || s[2].uv != r[1].uv {
		t.Fatal("split coplanar panel")
	}
	for i, v := range s {
		w := s[(i+1)%3]
		q := v.point.sub(w.point)
		if math.Abs(math.Hypot(v.U-w.U, v.V-w.V)*56-math.Sqrt(q.X*q.X+q.Y*q.Y+q.Z*q.Z)) > 1e-6 {
			t.Fatal("stretched panel", i)
		}
	}
	if !emitterShell("tower_metal_plain", s) || onPlinth(s) || emitterShell("tower_metal_trim", s) {
		t.Fatal("wrong finish")
	}
}

func TestSupportsAndSpine(t *testing.T) {
	for _, x := range []float64{135.6, 140.31, 171.69, 176.4} {
		foot := fixturePoint(point{x, 26, -54.34})
		ledge := fixturePoint(point{x, 26, -16.2})
		if foot.X != x || foot.Y != ledge.Y || foot.Y > 21 || foot.Z > -59 {
			t.Fatal("exposed foot", foot, ledge)
		}
	}
	joint := point{147, 8.106, -5}
	if fixturePoint(joint) != joint {
		t.Fatal("interior joint moved")
	}
	light := fixturePoint(point{-79.04, -90.93, 105.37})
	if light.Z >= 100 || light.Y <= -93 || light.Y > -91.5 {
		t.Fatal("spine width or height", light)
	}
}

func TestRippleMapping(t *testing.T) {
	for x := -300.; x < 272; x += 2 {
		for y := -100.; y < 120; y += 3 {
			a, b, c := currentUV(point{x, y, 0}), currentUV(point{x + .1, y, 0}), currentUV(point{x, y + .1, 0})
			if (b.U-a.U)*(c.V-a.V)-(c.U-a.U)*(b.V-a.V) <= 0 || a != currentUV(point{x, y, -5}) {
				t.Fatal("folded or split current", x, y)
			}
		}
	}
}

func TestReceiverFootings(t *testing.T) {
	dir := os.Getenv("FOLD_EXPORTS")
	if dir == "" {
		t.Skip("set FOLD_EXPORTS for the reopened terrain")
	}
	var m surfaceMesh
	readJSON(filepath.Join(dir, "finished-mesh.json"), &m)
	// Measure the design's four forward corners against the actual bank,
	// independent of whether the survey already includes the new supports.
	for _, x := range []float64{135.6, 140.31, 171.69, 176.4} {
		foot := fixturePoint(point{x, 26, -54.34})
		z, _, mat := m.floor(foot.X, foot.Y)
		if mat < 0 || z <= foot.Z || z > -32 {
			t.Fatal("floating or buried receiver", x, z, foot.Z)
		}
		t.Logf("x %.2f m: floor %.2f m, footing extends %.2f m below", x, z, z-foot.Z)
	}
}
