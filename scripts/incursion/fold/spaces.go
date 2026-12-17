package main

import (
	"fmt"
	"math"
	"path/filepath"
	"slices"
)

// Studio plan brief 80e7eae959ca (valley-landmarks, forerunner-terrain,
// forerunner-buried-works). Structural sections for a wireframe fit.
// Measure the supplied Studio
// selections in metres. Only the section dimensions and bevels feed the new
// assemblies. Source faces, texture coordinates and textures stay in Studio.
type section struct {
	width, depth, height, bevel, lip float64
}

func measureSection(catalog, exports string, number int) (section, error) {
	var rows map[string]struct {
		Selection struct{ IDs []int }
		Bounds    struct{ Min, Max [3]float64 }
		Materials []int
	}
	readJSON(filepath.Join(catalog, "catalogue.json"), &rows)
	target := fmt.Sprintf("cluster:81f01fa4:%d", number)
	row := rows[target]
	var src surfaceMesh
	readJSON(filepath.Join(exports, target+".json"), &src)
	var corners []point
	for _, i := range row.Selection.IDs {
		if i < 0 || i >= len(src.Faces) || src.Faces[i].ID != i || !slices.Contains(row.Materials, src.Faces[i].Material) {
			return section{}, fmt.Errorf("wrong source selection for %s", target)
		}
		for _, k := range src.Faces[i].Verts {
			if k < 0 || k >= len(src.Verts) || src.Verts[k].ID != k {
				return section{}, fmt.Errorf("missing corner on %s", target)
			}
			corners = append(corners, src.pos(k))
		}
	}
	if len(corners) == 0 {
		return section{}, fmt.Errorf("no selection for %s", target)
	}
	lo, hi := spaceBounds(corners)
	dims := hi.sub(lo)
	for axis, d := range []float64{dims.X, dims.Y, dims.Z} {
		if math.Abs(d-(row.Bounds.Max[axis]-row.Bounds.Min[axis])*metres) > .002 {
			return section{}, fmt.Errorf("selection bounds changed on %s", target)
		}
	}
	s := section{dims.X, dims.Y, dims.Z, dims.X, dims.Y}
	for _, p := range corners {
		if math.Abs(p.Y-hi.Y) < .001 {
			s.bevel = min(s.bevel, p.X-lo.X)
		}
		if math.Abs(p.X-lo.X) < .001 {
			s.lip = min(s.lip, hi.Y-p.Y)
		}
	}
	if s.bevel <= 0 || s.bevel >= dims.X/2 || s.lip <= 0 || s.lip >= dims.Y ||
		(number == 57 && s.lip >= dims.Y/2) {
		return section{}, fmt.Errorf("missing shoulders on %s", target)
	}
	return s, nil
}

func spaceBounds(v []point) (point, point) {
	lo, hi := v[0], v[0]
	for _, p := range v[1:] {
		lo = point{min(lo.X, p.X), min(lo.Y, p.Y), min(lo.Z, p.Z)}
		hi = point{max(hi.X, p.X), max(hi.Y, p.Y), max(hi.Z, p.Z)}
	}
	return lo, hi
}

type spaceFace struct {
	Ring     [][3]float64 `json:"ring"`
	Material string       `json:"material"`
}
type spaceHull struct {
	Faces  []spaceFace  `json:"faces"`
	Planes [][4]float64 `json:"planes"`
}
type spacePiece struct {
	ID    string      `json:"id"`
	Light string      `json:"light"`
	Hulls []spaceHull `json:"hulls"`
}

// Build ordered supporting planes from a convex section and its sweep.
// Coordinate permutations for upright piers and sockets can reverse winding.
func sweepSection(id string, ring []point, delta point, material, capMaterial string) spacePiece {
	top := make([]point, len(ring))
	for i, p := range ring {
		top[i] = p.add(delta)
	}
	lo, hi := spaceBounds(append(slices.Clone(ring), top...))
	center := point{(lo.X + hi.X) / 2, (lo.Y + hi.Y) / 2, (lo.Z + hi.Z) / 2}
	var h spaceHull
	face := func(pts []point, mat string) {
		n := pts[1].sub(pts[0]).cross(pts[2].sub(pts[0])).unit()
		dot := func(a, b point) float64 { return a.X*b.X + a.Y*b.Y + a.Z*b.Z }
		if dot(n, center.sub(pts[0])) > 0 {
			slices.Reverse(pts)
			n = point{-n.X, -n.Y, -n.Z}
		}
		f := spaceFace{Material: mat}
		for _, p := range pts {
			f.Ring = append(f.Ring, wu(p))
		}
		h.Faces = append(h.Faces, f)
		h.Planes = append(h.Planes, [4]float64{n.X, n.Y, n.Z, dot(n, pts[0]) / metres})
	}
	for i, p := range ring {
		j := (i + 1) % len(ring)
		face([]point{p, ring[j], top[j], top[i]}, material)
	}
	face(ring, capMaterial)
	face(top, capMaterial)
	return spacePiece{"fold." + id, "quick", []spaceHull{h}}
}

