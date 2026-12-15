package main

import (
	"encoding/json"
	"testing"
)

func ptr[T any](v T) *T { return &v }

func fixture() (capture, *coverage) {
	c := capture{Map: "unit", Game: "halo2", Source: "disc", Origins: []string{"built", "built"}}
	c.Counts.Polys = ptr(6)
	c.Counts.Outside = ptr(4)
	c.Counts.Links = ptr(12)
	for i, id := range []int{2, 5} {
		x := float64(i)
		c.Polys = append(c.Polys, poly{BSP: ptr(1), Index: ptr(id), Poly: ptr(i), Outside: ptr(false), Center: &point{x + .5, .5, 0}, Verts: []point{{x, 0, 0}, {x + 1, 0, 0}, {x + 1, 1, 0}, {x, 1, 0}}})
		c.Links = append(c.Links, link{BSP: ptr(1), Index: ptr(10 + i), Link: ptr(i), From: ptr(id), To: ptr(7 - id), A: &point{1, 1, 0}, B: &point{1, 0, 0}, Kind: "walk", OneWay: ptr(false)})
	}
	return c, &coverage{inventory: inventory{Map: "unit", Game: "halo2", Mode: "mp"}}
}
func TestReciprocalWalkGlobalIndices(t *testing.T) {
	c, r := fixture()
	faces, err := adapt(c, r)
	if err != nil || len(faces) != 2 || r.Pairs != 1 || faces[0].Links[1] != faces[1].Links[3] || faces[0].Sector != 0 || faces[0].Index != 2 {
		t.Fatal(err, r, faces)
	}
}

func TestNoInventedPortal(t *testing.T) {
	for _, change := range []func(*capture){
		func(c *capture) { c.Links[0].Kind = "jump" },
		func(c *capture) { c.Links[1].OneWay = ptr(true) },
		func(c *capture) { c.Links = c.Links[:1] },
		func(c *capture) { c.Links[1].B = &point{1, .5, 0} },
		func(c *capture) { c.Polys[1].Verts[0][2] = .01 },
		func(c *capture) { c.Polys[1].Outside = ptr(true); c.Counts.Outside = ptr(5) },
		func(c *capture) { c.Polys[0].Verts = []point{{0, 0, 0}, {0, 1, 0}, {0, 2, 0}} },
	} {
		c, r := fixture()
		change(&c)
		_, err := adapt(c, r)
		if err != nil || r.Pairs != 0 {
			t.Fatal(err, r)
		}
	}
}
func TestWrongSourceAndBrokenIdentity(t *testing.T) {
	for _, change := range []func(*capture){
		func(c *capture) { c.Game = "halo1" },
		func(c *capture) { c.Navigation = "nav.pathfinding" },
		func(c *capture) { c.Map = "other" },
		func(c *capture) { c.Origins = nil },
		func(c *capture) { c.Polys[1].Index = ptr(2) },
		func(c *capture) { c.Links[0].From = ptr(0) },
		func(c *capture) { c.Links[1].BSP = ptr(0) },
		func(c *capture) { c.Counts.Polys = ptr(7) },
	} {
		c, r := fixture()
		change(&c)
		if _, err := adapt(c, r); err == nil {
			t.Fatal("invalid capture accepted")
		}
	}
}

func TestPriorAndCurrentFeaturesOnly(t *testing.T) {
	_, r := fixture()
	b, err := scalar("halo2", []byte(`{"game":"halo2","map":"unit","bsp":1,"run":"u","step":0,"area":8,"degree":2,"rise":0,"pinch":true,"next_area":17,"delta_area":4,"verts":[1]}`), map[string]*coverage{"unit": r})
	if err != nil {
		t.Fatal(err)
	}
	var result map[string]any
	if err := json.Unmarshal(b, &result); err != nil {
		t.Fatal(err)
	}
	if len(result) != 10 || result["mode"] != "mp" || result["source"] != "nav.bots" || result["pinch"] != nil || result["next_area"] != nil || result["verts"] != nil {
		t.Fatal(result)
	}
}

func TestStudioIdentityAndFilteredCounts(t *testing.T) {
	for _, test := range []struct {
		game, name, studio string
		ok                 bool
	}{
		{"halo1", "halo1_a", "a", true},
		{"halo1", "a", "halo1_a", true},
		{"halo3", "halo3_b", "b", true},
		{"halo3", "halo3_b", "halo1_b", false},
		{"halo2", "c", "halo2_c", false},
		{"halo2", "c", "other", false},
	} {
		c, r := fixture()
		c.Map = test.name
		r.Map = test.name
		c.Game = test.game
		r.Game = test.game
		c.StudioMap = test.studio
		c.RetainedLinks = ptr(2)
		c.RetainedPolys = ptr(2)
		_, err := adapt(c, r)
		if (err == nil) != test.ok || test.ok && (r.Identity != "matched" || r.LinkCheck != "retained_count") {
			t.Fatal(test, r, err)
		}
	}
	c, r := fixture()
	if _, err := adapt(c, r); err != nil || r.Identity != "unverified" || r.LinkCheck != "unverified" {
		t.Fatal(r, err)
	}
	for _, change := range []func(*capture){
		func(c *capture) { c.RetainedLinks = ptr(2); c.Links = c.Links[:1] },
		func(c *capture) { c.RetainedPolys = ptr(3) },
		func(c *capture) {
			c.Counts.Outside = ptr(0)
			c.Counts.Polys = ptr(2)
			c.Polys[0].Index = ptr(0)
			c.Polys[1].Index = ptr(1)
			c.Links = nil
		},
	} {
		c, r := fixture()
		change(&c)
		if _, err := adapt(c, r); err == nil {
			t.Fatal("truncated capture accepted")
		}
	}
}
