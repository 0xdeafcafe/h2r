package main

import (
	"reflect"
	"strings"
	"testing"
)

func TestStrictSplit(t *testing.T) {
	a := record{ID: "a", Game: "halo2", Group: "one", Host: "forerunner", Setting: "terrain", Mentions: []string{"gap"}}
	b := a
	b.Game = "halo1"
	if _, err := fit("halo2", []record{a, b}); err == nil {
		t.Fatal("cross-game contamination")
	}
	b.Game = a.Game
	b.Exclude = "ambiguous"
	if _, err := fit("halo2", []record{a, b}); err == nil {
		t.Fatal("excluded record")
	}
}

func TestTitleWeightsAndNoFallback(t *testing.T) {
	a := record{Game: "halo1", Group: "one", Host: "unknown", Setting: "terrain", Mentions: []string{"gap"}}
	b := a
	b.Group = "two"
	if learn([]record{a, a}).Motifs["gap"].Mean != nil {
		t.Fatal("duplicate study inflated support")
	}
	m, err := fit("halo1", []record{a, b, a})
	if err != nil {
		t.Fatal(err)
	}
	e := m.Overall.Motifs["gap"]
	if e.Groups != 2 || e.Hits != 3 || e.Mean == nil || *e.Mean != 0.75 || e.SD == nil {
		t.Fatalf("incorrect posterior %+v", e)
	}
	if m.Cells["human/terrain"].Motifs["gap"].Mean != nil || m.Overall.Motifs["camp"].Mean != nil {
		t.Fatal("unsupported cell borrowed support")
	}
}
func TestLocalAttribution(t *testing.T) {
	for _, id := range []string{"book-085", "book-999"} {
		r := record{ID: id}
		book(&r, "Human landing. Mixed scenes from Halo 1 and Halo 2.")
		if r.Exclude == "" || r.Game != "" {
			t.Fatal(r)
		}
	}
	r := record{ID: "book-087"}
	book(&r, "Upper screenshot of Blood Gulch: grass. Lower screenshot of a tall tower.")
	if r.Game != "halo1" || !reflect.DeepEqual(r.Mentions, []string{"ecology"}) {
		t.Fatal(r)
	}
}
func TestOccupantIsNotBuilder(t *testing.T) {
	r := record{ID: "book-152"}
	book(&r, "Elite in a sunken court. Halo 2 E3 2003 demo.")
	if r.Host != "unknown" || !reflect.DeepEqual(r.Occupants, []string{"covenant"}) {
		t.Fatal(r)
	}
}
func TestMixedPageFrameBoundaries(t *testing.T) {
	r := record{ID: "book-085"}
	book(&r, "High Charity. Tall tower with gaps. Two screenshots of the Pillar of Autumn bridge: dark room, dense small amber and blue displays, a khaki wall panel.")
	if r.Game != "halo1" || r.Host != "human" || !reflect.DeepEqual(r.Mentions, []string{"built_surface", "lighting"}) {
		t.Fatal(r)
	}
	r.Use = "retrieval"
	if _, err := fit("halo1", []record{r}); err == nil {
		t.Fatal("retrieval row reached model")
	}
}

func TestSpatialMentionsRequirePhysicalEvidence(t *testing.T) {
	for _, tc := range []struct{ sentence, want string }{
		{"The separate view sets dark spires against pale rolling ground", ""},
		{"An elevation profile sits above a strip of changing landscape studies", ""},
		{"The oblique study shows overlaps obscured in plan", ""},
		{"A marked viewpoint sits between a dense belt of trees and a peak", ""},
		{"A projecting city has three districts and a repeated landscaped spine", ""},
		{"A high circling view holds crowd, vehicles and tower together", ""},
		{"Small occupied volumes hang at different heights against rock", "height"},
		{"A box projects past its supports with a comb of short uprights along its lower edge", "overhead"},
		{"A framed back wall with thick pale concrete slabs overhanging the court", "overhead"},
		{"Dark foreground trunks and cool openings frame elevated structures", "height"},
		{"A road rounds a turn near the marked distant reveal", "reveal"},
		{"From below, the underside hides part of the upper route", "overhead height reveal"},
		{"A low view between gridded blocks exposes the narrow passage beside the corner", "reveal"},
		{"The top of a large old structure shows over the hill", "reveal"},
	} {
		r := record{}
		observe(&r, tc.sentence)
		var got []string
		for _, m := range r.Mentions {
			switch m {
			case "overhead", "height", "reveal":
				got = append(got, m)
			}
		}
		if strings.Join(got, " ") != tc.want {
			t.Errorf("%q gave %v, want %q", tc.sentence, got, tc.want)
		}
	}
}
