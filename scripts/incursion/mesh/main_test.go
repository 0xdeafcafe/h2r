package main

import (
	"math"
	"testing"
)

func TestCubeAndCut(t *testing.T) {
	s := shape{Mid: point{3, 5, 7}, Half: point{1, 2, 3}}
	p := s.planes(profile{})
	if len(mesh(p, s)) != 6 {
		t.Fatal("cube")
	}
	var x profile
	x[19] = .5
	if len(mesh(s.planes(x), s)) != 7 {
		t.Fatal("missing clipped corner")
	}
	if !blocks(p, point{0, 5, 7}, point{6, 5, 7}) || blocks(p, point{0, 5, 10}, point{6, 5, 10}) {
		t.Fatal("capsule sweep")
	}
}
func TestHiddenCorners(t *testing.T) {
	var a, b profile
	for i, n := range dirs {
		a[i] = .15
		b[i] = .15
		if dot(n, n) == 3 {
			b[i] = .65
		}
	}
	m := train([]profile{outlines(a)}, []profile{a}, 7)
	if complete(m, a) != complete(m, b) {
		t.Fatal("leaked corner")
	}
	if math.Abs(cornerError(a, b)-.25) > 1e-10 {
		t.Fatal("corner denominator")
	}
}
func TestTraining(t *testing.T) {
	var x, y profile
	x[0] = 1
	y[1] = 1
	xs := []profile{x, y}
	a, b := train(xs, xs, 7), train(xs, xs, 7)
	mean := profile{.5, .5}
	for _, sample := range xs {
		if a != b || mse(a.pass(sample, profile{}, 0), sample) >= mse(mean, sample) {
			t.Fatal("fit did not beat mean reproducibly")
		}
	}
}
