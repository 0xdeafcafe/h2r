package main

import (
	"flag"
	"math"
	"path/filepath"
	"reflect"
	"testing"
)

var aiSurvey = flag.String("fold-survey", "", "directory with finished Fold mesh, scenery and seed 73 rules")

// These tiny test triangles isolate water, overlap and shoulder cases which
// a particular generated valley need not contain.
func aiTestFace(m *surfaceMesh, mat int, a, b, c point) {
	f := surfaceFace{ID: len(m.Faces), Material: mat}
	for _, p := range []point{a, b, c} {
		i := len(m.Verts)
		m.Verts = append(m.Verts, struct {
			ID       int
			Position [3]float64
		}{i, wu(p)})
		f.Verts = append(f.Verts, i)
	}
	m.Faces = append(m.Faces, f)
}

func TestAIWalk(t *testing.T) {
	from, to := point{0, 0, 0}, point{10, 0, 0}
	check := func(m surfaceMesh, plan scenePlan, saved []planting, ok bool) {
		t.Helper()
		g, err := m.aiIndex()
		if err != nil {
			t.Fatal(err)
		}
		a := aiArea{g, plan, saved}
		path, why := a.walk(from, to)
		if (why == "") != ok {
			t.Fatalf("expected valid=%v got %q", ok, why)
		}
		if ok {
			reverse, why := a.walk(to, from)
			if why != "" || len(path) != len(reverse) {
				t.Fatalf("reverse failed: %s", why)
			}
			for i, p := range path {
				q := reverse[len(path)-1-i]
				if dist(p, q) > 1e-6 || math.Abs(p.Z-q.Z) > 1e-6 {
					t.Fatal("different return path")
				}
			}
		}
	}
	var m surfaceMesh
	aiTestFace(&m, 0, point{-10, -10, 0}, point{30, -10, 0}, point{-10, 30, 0})
	check(m, scenePlan{}, nil, true)
	check(m, scenePlan{}, []planting{{Position: wu(point{4, 1, 0})}}, false)
	check(m, scenePlan{Jumps: []runout{{Lip: from}}}, nil, false)
	var thin surfaceMesh
	aiTestFace(&thin, 0, point{-10, -1, 0}, point{30, -1, 0}, point{-10, 2, 0})
	check(thin, scenePlan{}, nil, false)
	var steep surfaceMesh
	aiTestFace(&steep, 0, point{-10, -10, -3}, point{30, -10, 9}, point{-10, 30, -3})
	check(steep, scenePlan{}, nil, false)
	for _, tc := range []struct {
		mat int
		z   float64
		ok  bool
	}{{3, -5, true}, {3, 0, false}, {5, 2, false}, {5, 12, true}} {
		q := m
		aiTestFace(&q, tc.mat, point{3, -3, tc.z}, point{8, -3, tc.z}, point{3, 4, tc.z})
		check(q, scenePlan{}, nil, tc.ok)
	}
	m.Faces[0].Verts[0] = 1000
	if _, err := m.aiIndex(); err == nil {
		t.Fatal("invalid index accepted")
	}
}

func TestAISavedFold(t *testing.T) {
	if *aiSurvey == "" {
		t.Skip("supply -fold-survey to verify the reopened map")
	}
	var m surfaceMesh
	var s []planting
	var plan scenePlan
	readJSON(filepath.Join(*aiSurvey, "finished-mesh.json"), &m)
	readJSON(filepath.Join(*aiSurvey, "finished-trees.json"), &s)
	readJSON(filepath.Join(*aiSurvey, "rules-73.json"), &plan)
	got, err := m.ai(plan, s)
	if err != nil {
		t.Fatal(err)
	}
	roads := [2]int{}
	posts := 0
	for _, site := range got.Sites {
		roads[site.Road]++
		posts += len(site.Posts)
		if len(site.Posts) < 6 || len(site.Paths) != len(site.Posts) {
			t.Fatalf("incomplete %s", site.ID)
		}
		for i, p := range site.Posts {
			z, _, mat := m.floor(p.X, p.Y)
			path := site.Paths[i]
			if mat < 0 || math.Abs(z-p.Z) > .001 || path[0] != site.Approach || path[len(path)-1] != p {
				t.Fatalf("floating or disconnected %s", site.ID)
			}
		}
	}
	t.Logf("sites by road %v, %d posts, rejected %v", roads, posts, got.Rejected)
	if roads[0] == 0 || roads[1] == 0 {
		t.Fatal("missing bank")
	}
	again, err := m.ai(plan, s)
	if err != nil || !reflect.DeepEqual(got, again) {
		t.Fatal("not reproducible", err)
	}
	s[0].Position[0] += 1
	if _, err := m.ai(plan, s); err == nil {
		t.Fatal("accepted stale scenery")
	}
}

func TestFordRequiresLocalPosts(t *testing.T) {
	bank := drives[2][0]
	near := point{bank.X, bank.Y - 10, 1}
	s := aiSite{Approach: near, Posts: []point{near, near, near, near, near, near}}
	report := aiReport{Sites: []aiSite{{Road: 1, Approach: near, Posts: s.Posts}, {Approach: point{bank.X + 80, bank.Y - 2, 0}, Posts: s.Posts}, {Approach: near, Posts: s.Posts[:5]}}}
	if _, err := report.ford("patrol"); err == nil {
		t.Fatal("used the wrong bank or an incomplete site")
	}
	report.Sites = append(report.Sites, s)
	ops, err := report.ford("")
	if err != nil || len(ops) != 11 {
		t.Fatal(ops, err)
	}
	if ops[10].Method != "script.compile" || ops[10].Params["apply"] != true {
		t.Fatal("the empty campaign needs a startup fade")
	}
	if got := ops[4].Params["fields"].(op)["position"].([3]float64); got[0] != near.X/metres || got[2] != near.Z/metres+.04 {
		t.Fatal("wrong placement", got)
	}
	withGround, err := report.ford("patrol")
	if err != nil || len(withGround) != len(ops)+1 || !reflect.DeepEqual(withGround[:len(ops)], ops) {
		t.Fatal("navigation changed the encounter", err)
	}
	last := withGround[len(ops)]
	if last.Method != "nav.build" || last.Params["dir"] != "patrol" || last.Params["anchor"] != ops[4].Params["fields"].(op)["position"] {
		t.Fatal("navigation must use the first surveyed post", last)
	}
}
