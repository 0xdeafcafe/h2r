package main

import (
	"fmt"
	"math"
	"strings"
)

// Keep the campaign player's weapons, team and player type. The player
// starts just uphill of the open pods, looking west over the river.
func opening(meshFile, sceneryFile, output string) {
	var mesh surfaceMesh
	var props []planting
	readJSON(meshFile, &mesh)
	readJSON(sceneryFile, &props)
	g, err := mesh.aiIndex()
	if err != nil {
		panic(err)
	}
	edits, err := openingStage(g, props)
	if err != nil {
		panic(err)
	}
	writeJSON(output, edits)
}

func openingStage(g aiIndex, props []planting) ([]studioEdit, error) {
	var pods []point
	for _, prop := range props {
		if strings.HasSuffix(prop.Label, ": hev") {
			pods = append(pods, fromWU(prop.Position))
		}
	}
	if len(pods) != 2 {
		return nil, fmt.Errorf("expected a pair of existing spent pods, found %d", len(pods))
	}
	// The north trail runs uphill behind the two open doors. Keep them
	// to one side of the sightline across the river and the trail on
	// the other. The small turn towards the pods leaves both in frame.
	mid := pods[0].add(pods[1])
	start := point{mid.X/2 + 16, mid.Y/2 + 16, 0}
	aim := drives[2][0]
	if dist(start, aim) < 90 {
		return nil, fmt.Errorf("opening too close to the south ford")
	}
	yaw := math.Atan2(aim.Y-start.Y, aim.X-start.X) + .11
	area := aiArea{g: g, scenery: props}
	path, why := area.walk(start, (runout{start, yaw}).at(9, 0))
	if why != "" {
		return nil, fmt.Errorf("opening approach blocked by %s", why)
	}
	eye := path[0].add(point{Z: .6 * metres})
	approach := drives[1][7]
	approach.Z, _, _ = g.floor(approach)
	approach.Z += .6 * metres
	for _, target := range []point{pods[0], pods[1], approach} {
		bearing := math.Atan2(target.Y-eye.Y, target.X-eye.X)
		if math.Cos(bearing-yaw) < math.Cos(33*math.Pi/180) || !g.openingView(eye, target) {
			return nil, fmt.Errorf("opening misses a pod or the north approach at %v", target)
		}
	}
	pos := wu(path[0])
	pos[2] += .04
	return []studioEdit{
		{"scenario.move", op{"block": "starting_locations", "index": 0, "position": pos}, nil},
		{"scenario.set", op{"block": "starting_locations", "index": 0, "field": "facing", "value": yaw}, nil},
	}, nil
}

// The index expands every triangle by more than the sample spacing.
// Intersect the actual segment so even a vertical wall can block the view.
func (g aiIndex) openingView(eye, target point) bool {
	if math.IsInf(target.Z, 0) {
		return false
	}
	dot := func(a, b point) float64 { return a.X*b.X + a.Y*b.Y + a.Z*b.Z }
	ray := target.sub(eye)
	n := max(1, int(math.Ceil(dist(eye, target)/aiStep)))
	for i := 0; i <= n; i++ {
		t := float64(i) / float64(n)
		p := point{mix(eye.X, target.X, t), mix(eye.Y, target.Y, t), mix(eye.Z, target.Z, t)}
		for _, face := range g.near(p) {
			ab, ac := face.b.sub(face.a), face.c.sub(face.a)
			h := ray.cross(ac)
			det := dot(ab, h)
			if math.Abs(det) < 1e-8 {
				continue
			}
			s := eye.sub(face.a)
			q := s.cross(ab)
			u, v, f := dot(s, h)/det, dot(ray, q)/det, dot(ac, q)/det
			if u >= 0 && v >= 0 && u+v <= 1 && f >= 0 && f <= 1 {
				return false
			}
		}
	}
	return true
}
