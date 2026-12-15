package main

import (
	"encoding/json"
	"math"
	"testing"
)

func mockSeed() S {
	return S{BSP: 2, Index: 17, Ring: []P{{-5, -1, 0}, {5, -1, 0}, {5, 1, 0}, {-5, 1, 0}}}
}
func distance(d float64) hit { return hit{Distance: &d} }

// x axis, two walls with unequal clearances, 4 covered steps, open ends.
func corridor(p, d P) hit {
	if d[2] < 0 {
		h := distance(p[2])
		h.Surface = &struct {
			BSP, Index int
			Class      string
			Plane      [4]float64
		}{BSP: 2, Class: "drawn", Plane: [4]float64{0, 0, 1, 0}}
		return h
	}
	if d[2] > 0 {
		if p[0] >= -2 && p[0] <= 4 {
			return distance(6 - p[2])
		}
		return hit{}
	}
	if d[1] == 0 {
		return hit{}
	}
	wall := 3.
	if d[1] < 0 {
		wall = -2.
	}
	return distance(math.Abs((wall-p[1])/d[1]) * math.Hypot(d[0], d[1]))
}
func TestBothEndsAndSchema(t *testing.T) {
	s := mockSeed()
	line := trace(corridor, s, nil)
	if len(line) != 8 {
		t.Fatalf("expected 4 covered plus 2 uncovered each end, got %d", len(line))
	}
	for i, want := range []string{"open", "mouth", "covered_run", "covered_run", "covered_run", "covered_run", "mouth", "open"} {
		row := record("map", s, line, i)
		if row["label"] != want || row["step"] != i || row["run"] != "map/2/17" || len(row) != 9 {
			t.Fatal(row)
		}
		if *line[i].left != 3 || *line[i].right != 2 || line[i].floor[0] != float64(i*2-6) {
			t.Fatal(line[i])
		}
		b, e := json.Marshal(row)
		if e != nil {
			t.Fatal(e)
		}
		var decoded J
		if e = json.Unmarshal(b, &decoded); e != nil {
			t.Fatal(e)
		}
		if (decoded["ceiling"] == nil) != (want != "covered_run") {
			t.Fatal(string(b))
		}
		if line[i].covered() && *line[i].ceiling != 6 {
			t.Fatal(string(b))
		}
	}
}
func TestBrokenLine(t *testing.T) {
	for label, stop := range map[string]probe{
		"no floor": func(p, d P) hit {
			if d[2] < 0 && p[0] >= 4 {
				return hit{}
			}
			return corridor(p, d)
		},
		"wall between": func(p, d P) hit {
			if p[0] == 2 && d[0] == 2 {
				return distance(.75)
			}
			return corridor(p, d)
		},
		"bsp transition": func(p, d P) hit {
			h := corridor(p, d)
			if p[0] >= 4 && h.Surface != nil {
				h.Surface.BSP = 3
			}
			return h
		},
		"low roof": func(p, d P) hit {
			if d[2] > 0 && p[0] >= 4 {
				return distance(.5)
			}
			return corridor(p, d)
		},
		"gap in cover": func(p, d P) hit {
			if d[2] > 0 && p[0] == 2 {
				return hit{}
			}
			return corridor(p, d)
		},
	} {
		t.Run(label, func(t *testing.T) {
			if line := trace(stop, mockSeed(), nil); len(line) > 0 {
				t.Fatal("broken segment counted as continuous")
			}
		})
	}
	if len(trace(corridor, mockSeed(), []P{{5, 0, 0}})) != 0 {
		t.Fatal("accepted duplicate")
	}
}
func TestLimits(t *testing.T) {
	calls := 0
	line := trace(func(p, d P) hit {
		calls++
		if d[2] > 0 {
			return distance(15.95)
		}
		return corridor(p, d)
	}, mockSeed(), nil)
	if len(line) != 25 || calls != 130 {
		t.Fatal(len(line), calls)
	}
}