// Cast horizontally out from the brook. The steep bank has no useful
// floor height at the attachment, so intersect the actual XZ projections.
func (m surfaceMesh) bankAt(x, z, sign float64) (float64, error) {
	best := math.Inf(1)
	for _, f := range m.Faces {
		if f.Material > 2 {
			continue
		}
		a, b, c := m.pos(f.Verts[0]), m.pos(f.Verts[1]), m.pos(f.Verts[2])
		if x < min(a.X, b.X, c.X) || x > max(a.X, b.X, c.X) || z < min(a.Z, b.Z, c.Z) || z > max(a.Z, b.Z, c.Z) {
			continue
		}
		u, v := b.sub(a), c.sub(a)
		d := u.X*v.Z - u.Z*v.X
		if math.Abs(d) < 1e-8 {
			continue
		}
		s, t := ((x-a.X)*v.Z-(z-a.Z)*v.X)/d, (u.X*(z-a.Z)-u.Z*(x-a.X))/d
		if s >= -1e-7 && t >= -1e-7 && s+t <= 1.0000001 {
			if y := sign * (a.Y + s*u.Y + t*v.Y); y > 0 {
				best = min(best, y)
			}
		}
	}
	if math.IsInf(best, 1) {
		return 0, fmt.Errorf("no bank at x %.2f z %.2f on side %g", x, z, sign)
	}
	return sign * best, nil
}

func (s section) ashlar(id string, center point, side float64, pier bool) spacePiece {
	// Both uprights and crosspieces carry the same vertical chamfer.
	// Rotating the chamfer onto the ends cuts away the exposed joint.
	if pier {
		s.width, s.height = s.height, s.width-s.height
		s.bevel = min(s.bevel, s.width/4)
	}
	w, d, h := s.width/2, s.depth/2, s.height/2
	var ring []point
	for _, p := range [][2]float64{{-w, d}, {w, d}, {w, s.lip - d}, {w - s.bevel, -d}, {-w + s.bevel, -d}, {-w, s.lip - d}} {
		offset := point{p[0], side * p[1], -h}
		ring = append(ring, center.add(offset))
	}
	sweep := point{Z: s.height}
	return sweepSection(id, ring, sweep, "starter/forerunner_wall", "starter/forerunner_floor")
}

// Find one facade plane across the entire frame. A centre-only probe
// lets ledges hide a jamb while its lintel still protrudes above it.
func (m surfaceMesh) frameFit(s section, mid, bottom, top, side float64) (section, float64, error) {
	front, rear := math.Inf(1), math.Inf(-1)
	for ix := 0; ix <= 12; ix++ {
		x := mid + (float64(ix)/12-.5)*s.width
		for iz := 0; iz <= 16; iz++ {
			z := bottom + (top-bottom)*float64(iz)/16
			y, err := m.bankAt(x, z, side)
			if err != nil {
				return s, 0, err
			}
			front, rear = min(front, side*y), max(rear, side*y)
		}
	}
	front -= s.lip
	rear += .5
	if front <= 0 || rear-front > s.width {
		return s, 0, fmt.Errorf("cliff profile exceeds the frame depth at %.2f", mid)
	}
	s.lip += rear - front - s.depth
	s.depth = rear - front
	return s, side * (front + rear) / 2, nil
}

func (s section) socket(id string, center point, side float64) spacePiece {
	x, z := s.width/2, s.depth/2
	var ring []point
	for _, p := range [][2]float64{{-x + s.bevel, -z}, {x - s.bevel, -z}, {x, -z + s.lip}, {x, z - s.lip}, {x - s.bevel, z}, {-x + s.bevel, z}, {-x, z - s.lip}, {-x, -z + s.lip}} {
		ring = append(ring, center.add(point{p[0], side * s.height / 2, p[1]}))
	}
	return sweepSection(id, ring, point{Y: -side * s.height}, "starter/forerunner_metal", "starter/forerunner_panel")
}

