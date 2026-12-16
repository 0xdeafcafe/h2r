package main

import (
	"fmt"
	"math"
	"path/filepath"
)

// These are the map-local bindings from the initial Fold import. This list
// stages material and scenery changes after mesh.apply. The Studio client
// owns opening the matching document, checking geometry and deciding to save.
type studioEdit struct {
	Method      string `json:"method"`
	Params      op     `json:"params"`
	ExpectIndex *int   `json:"expect_index,omitempty"`
}

func (plan scenePlan) stage(base []planting, root, dir string) []studioEdit {
	if len(plan.Trees) != len(base) {
		panic("different scenery count")
	}
	var calls []studioEdit
	add := func(name string, p op) { calls = append(calls, studioEdit{name, p, nil}) }
	shader := func(tag, kind string, index int, value any) {
		add("shader.set", op{"tag": tag, "slot": op{"kind": kind, "index": index}, "value": value})
	}
	bitmap := func(id, path string) {
		abs, err := filepath.Abs(path)
		if err != nil {
			panic(err)
		}
		add("bitmap.import", op{"bitmap": id, "path": abs})
	}
	const grass = "0x012d1fb9"
	const gravel = "0xe31c01a8"
	shader(gravel, "bitmap", 2, `bitm:scenarios\solo\incursion_fold\bitmaps\import\coag_grass`)
	shader(gravel, "bitmap", 0, `bitm:shaders\default_bitmaps\bitmaps\default_vector`)
	shader(gravel, "vector", 2, [4]int{188, 188})
	shader(grass, "bitmap", 3, `bitm:scenarios\bitmaps\solo\deltatemple\granite_mossy`)
	shader(grass, "vector", 2, [4]int{216, 216})
	bitmap("0xe5a60432", filepath.Join(root, "detail_dirt.png"))
	shader("0xe31d01a9", "vector", 2, [4]int{20, 6})
	bitmap("0xe5a90435", filepath.Join(dir, "wall.png"))
	bitmap("0x012c1fb8", filepath.Join(dir, "ground.png"))
	if len(plan.Pods) > 0 {
		add("tag.set", op{"tag": `scen:objects\cinematics\human\hev\hev`, "path": "default_variant", "value": "no_door"})
	}
	for i, p := range plan.Trees {
		if p.Index != i || base[i].Index != i {
			panic(fmt.Sprintf("scenery index mismatch at %d", i))
		}
		for k, v := range p.Position {
			if math.Abs(v-base[i].Position[k]) > .001 {
				add("scenario.move", op{"block": "scenery", "index": i, "position": p.Position})
				break
			}
		}
	}
	next := len(base)
	place := func(p grove, rot [3]float64) {
		index := next
		next++
		add("scenario.add", op{"block": "scenery", "position": p.Position, "facing": p.Yaw})
		calls[len(calls)-1].ExpectIndex = &index
		set := func(field string, value any) {
			add("scenario.set", op{"block": "scenery", "index": index, "field": field, "value": value})
		}
		set("palette index", p.Palette)
		set("scale", p.Scale)
		set("rotation", rot)
	}
	for _, p := range plan.Shrubs {
		place(p, [3]float64{p.Yaw, 0, 0})
	}
	for _, group := range [][]placement{plan.Pods, plan.Spray} {
		for _, p := range group {
			place(p.grove, p.Rot)
		}
	}
	return calls
}

// Compare the reopened Studio scenery block with the placement order. The
// native format stores single-precision positions in world units.
func (plan scenePlan) checkScenery(saved []planting) error {
	var want [][3]float64
	for _, p := range plan.Trees {
		want = append(want, p.Position)
	}
	for _, p := range plan.Shrubs {
		want = append(want, p.Position)
	}
	for _, group := range [][]placement{plan.Pods, plan.Spray} {
		for _, p := range group {
			want = append(want, p.Position)
		}
	}
	if len(want) != len(saved) {
		return fmt.Errorf("expected %d scenery placements, found %d", len(want), len(saved))
	}
	for i, p := range want {
		if saved[i].Index != i {
			return fmt.Errorf("unexpected index %d at row %d", saved[i].Index, i)
		}
		for axis, v := range p {
			if math.Abs(v-saved[i].Position[axis]) > .0011 {
				return fmt.Errorf("scenery %d expected %v, found %v", i, p, saved[i].Position)
			}
		}
	}
	return nil
}
