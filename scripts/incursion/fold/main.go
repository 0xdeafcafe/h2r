// Fold authors a new Studio structure in metres. Only the three named fixtures
// come from Studio exports. Neither source contributes ground, sky or water.
package main

import (
	"bufio"
	"encoding/json"
	"fmt"
	"math"
	"os"
	"path/filepath"
	"slices"
)

type point struct{ X, Y, Z float64 }
type uv struct{ U, V float64 }
type corner struct {
	point
	uv
	normal point
}

func (p point) sub(q point) point { return point{p.X - q.X, p.Y - q.Y, p.Z - q.Z} }
func (p point) add(q point) point { return point{p.X + q.X, p.Y + q.Y, p.Z + q.Z} }
func (p point) cross(q point) point {
	return point{p.Y*q.Z - p.Z*q.Y, p.Z*q.X - p.X*q.Z, p.X*q.Y - p.Y*q.X}
}
func (p point) unit() point {
	d := math.Sqrt(p.X*p.X + p.Y*p.Y + p.Z*p.Z)
	if d == 0 {
		return point{0, 0, 1}
	}
	return point{p.X / d, p.Y / d, p.Z / d}
}

type mesh struct {
	*bufio.Writer
	material string
	count    int
}

func (m *mesh) face(mat string, t [3]corner) {
	if m.material != mat {
		fmt.Fprintln(m, "usemtl", mat)
		m.material = mat
	}
	for _, p := range t {
		fmt.Fprintf(m, "v %.6f %.6f %.6f\nvt %.7f %.7f\nvn %.6f %.6f %.6f\n", p.X, p.Y, p.Z, p.U, 1-p.V, p.normal.X, p.normal.Y, p.normal.Z)
	}
	fmt.Fprint(m, "f")
	for range 3 {
		m.count++
		fmt.Fprintf(m, " %d/%d/%d", m.count, m.count, m.count)
	}
	fmt.Fprintln(m)
}
func writeJSON(name string, v any) {
	b, err := json.MarshalIndent(v, "", "  ")
	if err != nil {
		panic(err)
	}
	if err = os.WriteFile(name, b, 0644); err != nil {
		panic(err)
	}
}
func main() {
	if len(os.Args) == 6 && os.Args[1] == "spaces" {
		if err := spaces(os.Args[2], os.Args[3], os.Args[4], os.Args[5]); err != nil {
			panic(err)
		}
		return
	}
	if len(os.Args) == 5 && os.Args[1] == "opening" {
		opening(os.Args[2], os.Args[3], os.Args[4])
		return
	}
	if len(os.Args) == 5 && os.Args[1] == "grunts" {
		edits, err := fordGrunts(os.Args[2], os.Args[3], nil)
		if err != nil {
			panic(err)
		}
		writeJSON(os.Args[4], edits)
		return
	}
	if (len(os.Args) == 4 || len(os.Args) == 5 || len(os.Args) == 7) && os.Args[1] == "ford" {
		var report aiReport
		readJSON(os.Args[2], &report)
		var destination string
		if len(os.Args) >= 5 {
			destination = os.Args[4]
		}
		ops, err := report.ford(destination)
		if err != nil {
			panic(err)
		}
		if len(os.Args) == 7 {
			overlay, err := fordGrunts(os.Args[5], os.Args[6], report.fordSite())
			if err != nil {
				panic(err)
			}
			// Keep the startup script and navigation export last.
			ops = slices.Insert(ops, len(ops)-2, overlay...)
		}
		writeJSON(os.Args[3], ops)
		return
	}
	if len(os.Args) == 5 && os.Args[1] == "rechart" {
		rechart(os.Args[2], os.Args[3], os.Args[4])
		return
	}
	if len(os.Args) == 5 && os.Args[1] == "stream" {
		stream(os.Args[2], os.Args[3], os.Args[4])
		return
	}
	if len(os.Args) == 6 && (os.Args[1] == "bases" || os.Args[1] == "ai") {
		var m surfaceMesh
		var plan scenePlan
		var saved []planting
		readJSON(os.Args[2], &m)
		readJSON(os.Args[3], &plan)
		readJSON(os.Args[4], &saved)
		var report any
		var err error
		if os.Args[1] == "ai" {
			report, err = m.ai(plan, saved)
		} else {
			report, err = m.bases(plan, saved)
		}
		if err != nil {
			panic(err)
		}
		writeJSON(os.Args[5], report)
		return
	}
	if (len(os.Args) == 4 || len(os.Args) == 5) && os.Args[1] == "audit" {
		var m surfaceMesh
		var plan scenePlan
		readJSON(os.Args[2], &m)
		readJSON(os.Args[3], &plan)
		if len(os.Args) == 5 {
			var saved []planting
			readJSON(os.Args[4], &saved)
			if err := plan.checkScenery(saved); err != nil {
				panic(err)
			}
			fmt.Println("matched scenery positions", len(saved))
		}
		if err := m.audit(plan); err != nil {
			panic(err)
		}
		m.survey()
		for _, j := range plan.Jumps {
			m.profile(j)
		}
		return
	}
	if len(os.Args) == 7 && os.Args[1] == "landscape" {
		landscape(os.Args[2:])
		return
	}
	if len(os.Args) == 5 && os.Args[1] == "settle" {
		var m surfaceMesh
		var trees []planting
		readJSON(os.Args[2], &m)
		readJSON(os.Args[3], &trees)
		m.survey()
		writeJSON(os.Args[4], m.settle(trees))
		return
	}
	if len(os.Args) == 4 && os.Args[1] == "pass" {
		environment(os.Args[2], os.Args[3])
		return
	}
	if len(os.Args) != 5 {
		panic("fold <a30 bsp 0.glb> <a50 bsp 0.glb> <coag_grass.png> <new directory>")
	}
	dir := os.Args[4]
	if err := os.Mkdir(dir, 0755); err != nil {
		panic(err)
	}
	f, err := os.Create(filepath.Join(dir, "fold.obj"))
	if err != nil {
		panic(err)
	}
	grass, err := os.ReadFile(os.Args[3])
	if err != nil {
		panic(err)
	}
	if err = os.WriteFile(filepath.Join(dir, "coag_grass.png"), grass, 0644); err != nil {
		panic(err)
	}
	if err = os.WriteFile(filepath.Join(dir, "fold.mtl"), []byte("newmtl coag_grass\nmap_Kd coag_grass.png\n"), 0644); err != nil {
		panic(err)
	}
	m := &mesh{Writer: bufio.NewWriter(f)}
	fmt.Fprintln(m, "mtllib fold.mtl")
	ground := m.valley()
	fixtures := m.fixtures(os.Args[1], os.Args[2])
	if err = m.Flush(); err != nil {
		panic(err)
	}
	if err = f.Close(); err != nil {
		panic(err)
	}
	writeJSON(filepath.Join(dir, "fixtures.json"), fixtures)
	writeJSON(filepath.Join(dir, "groves.json"), ground.groves())
	fmt.Println("triangles", m.count/3, "fixtures", fixtures)
}
