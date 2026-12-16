package main

import (
	"crypto/sha256"
	"encoding/json"
	"fmt"
	"math"
	"slices"
)

// Each batch is optional. The traversable mesh and every crossing are
// already resident. Keep the two halves of the pod incident together.
type streamFootprint struct {
	at             point
	radius, height float64
}

type streamBatch struct {
	ID         string
	Shrubs     []int `json:",omitempty"`
	Pods       []int `json:",omitempty"`
	footprints []streamFootprint
}

func streamBatches(plan scenePlan) []streamBatch {
	var out []streamBatch
	cells := map[[2]int]int{}
	for i, shrub := range plan.Shrubs {
		p := fromWU(shrub.Position)
		cell := [2]int{int(math.Floor(p.X / 24)), int(math.Floor(p.Y / 24))}
		j, ok := cells[cell]
		if !ok {
			j = len(out)
			cells[cell] = j
			out = append(out, streamBatch{ID: fmt.Sprintf("%d/verge/%d/%d", plan.Seed, cell[0], cell[1])})
		}
		b := &out[j]
		b.Shrubs = append(b.Shrubs, i)
		b.footprints = append(b.footprints, streamFootprint{p, 2 * shrub.Scale, 3 * shrub.Scale})
	}
	if len(plan.Pods) > 0 {
		b := streamBatch{ID: fmt.Sprintf("%d/pods", plan.Seed)}
		for i, p := range plan.Pods {
			b.Pods = append(b.Pods, i)
			b.footprints = append(b.footprints, streamFootprint{fromWU(p.Position), 3, 4})
		}
		out = append(out, b)
	}
	return out
}

// Panorama, including the rear view. Require two consecutive samples of
// terrain a metre above the sightline. Water and fog never hide a site.
func (g field) streamBlocked(eye, to point) bool {
	d := dist(eye, to)
	blocked := false
	for x := .5; x < d-.5; x += .5 {
		t := x / d
		q := g.at(coord(mix(eye.X, to.X, t)), coord(mix(eye.Y, to.Y, t)))
		if float64(q.z) > mix(eye.Z, to.Z, t)+1 {
			if blocked {
				return true
			}
			blocked = true
		} else {
			blocked = false
		}
	}
	return false
}

func (g field) streamVisible(eye point, f streamFootprint) bool {
	top := f.at.add(point{Z: f.height})
	for _, off := range []point{{}, {X: f.radius}, {X: -f.radius}, {Y: f.radius}, {Y: -f.radius}} {
		if !g.streamBlocked(eye, top.add(off)) {
			return true
		}
	}
	return false
}

type streamVisit struct {
	ID                            string
	Staged, Published, FirstSight *float64 `json:",omitempty"`
	Quiet                         string   `json:",omitempty"`
	Revisited                     bool
	approached, left              bool
}

type streamSample struct {
	seconds   float64
	at        point
	occupants []point
	lost      bool
}

// Once seen, even an empty place stays as seen. Only the unpublished
// candidate can change. A missing observation invalidates its sight history.
func (v *streamVisit) observe(b streamBatch, s streamSample, latency float64, visible func(streamFootprint) bool) {
	if v.Quiet != "" || v.FirstSight != nil {
		return
	}
	if s.lost && v.Published == nil {
		v.Quiet = "missing observation"
		return
	}
	close, busy := false, false
	for _, f := range b.footprints {
		d := dist(s.at, f.at)
		close = close || d <= 240
		busy = busy || d <= f.radius+6
		for _, p := range s.occupants {
			busy = busy || dist(p, f.at) <= f.radius+3
		}
		if visible(f) {
			v.FirstSight = &s.seconds
			if v.Published == nil {
				v.Quiet = "visible before publication"
			}
			return
		}
	}
	if v.Published != nil {
		return
	}
	if busy {
		v.Quiet = "occupied"
		return
	}
	if !close {
		v.Staged = nil
		return
	}
	if v.Staged == nil {
		v.Staged = &s.seconds
		return
	}
	if s.seconds-*v.Staged >= latency {
		v.Published = &s.seconds
	}
}