// Both assemblies sit below the shoulders. The two road approaches remain
// entry points, never a proxy for the position of a buried fixture.
func (m surfaceMesh) cliffSpaces(wall, seat section) (map[string][]spacePiece, error) {
	if _, err := m.aiIndex(); err != nil {
		return nil, err
	}
	var tubes [2][]point
	receiver := math.Inf(-1)
	for _, f := range m.Faces {
		for _, k := range f.Verts {
			p := m.pos(k)
			// Material 10 has one full transverse ring per tube between
			// the buried intake and the free span on the south bank.
			if f.Material == 10 && p.X > 120 && p.Y > -40 && p.Y < -20 {
				i := 0
				if p.X > 156 {
					i = 1
				}
				tubes[i] = append(tubes[i], p)
			}
			if f.Material == 11 && p.Y > 0 && p.Z < 0 {
				receiver = max(receiver, p.X)
			}
		}
	}
	if len(tubes[0]) < 8 || len(tubes[1]) < 8 || math.IsInf(receiver, -1) {
		return nil, fmt.Errorf("expected both Cascade pipe sections and the north receiver")
	}
	var sockets [2]point
	var south, north []spacePiece
	for i, pts := range tubes {
		lo, hi := spaceBounds(pts)
		if hi.Z-lo.Z >= seat.depth || hi.X-lo.X >= seat.width {
			return nil, fmt.Errorf("socket too small for conduit %d", i)
		}
		x, z := (lo.X+hi.X)/2, (lo.Z+hi.Z)/2
		y, err := m.bankAt(x, z, -1)
		if err != nil {
			return nil, err
		}
		sockets[i] = point{x, y + seat.height*.2, z}
		socket := seat.socket(fmt.Sprintf("wall_complex.socket%d", i), sockets[i], -1)
		for _, p := range pts {
			p.Y = sockets[i].Y
			v := wu(p)
			for _, q := range socket.Hulls[0].Planes {
				if q[0]*v[0]+q[1]*v[1]+q[2]*v[2] > q[3] {
					return nil, fmt.Errorf("conduit %d protrudes past a socket bevel", i)
				}
			}
		}
		south = append(south, socket)
	}
	mid := (sockets[0].X + sockets[1].X) / 2
	sill := sockets[0].Z - seat.depth/2
	rise := wall.width - wall.height
	southWall, y, err := m.frameFit(wall, mid, sill-wall.height-rise, sill, -1)
	if err != nil {
		return nil, err
	}
	south = append(south, southWall.ashlar("wall_complex.sill", point{mid, y, sill - wall.height/2}, -1, false))
	for i, p := range sockets {
		z := sill - wall.height
		south = append(south, southWall.ashlar(fmt.Sprintf("wall_complex.pier%d", i), point{p.X, y, z - rise/2}, -1, true))
	}
	// The north receiver occupies the opposite pipe mouths. Frame a deep
	// recess downstream of its outermost stone, leaving its face visible.
	mid = receiver + wall.width/2 + seat.height/2
	head := sockets[1].Z - wall.height/2
	northWall, y, err := m.frameFit(wall, mid, head-rise-wall.height, head+wall.height, 1)
	if err != nil {
		return nil, err
	}
	north = append(north, northWall.ashlar("relic_temple.crown", point{mid, y, head + wall.height/2}, 1, false))
	for i, side := range []float64{-1, 1} {
		x := mid + side*(wall.width-wall.height)/2
		north = append(north, northWall.ashlar(fmt.Sprintf("relic_temple.jamb%d", i), point{x, y, head - rise/2}, 1, true))
	}
	z := head - rise
	north = append(north, northWall.ashlar("relic_temple.threshold", point{mid, y, z - wall.height/2}, 1, false))
	sets := map[string][]spacePiece{"wall_complex": south, "relic_temple": north}
	for _, set := range sets {
		for _, p := range set {
			cut, show, err := m.bankContact(p)
			if err != nil {
				return nil, err
			}
			if cut < .1 || show < .1 {
				return nil, fmt.Errorf("detached or buried section %s", p.ID)
			}
		}
	}
	return sets, nil
}

// Each piece must have corners both inside the bank and facing open
// water, with the whole piece below the approaches and away from drives.
func (m surfaceMesh) bankContact(p spacePiece) (float64, float64, error) {
	cut, show := 0., 0.
	seen := map[point]bool{}
	for _, f := range p.Hulls[0].Faces {
		for _, v := range f.Ring {
			q := fromWU(v)
			if seen[q] {
				continue
			}
			seen[q] = true
			if d, _ := drive(q); q.Z >= 0 || d < 5.4 {
				return 0, 0, fmt.Errorf("%s would encroach on the rim", p.ID)
			}
			side := math.Copysign(1, q.Y)
			y, err := m.bankAt(q.X, q.Z, side)
			if err != nil {
				return 0, 0, err
			}
			cut = max(cut, side*(q.Y-y))
			show = max(show, side*(y-q.Y))
		}
	}
	return cut, show, nil
}

func spaces(terrain, catalog, exports, out string) error {
	var m surfaceMesh
	readJSON(terrain, &m)
	wall, err := measureSection(catalog, exports, 72)
	if err != nil {
		return err
	}
	seat, err := measureSection(catalog, exports, 57)
	if err != nil {
		return err
	}
	sets, err := m.cliffSpaces(wall, seat)
	if err != nil {
		return err
	}
	for name, set := range sets {
		writeJSON(filepath.Join(out, name+".json"), set)
	}
	return nil
}
