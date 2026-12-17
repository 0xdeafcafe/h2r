package main

import (
	"fmt"
	"math"
	"path/filepath"
	"slices"
)

// Tag indices can move after a structure import. Stage changes by full
// name so the same edit resolves on a rebuilt Fold. The Studio client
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
	const shaders = `shad:scenarios\shaders\solo\deltatemple\`
	const tiles = `scenarios\bitmaps\solo\deltatemple\`
	const grass = `shad:scenarios\solo\incursion_fold\shaders\import\coag_grass`
	const ground = `scenarios\solo\incursion_fold\bitmaps\import\coag_grass`
	const gravel = shaders + "granite_mossy"
	shader(gravel, "bitmap", 2, "bitm:"+ground)
	shader(gravel, "bitmap", 0, `bitm:shaders\default_bitmaps\bitmaps\default_vector`)
	shader(gravel, "vector", 2, [4]int{188, 188})
	shader(grass, "bitmap", 3, "bitm:"+tiles+"granite_mossy")
	shader(grass, "vector", 2, [4]int{216, 216})
	bitmap(tiles+"granite_mossy", filepath.Join(root, "detail_dirt.png"))
	shader(shaders+"cliff_walls", "vector", 2, [4]int{20, 6})
	bitmap(tiles+"cliff_walls", filepath.Join(dir, "wall.png"))
	bitmap(ground, filepath.Join(dir, "ground.png"))
	for _, name := range []string{"plain", "dirty", "trim"} {
		bitmap(tiles+"tower_metal_"+name, filepath.Join(dir, "tower-"+name+".png"))
		shader(shaders+"tower_metal_"+name, "bitmap", 3, `bitm:shaders\default_bitmaps\bitmaps\default_detail`)
	}
	for _, fog := range []struct {
		field string
		value any
	}{
		{"color", [3]float64{.304, .34, .47}}, {"max_density", .70}, {"start_distance", 0}, {"opaque_distance", 213},
	} {
		add("tag.set", op{"tag": `736b7920:scenarios\skies\solo\deltatemple\sky_bsp_00`, "path": "fog_a[0]." + fog.field, "value": fog.value})
	}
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

// The campaign starter has one squad, one order, six positions and one
// start. Keep their indices stable. Choose the closest surveyed south
// approach to the ford and let the game choose its two separated posts.
func (a aiReport) ford(destination string) ([]studioEdit, error) {
	site := a.fordSite()
	if site == nil {
		return nil, fmt.Errorf("no surveyed south ford site for seed %d", a.Seed)
	}
	posts := site.Posts[:fordGuards]
	var edits []studioEdit
	set := func(target, fields op) {
		edits = append(edits, studioEdit{"encounters.edit", op{"op": "set", "target": target, "fields": fields}, nil})
	}
	set(op{"kind": "zone", "index": 0}, op{"name": "south_ford"})
	set(op{"kind": "order", "index": 0}, op{"name": "hold_south_bank"})
	set(op{"kind": "squad", "index": 0}, op{"name": "ford_guard", "initial_weapon": 0, "normal_count": 1, "legendary_count": 1})
	position := func(p point) [3]float64 {
		return [3]float64{p.X / metres, p.Y / metres, p.Z/metres + .04}
	}
	for i, p := range posts {
		pos := position(p)
		if i == 0 {
			set(op{"kind": "start", "squad": 0, "index": 0}, op{"position": pos, "facing": 1.55})
		}
		set(op{"kind": "position", "zone": 0, "index": i}, op{"position": pos})
	}
	if destination != "" && len(site.Pursuit) > 0 {
		edit := func(params op) {
			edits = append(edits, studioEdit{"encounters.edit", params, nil})
		}
		edit(op{"op": "add", "kind": "area", "zone": 0, "name": "ford_approach"})
		var previous point
		for i, path := range site.Pursuit {
			if len(path) < 2 || (i == 0 && !slices.Contains(posts, path[0])) ||
				(i > 0 && path[0] != previous) {
				return nil, fmt.Errorf("disconnected pursuit leg %d at %s", i, site.ID)
			}
			previous = path[len(path)-1]
			edit(op{"op": "add", "kind": "position", "zone": 0, "area": 1, "position": position(previous)})
		}
		edit(op{"op": "order", "order": 0, "set": "primary", "add": op{"zone": 0, "area": 1, "kind": 0}})
	}
	// A campaign starts behind a held fade. The empty template has no
	// builtin names. End the cinematic and release the camera before fading in.
	edits = append(edits, studioEdit{"script.compile", op{
		"source": "(script startup fold_open (#builtin:0 (#builtin:19 2) (#builtin:555) (#builtin:449 false) (#builtin:19 1) (#builtin:552 0 0 0 15)))",
		"apply":  true,
	}, nil})
	if destination != "" {
		params := op{"dir": destination, "anchor": position(posts[0])}
		if len(site.Pursuit) > 0 {
			params["title"] = fmt.Sprintf("Incursion Fold - Ford pursuit (%d)", a.Seed)
		}
		edits = append(edits, studioEdit{"nav.build", params, nil})
	}
	return edits, nil
}