// Both banks, both directions, out and back across the actual ford.
// Use shared junction vertices so reversing needs no respawn or teleport.
func streamTour() []point {
	a, b, c := drives[0], drives[1], drives[2]
	i, j := slices.Index(a, c[0]), slices.Index(b, c[len(c)-1])
	if i < 0 || j < 0 {
		panic("ford disconnected from road")
	}
	back := func(p []point) []point { q := slices.Clone(p); slices.Reverse(q); return q }
	route := slices.Clone(a)
	for _, leg := range [][]point{back(a[i:]), c, back(b[:j+1]), b, back(b[j:]), back(c), back(a[:i+1])} {
		route = append(route, leg[1:]...)
	}
	return route
}

type streamReplay struct {
	SpeedMPS, TravelMetres, LatencySeconds float64
	Published, Revealed, Quiet, Revisited  int
	Visits                                 []streamVisit
}

func (g field) streamReplay(batches []streamBatch, route []point, speed, latency float64) (streamReplay, error) {
	r := streamReplay{SpeedMPS: speed, LatencySeconds: latency}
	for _, b := range batches {
		r.Visits = append(r.Visits, streamVisit{ID: b.ID})
	}
	for j := 1; j < len(route); j++ {
		a, b := route[j-1], route[j]
		length := dist(a, b)
		if length == 0 {
			continue
		}
		steps := int(math.Ceil(length / 2))
		for k := 0; k <= steps; k++ {
			if j > 1 && k == 0 {
				continue
			}
			f := float64(k) / float64(steps)
			p := point{X: mix(a.X, b.X, f), Y: mix(a.Y, b.Y, f)}
			p.Z = float64(g.at(coord(p.X), coord(p.Y)).z)
			if p.Z < -400 {
				return r, fmt.Errorf("road leaves the terrain at %v", p)
			}
			eye := p.add(point{Z: 2.6})
			s := streamSample{seconds: (r.TravelMetres + f*length) / speed, at: p}
			for i, batch := range batches {
				v := &r.Visits[i]
				v.observe(batch, s, latency, func(f streamFootprint) bool { return g.streamVisible(eye, f) })
				if v.Published != nil && !v.Revisited {
					d := math.Inf(1)
					for _, f := range batch.footprints {
						d = min(d, dist(p, f.at))
					}
					v.approached = v.approached || d <= 65
					v.left = v.left || (v.approached && d > 100)
					v.Revisited = v.left && d <= 65
				}
			}
		}
		r.TravelMetres += length
	}
	for _, v := range r.Visits {
		if v.Published != nil {
			r.Published++
			if v.FirstSight != nil {
				r.Revealed++
			}
			if v.Revisited {
				r.Revisited++
			}
		} else if v.Quiet != "" {
			r.Quiet++
		}
	}
	return r, nil
}

func streamDigest(data any) string {
	b, err := json.Marshal(data)
	if err != nil {
		panic(err)
	}
	return fmt.Sprintf("%x", sha256.Sum256(b))
}

func stream(meshFile, sceneFile, output string) {
	var m surfaceMesh
	var plan scenePlan
	readJSON(meshFile, &m)
	readJSON(sceneFile, &plan)
	g := m.raster()
	batches := streamBatches(plan)
	report := struct {
		Seed        int
		MeshSHA256  string
		SceneSHA256 string
		Batches     []streamBatch
		Runs        []streamReplay
	}{plan.Seed, streamDigest(m), streamDigest(plan), batches, nil}
	for _, speed := range []float64{22, 4} {
		r, err := g.streamReplay(batches, streamTour(), speed, .6)
		if err != nil {
			panic(err)
		}
		report.Runs = append(report.Runs, r)
		fmt.Printf("seed %d %.0f m/s %.0f m: %d batches, %d published, %d revealed, %d revisited, %d quiet\n", plan.Seed, speed, r.TravelMetres, len(batches), r.Published, r.Revealed, r.Revisited, r.Quiet)
	}
	writeJSON(output, report)
}
