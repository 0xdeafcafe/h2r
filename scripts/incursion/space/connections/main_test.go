package main

import (
	"bytes"
	"encoding/json"
	"math"
	"strings"
	"testing"
)

func corridor(n int) graph {
	var g graph
	for i := 0; i < n; i++ {
		x := float64(i) * 5
		g = append(g, sector{Map: "level", Index: i, Sector: i, Floor: true, Center: point{x, 0, x * .1},
			Ring:  []point{{x - 2.5, -1, (x - 2.5) * .1}, {x + 2.5, -1, (x + 2.5) * .1}, {x + 2.5, 1, (x + 2.5) * .1}, {x - 2.5, 1, (x - 2.5) * .1}},
			Links: []int{n + 1 + 2*i, i + 1, n + 2 + 2*i, i}})
	}
	return g
}
func input(g graph) *bytes.Buffer {
	b := new(bytes.Buffer)
	for _, s := range g {
		if err := json.NewEncoder(b).Encode(s); err != nil {
			panic(err)
		}
	}
	return b
}
func TestDeterministicSpacingCap(t *testing.T) {
	for _, n := range []int{1, 2, 3, 7, 500} {
		g := corridor(n)
		var a, b bytes.Buffer
		if err := convert(input(g), &a, "halo2", false); err != nil {
			t.Fatal(err)
		}
		for i := range g {
			g[i].Game = "halo2"
		}
		for i := 0; i < n/2; i++ {
			g[i], g[n-i-1] = g[n-i-1], g[i]
		}
		if err := convert(input(g), &b, "", false); err != nil || a.String() != b.String() {
			t.Fatal(n, err)
		}
		count := bytes.Count(a.Bytes(), []byte("\n"))
		if n < 3 && count != 0 || n >= 3 && n < 8 && count != n || n == 500 && count != 400 {
			t.Fatalf("%d sectors yielded %d stations", n, count)
		}
		d := json.NewDecoder(&a)
		for d.More() {
			var r row
			if err := d.Decode(&r); err != nil {
				t.Fatal(err)
			}
			if r.Game != "halo2" || r.Area < 8 || r.Area > 16 || r.Step == 0 && r.Rise != 0 || r.Step > 0 && math.Abs(r.Rise-5/math.Sqrt(101)) > 1e-8 {
				t.Fatal(r)
			}
		}
	}
}

func TestAmbiguousAndDisconnected(t *testing.T) {
	for _, damage := range []func(graph){
		func(g graph) { g[2].Links[1] = 1 },
		func(g graph) { g[1].Floor = false },
		func(g graph) { g[1].Ring[0][0] += .01 },
		func(g graph) { g[1].BSP = 1 },
		func(g graph) { g[1].Map = "elsewhere" },
	} {
		g := corridor(3)
		damage(g)
		var b bytes.Buffer
		if err := convert(input(g), &b, "halo2", false); err != nil || b.Len() != 0 {
			t.Fatal(err, b.String())
		}
	}
}

func TestDiscUnionAndCycle(t *testing.T) {
	big := sector{Ring: []point{{-100, -100, 0}, {100, -100, 0}, {100, 100, 0}, {-100, 100, 0}}}
	g := graph{big, big, big, big}
	link := func(i, j int, x float64) {
		g[i].edges = append(g[i].edges, edge{j, point{x, -1, 0}, point{x, 1, 0}})
		g[j].edges = append(g[j].edges, edge{i, point{x, -1, 0}, point{x, 1, 0}})
	}
	link(0, 1, 1)
	link(0, 2, 1)
	link(0, 3, 2)
	link(1, 2, 5)
	r := g.measure(station{})
	if r.Area < 44 || r.Area > math.Pi*16 || r.Area != footprint(point{}, g, []int{0}) || !r.Branch || r.Rejoin || r.Degree != 3 {
		t.Fatal(r)
	}
	link(1, 2, 2)
	if !g.measure(station{}).Rejoin {
		t.Fatal("missing local cycle")
	}
}

func TestGame(t *testing.T) {
	for _, args := range [][2]string{{"", ""}, {"halo1", "halo2"}, {"halo2", "halo1"}} {
		g := corridor(3)
		g[0].Game = args[0]
		if err := convert(input(g), new(bytes.Buffer), args[1], false); err == nil || !strings.Contains(err.Error(), "halo2") {
			t.Fatal(args, err)
		}
	}
}

func TestSubpixelRunRejected(t *testing.T) {
	g := corridor(4)
	for _, s := range g {
		for i := range s.Ring {
			s.Ring[i][1] *= .01
		}
	}
	var out bytes.Buffer
	if err := convert(input(g), &out, "halo2", false); err != nil || out.Len() != 0 {
		t.Fatal(err, out.String())
	}
}

func TestExcludeAllCopies(t *testing.T) {
	a, b, c := corridor(4), corridor(4), corridor(4)
	for i := range b {
		b[i].Map = "other"
		c[i].BSP = 1
		for j := range b[i].Ring {
			b[i].Ring[j][0] += 100
		}
	}
	b[2].Ring = append([]point(nil), a[2].Ring...)
	b[2].Ring[0], b[2].Ring[1] = b[2].Ring[1], b[2].Ring[0]
	groups := map[group]graph{{"level", 0}: a, {"level", 1}: c, {"other", 0}: b}
	if n := excludeShared(groups); n != 9 || b[2].Floor || !b[0].Floor {
		t.Fatal(n)
	}
	for i := range a {
		if a[i].Floor || c[i].Floor {
			t.Fatal(i)
		}
	}
	x, y := corridor(5), corridor(5)
	for i := range y {
		y[i].Map = "second"
	}
	var result bytes.Buffer
	if err := convert(input(append(x, y...)), &result, "halo2", true); err != nil || result.Len() != 0 {
		t.Fatal(err, result.String())
	}
}
