package main

import (
	"encoding/json"
	"reflect"
	"strings"
	"testing"
)

func TestRead(t *testing.T) {
	raw := `{"map":"a","bsp":0,"floor":true,"ring":[[0,0,0],[1,0,0],[1,1,1]]}
{"map":"a","bsp":0,"floor":true,"ring":[[1,0,0],[-0,0,0],[1,1,1]]}
{"map":"b","bsp":0,"floor":true,"ring":[[0,0,0],[1,0,0],[1,1,2]]}
{"map":"c","bsp":1,"floor":false}`
	sets, err := read(strings.NewReader(raw), "halo2")
	if err != nil || len(sets) != 2 || len(sets[key{"a", 0}]) != 1 || len(audit(sets).Pairs) != 0 {
		t.Fatal(sets, err)
	}
	if _, err := read(strings.NewReader(raw), ""); err == nil {
		t.Fatal("missing game accepted")
	}
	if _, err := read(strings.NewReader(strings.Replace(raw, "{", `{"game":"halo1",`, 1)), "halo2"); err == nil {
		t.Fatal("conflicting game accepted")
	}
}
func TestOverlap(t *testing.T) {
	sets := map[key]set{
		{"a", 0}: {{1}: true, {2}: true, {3}: true, {4}: true, {5}: true, {6}: true},
		{"b", 0}: {{1}: true, {2}: true, {3}: true, {4}: true, {7}: true},
		{"c", 0}: {{7}: true, {8}: true},
		{"d", 1}: {{9}: true},
	}
	r := audit(sets)
	if len(r.Pairs) != 2 || r.Pairs[0].Shared != 4 || !r.Plan[1].Omit || r.Plan[2].Repeated != 0 || !reflect.DeepEqual(r.Folds, [][]string{{"a", "b", "c"}, {"d"}}) {
		t.Fatal(r)
	}
	bytes, _ := json.Marshal(r)
	for _, s := range []string{"ring", "center", "vertices", "links", "digest"} {
		if strings.Contains(string(bytes), s) {
			t.Fatal(string(bytes))
		}
	}
}
