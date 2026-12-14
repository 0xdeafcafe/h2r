// device-marks rebuilds crates/apps/studio/assets/fonts/device-marks.ttf from
// the three 24-unit Simple Icons SVGs (apple, meta, xbox), standard library
// only. See THIRD_PARTIES.md for provenance and trademarks.
//
//	go run ./scripts/device-marks -icons DIR            # build the font
//	go run ./scripts/device-marks -icons DIR -verify    # check the SVG digests only
//
// DIR holds the 11.15.0 icons directory. The font is deterministic: the same
// SVGs give the same bytes.
package main

import (
	"bytes"
	"crypto/sha256"
	"encoding/binary"
	"encoding/hex"
	"encoding/xml"
	"flag"
	"fmt"
	"math"
	"os"
	"path/filepath"
	"sort"
	"strconv"
	"unicode/utf16"
)

// sources are the marks, in glyph order (U+E001, U+E002, U+E003), with the
// SHA-256 of the 11.15.0 SVG each is built from.
var sources = []struct{ name, digest string }{
	{"apple", "2a1509dccd25e6d2bc7a11a8e52941077e1a48555e192ce638699b9f083c2a7c"},
	{"meta", "e3e9db62f59dc477e5917687349b8aa9685b841d40300c1afad60ad85075cd2e"},
	{"xbox", "c5ec61839e921542b3581d9aab7d72b822200975c4b508ea4f9bc02ce4c6f025"},
}

const (
	size      = 2400 // units per em, ascent and advance; 100 units per SVG unit
	firstCode = 0xE001
	tolerance = 0.4 // the most a quadratic may stray from its cubic, in font units
	created   = 3786912000
)

func main() {
	icons := flag.String("icons", "", "the Simple Icons 11.15.0 icons directory")
	out := flag.String("o", "crates/apps/studio/assets/fonts/device-marks.ttf", "the font to write")
	verify := flag.Bool("verify", false, "check the SVG digests and stop")
	flag.Parse()
	if *icons == "" {
		fmt.Fprintln(os.Stderr, "device-marks: -icons DIR is required")
		os.Exit(2)
	}
	svgs, err := readSources(*icons)
	if err != nil {
		fmt.Fprintln(os.Stderr, "device-marks:", err)
		os.Exit(1)
	}
	if *verify {
		fmt.Println("the three SVGs are the 11.15.0 ones")
		return
	}
	font, err := build(svgs)
	if err != nil {
		fmt.Fprintln(os.Stderr, "device-marks:", err)
		os.Exit(1)
	}
	if err := os.WriteFile(*out, font, 0o644); err != nil {
		fmt.Fprintln(os.Stderr, "device-marks:", err)
		os.Exit(1)
	}
	fmt.Printf("wrote %s (%d bytes)\n", *out, len(font))
}

// readSources reads each SVG and refuses one that is not the expected file.
func readSources(dir string) ([][]byte, error) {
	var out [][]byte
	for _, s := range sources {
		b, err := os.ReadFile(filepath.Join(dir, s.name+".svg"))
		if err != nil {
			return nil, err
		}
		sum := sha256.Sum256(b)
		if hex.EncodeToString(sum[:]) != s.digest {
			return nil, fmt.Errorf("unexpected SVG for %s", s.name)
		}
		out = append(out, b)
	}
	return out, nil
}

// build makes the font: .notdef (empty) then one glyph per SVG.
func build(svgs [][]byte) ([]byte, error) {
	glyphs := []glyph{{}}
	for i, svg := range svgs {
		var doc struct {
			Paths []struct {
				D string `xml:"d,attr"`
			} `xml:"path"`
		}
		if err := xml.Unmarshal(svg, &doc); err != nil {
			return nil, fmt.Errorf("%s: %v", sources[i].name, err)
		}
		var g glyph
		for _, p := range doc.Paths {
			contours, err := parsePath(p.D)
			if err != nil {
				return nil, fmt.Errorf("%s: %v", sources[i].name, err)
			}
			g.contours = append(g.contours, contours...)
		}
		if len(g.contours) == 0 {
			return nil, fmt.Errorf("%s: no path", sources[i].name)
		}
		g.finish()
		glyphs = append(glyphs, g)
	}
	return assemble(glyphs), nil
}

// ---- paths ----

type pt struct{ x, y float64 }

// seg is one piece of a flattened-to-quadratics contour: a line to `to`, or a
// quadratic through `ctl` to `to`.
type seg struct {
	quad bool
	ctl  pt
	to   pt
}

type subpath struct {
	start pt
	segs  []seg
}

// parsePath reads SVG path data into font-unit contours: lines and
// quadratics, y flipped (SVG y runs down, the font's up), 100 units to one.
func parsePath(d string) ([]contour, error) {
	subs, err := parseSubpaths(d)
	if err != nil {
		return nil, err
	}
	var out []contour
	for _, s := range subs {
		if len(s.segs) == 0 {
			continue
		}
		c := contour{{s.start, true}}
		for _, sg := range s.segs {
			if sg.quad {
				c = append(c, point{sg.ctl, false})
			}
			c = append(c, point{sg.to, true})
		}
		if n := len(c); n > 1 && c[n-1].on && c[n-1].p == c[0].p {
			c = c[:n-1] // the closing point is the first one
		}
		for i := range c {
			c[i].p = pt{c[i].p.x * 100, size - c[i].p.y*100}
		}
		out = append(out, c)
	}
	return out, nil
}

type scanner struct {
	s string
	i int
}

func (sc *scanner) skip() {
	for sc.i < len(sc.s) && (sc.s[sc.i] == ' ' || sc.s[sc.i] == ',' || sc.s[sc.i] == '\n' || sc.s[sc.i] == '\t' || sc.s[sc.i] == '\r') {
		sc.i++
	}
}

func (sc *scanner) more() bool {
	sc.skip()
	return sc.i < len(sc.s)
}

// number reads one number: a sign, digits, one dot, digits, an exponent.
func (sc *scanner) number() (float64, error) {
	sc.skip()
	start := sc.i
	if sc.i < len(sc.s) && (sc.s[sc.i] == '-' || sc.s[sc.i] == '+') {
		sc.i++
	}
	digits := false
	for sc.i < len(sc.s) && sc.s[sc.i] >= '0' && sc.s[sc.i] <= '9' {
		sc.i++
		digits = true
	}
	if sc.i < len(sc.s) && sc.s[sc.i] == '.' {
		sc.i++
		for sc.i < len(sc.s) && sc.s[sc.i] >= '0' && sc.s[sc.i] <= '9' {
			sc.i++
			digits = true
		}
	}
	if digits && sc.i < len(sc.s) && (sc.s[sc.i] == 'e' || sc.s[sc.i] == 'E') {
		sc.i++
		if sc.i < len(sc.s) && (sc.s[sc.i] == '-' || sc.s[sc.i] == '+') {
			sc.i++
		}
		for sc.i < len(sc.s) && sc.s[sc.i] >= '0' && sc.s[sc.i] <= '9' {
			sc.i++
		}
	}
	if !digits {
		return 0, fmt.Errorf("path data: a number was expected at %d", start)
	}
	return strconv.ParseFloat(sc.s[start:sc.i], 64)
}

// flag reads an arc flag: one character, 0 or 1, with nothing after it.
func (sc *scanner) flag() (bool, error) {
	sc.skip()
	if sc.i >= len(sc.s) || (sc.s[sc.i] != '0' && sc.s[sc.i] != '1') {
		return false, fmt.Errorf("path data: an arc flag was expected at %d", sc.i)
	}
	f := sc.s[sc.i] == '1'
	sc.i++
	return f, nil
}

func parseSubpaths(d string) ([]subpath, error) {
	sc := &scanner{s: d}
	var subs []subpath
	var cur *subpath
	var pos, start pt
	var lastCubic, lastQuad *pt
	var cmd byte
	line := func(to pt) {
		cur.segs = append(cur.segs, seg{to: to})
		pos = to
	}
	cubic := func(c1, c2, to pt) {
		for _, q := range cubicToQuads(pos, c1, c2, to) {
			cur.segs = append(cur.segs, q)
		}
		pos = to
	}
	begin := func(p pt) {
		subs = append(subs, subpath{start: p})
		cur = &subs[len(subs)-1]
		pos, start = p, p
	}
	for sc.more() {
		c := sc.s[sc.i]
		if (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') {
			cmd = c
			sc.i++
			if cmd == 'z' || cmd == 'Z' {
				if cur != nil {
					line(start)
					pos = start
				}
				cur = nil
				lastCubic, lastQuad = nil, nil
				continue
			}
		} else if cmd == 0 || cmd == 'z' || cmd == 'Z' {
			return nil, fmt.Errorf("path data: a command was expected at %d", sc.i)
		}
		rel := cmd >= 'a'
		base := pt{}
		if rel {
			base = pos
		}
		read := func() (pt, error) {
			x, err := sc.number()
			if err != nil {
				return pt{}, err
			}
			y, err := sc.number()
			if err != nil {
				return pt{}, err
			}
			return pt{base.x + x, base.y + y}, nil
		}
		if cur == nil && cmd != 'M' && cmd != 'm' {
			// A command after a close starts a subpath where the last one began.
			begin(pos)
		}
		upper := cmd &^ 0x20
		switch upper {
		case 'M':
			p, err := read()
			if err != nil {
				return nil, err
			}
			begin(p)
			// More pairs after a move are lines.
			if cmd == 'M' {
				cmd = 'L'
			} else {
				cmd = 'l'
			}
			lastCubic, lastQuad = nil, nil
		case 'L':
			p, err := read()
			if err != nil {
				return nil, err
			}
			line(p)
			lastCubic, lastQuad = nil, nil
		case 'H':
			x, err := sc.number()
			if err != nil {
				return nil, err
			}
			if rel {
				x += pos.x
			}
			line(pt{x, pos.y})
			lastCubic, lastQuad = nil, nil
		case 'V':
			y, err := sc.number()
			if err != nil {
				return nil, err
			}
			if rel {
				y += pos.y
			}
			line(pt{pos.x, y})
			lastCubic, lastQuad = nil, nil
		case 'C', 'S':
			var c1 pt
			if upper == 'C' {
				p, err := read()
				if err != nil {
					return nil, err
				}
				c1 = p
			} else {
				c1 = pos
				if lastCubic != nil {
					c1 = pt{2*pos.x - lastCubic.x, 2*pos.y - lastCubic.y}
				}
			}
			c2, err := read()
			if err != nil {
				return nil, err
			}
			to, err := read()
			if err != nil {
				return nil, err
			}
			cubic(c1, c2, to)
			lastCubic, lastQuad = &c2, nil
		case 'Q', 'T':
			var ctl pt
			if upper == 'Q' {
				p, err := read()
				if err != nil {
					return nil, err
				}
				ctl = p
			} else {
				ctl = pos
				if lastQuad != nil {
					ctl = pt{2*pos.x - lastQuad.x, 2*pos.y - lastQuad.y}
				}
			}
			to, err := read()
			if err != nil {
				return nil, err
			}
			cur.segs = append(cur.segs, seg{quad: true, ctl: ctl, to: to})
			pos = to
			lastQuad, lastCubic = &ctl, nil
		case 'A':
			vals := [3]float64{}
			for i := range vals {
				v, err := sc.number()
				if err != nil {
					return nil, err
				}
				vals[i] = v
			}
			large, err := sc.flag()
			if err != nil {
				return nil, err
			}
			sweep, err := sc.flag()
			if err != nil {
				return nil, err
			}
			to, err := read()
			if err != nil {
				return nil, err
			}
			for _, b := range arcToCubics(pos, vals[0], vals[1], vals[2], large, sweep, to) {
				cubic(b[0], b[1], b[2])
			}
			pos = to
			lastCubic, lastQuad = nil, nil
		default:
			return nil, fmt.Errorf("path data: command %q is not one of MLHVCSQTAZ", cmd)
		}
	}
	return subs, nil
}

func lerp(a, b pt, t float64) pt { return pt{a.x + (b.x-a.x)*t, a.y + (b.y-a.y)*t} }

func cubicAt(p0, c1, c2, p3 pt, t float64) pt {
	u := 1 - t
	return pt{
		u*u*u*p0.x + 3*u*u*t*c1.x + 3*u*t*t*c2.x + t*t*t*p3.x,
		u*u*u*p0.y + 3*u*u*t*c1.y + 3*u*t*t*c2.y + t*t*t*p3.y,
	}
}

// split cuts a cubic at t into two.
func split(p0, c1, c2, p3 pt, t float64) ([4]pt, [4]pt) {
	a, b, c := lerp(p0, c1, t), lerp(c1, c2, t), lerp(c2, p3, t)
	d, e := lerp(a, b, t), lerp(b, c, t)
	f := lerp(d, e, t)
	return [4]pt{p0, a, d, f}, [4]pt{f, e, c, p3}
}

// cubicToQuads approximates a cubic with the fewest equal-parameter pieces,
// each one quadratic, that stay within `tolerance` font units (the cubic's
// coordinates are SVG units, so the tolerance is scaled to them).
func cubicToQuads(p0, c1, c2, p3 pt) []seg {
	limit := tolerance / 100
	for n := 1; ; n++ {
		var out []seg
		ok := true
		rest := [4]pt{p0, c1, c2, p3}
		for i := 0; i < n && ok; i++ {
			piece := rest
			if i < n-1 {
				// Cut the first 1/(n-i) of what remains.
				piece, rest = split(rest[0], rest[1], rest[2], rest[3], 1/float64(n-i))
			}
			// The quadratic whose control point is the cubics' tangents' meeting
			// average: (3(c1+c2) - (p0+p3)) / 4.
			q := pt{
				(3*(piece[1].x+piece[2].x) - (piece[0].x + piece[3].x)) / 4,
				(3*(piece[1].y+piece[2].y) - (piece[0].y + piece[3].y)) / 4,
			}
			for k := 1; k < 16; k++ {
				t := float64(k) / 16
				a := cubicAt(piece[0], piece[1], piece[2], piece[3], t)
				u := 1 - t
				b := pt{
					u*u*piece[0].x + 2*u*t*q.x + t*t*piece[3].x,
					u*u*piece[0].y + 2*u*t*q.y + t*t*piece[3].y,
				}
				if math.Hypot(a.x-b.x, a.y-b.y) > limit {
					ok = false
					break
				}
			}
			out = append(out, seg{quad: true, ctl: q, to: piece[3]})
		}
		if ok || n >= 64 {
			return out
		}
	}
}

// arcToCubics turns an SVG elliptical arc into cubics of at most a quarter
// turn each (the W3C implementation notes, F.6.5).
func arcToCubics(from pt, rx, ry, rotDeg float64, large, sweep bool, to pt) [][3]pt {
	if from == to {
		return nil
	}
	rx, ry = math.Abs(rx), math.Abs(ry)
	if rx == 0 || ry == 0 {
		return [][3]pt{{lerp(from, to, 1.0/3), lerp(from, to, 2.0/3), to}}
	}
	phi := rotDeg * math.Pi / 180
	cp, sp := math.Cos(phi), math.Sin(phi)
	dx, dy := (from.x-to.x)/2, (from.y-to.y)/2
	x1, y1 := cp*dx+sp*dy, -sp*dx+cp*dy
	if l := x1*x1/(rx*rx) + y1*y1/(ry*ry); l > 1 {
		s := math.Sqrt(l)
		rx, ry = rx*s, ry*s
	}
	num := rx*rx*ry*ry - rx*rx*y1*y1 - ry*ry*x1*x1
	den := rx*rx*y1*y1 + ry*ry*x1*x1
	k := 0.0
	if den != 0 && num > 0 {
		k = math.Sqrt(num / den)
	}
	if large == sweep {
		k = -k
	}
	cxp, cyp := k*rx*y1/ry, -k*ry*x1/rx
	cx := cp*cxp - sp*cyp + (from.x+to.x)/2
	cy := sp*cxp + cp*cyp + (from.y+to.y)/2
	angle := func(ux, uy, vx, vy float64) float64 {
		a := math.Atan2(ux*vy-uy*vx, ux*vx+uy*vy)
		return a
	}
	th1 := angle(1, 0, (x1-cxp)/rx, (y1-cyp)/ry)
	dth := angle((x1-cxp)/rx, (y1-cyp)/ry, (-x1-cxp)/rx, (-y1-cyp)/ry)
	if !sweep && dth > 0 {
		dth -= 2 * math.Pi
	} else if sweep && dth < 0 {
		dth += 2 * math.Pi
	}
	n := int(math.Ceil(math.Abs(dth) / (math.Pi / 2)))
	if n < 1 {
		n = 1
	}
	step := dth / float64(n)
	t := 4.0 / 3 * math.Tan(step/4)
	at := func(a float64) (pt, pt) {
		ca, sa := math.Cos(a), math.Sin(a)
		p := pt{cx + cp*rx*ca - sp*ry*sa, cy + sp*rx*ca + cp*ry*sa}
		d := pt{-cp*rx*sa - sp*ry*ca, -sp*rx*sa + cp*ry*ca}
		return p, d
	}
	var out [][3]pt
	for i := 0; i < n; i++ {
		a0, a1 := th1+float64(i)*step, th1+float64(i+1)*step
		p0, d0 := at(a0)
		p1, d1 := at(a1)
		end := p1
		if i == n-1 {
			end = to
		}
		out = append(out, [3]pt{{p0.x + t*d0.x, p0.y + t*d0.y}, {p1.x - t*d1.x, p1.y - t*d1.y}, end})
	}
	return out
}

// ---- glyphs ----

type point struct {
	p  pt
	on bool
}

type contour []point

type glyph struct {
	contours               []contour
	xMin, yMin, xMax, yMax int16
	pts                    [][3]int // rounded x, y, on-curve flag of every point
	ends                   []int
}

func round(v float64) int { return int(math.Floor(v + 0.5)) }

// finish rounds the points to font units and finds the bounds.
func (g *glyph) finish() {
	xMin, yMin, xMax, yMax := math.MaxInt32, math.MaxInt32, math.MinInt32, math.MinInt32
	for _, c := range g.contours {
		for _, p := range c {
			x, y := round(p.p.x), round(p.p.y)
			on := 0
			if p.on {
				on = 1
			}
			g.pts = append(g.pts, [3]int{x, y, on})
			xMin, xMax = min(xMin, x), max(xMax, x)
			yMin, yMax = min(yMin, y), max(yMax, y)
		}
		g.ends = append(g.ends, len(g.pts)-1)
	}
	g.xMin, g.yMin, g.xMax, g.yMax = int16(xMin), int16(yMin), int16(xMax), int16(yMax)
}

// bytes is the simple glyph's `glyf` entry: every flag, x and y written in
// full (no short vectors, no repeats), padded to four bytes.
func (g *glyph) bytes() []byte {
	if len(g.pts) == 0 {
		return nil
	}
	var b bytes.Buffer
	w := func(v any) { binary.Write(&b, binary.BigEndian, v) }
	w(int16(len(g.contours)))
	w(g.xMin)
	w(g.yMin)
	w(g.xMax)
	w(g.yMax)
	for _, e := range g.ends {
		w(uint16(e))
	}
	w(uint16(0)) // no instructions
	for _, p := range g.pts {
		b.WriteByte(byte(p[2])) // bit 0: on curve; bits 1-5 clear: 16-bit deltas
	}
	prev := 0
	for _, p := range g.pts {
		w(int16(p[0] - prev))
		prev = p[0]
	}
	prev = 0
	for _, p := range g.pts {
		w(int16(p[1] - prev))
		prev = p[1]
	}
	for b.Len()%4 != 0 {
		b.WriteByte(0)
	}
	return b.Bytes()
}

// ---- the font ----

func be16(v int) []byte    { return binary.BigEndian.AppendUint16(nil, uint16(v)) }
func be32(v uint32) []byte { return binary.BigEndian.AppendUint32(nil, v) }

func join(parts ...[]byte) []byte { return bytes.Join(parts, nil) }

func checksum(b []byte) uint32 {
	var sum uint32
	for i := 0; i < len(b); i += 4 {
		var w [4]byte
		copy(w[:], b[i:min(i+4, len(b))])
		sum += binary.BigEndian.Uint32(w[:])
	}
	return sum
}

func assemble(glyphs []glyph) []byte {
	var glyf, loca bytes.Buffer
	var hmtx []byte
	maxPts, maxContours := 0, 0
	xMin, yMin, xMax, yMax := math.MaxInt16, math.MaxInt16, math.MinInt16, math.MinInt16
	minLSB, minRSB, maxExtent := math.MaxInt16, math.MaxInt16, 0
	for _, g := range glyphs {
		loca.Write(be32(uint32(glyf.Len())))
		glyf.Write(g.bytes())
		lsb := 0
		if len(g.pts) > 0 {
			lsb = int(g.xMin)
			xMin, yMin = min(xMin, int(g.xMin)), min(yMin, int(g.yMin))
			xMax, yMax = max(xMax, int(g.xMax)), max(yMax, int(g.yMax))
			minLSB = min(minLSB, lsb)
			minRSB = min(minRSB, size-int(g.xMax))
			maxExtent = max(maxExtent, int(g.xMax))
			maxPts, maxContours = max(maxPts, len(g.pts)), max(maxContours, len(g.contours))
		}
		hmtx = append(hmtx, join(be16(size), be16(lsb))...)
	}
	loca.Write(be32(uint32(glyf.Len())))

	last := firstCode + len(glyphs) - 2
	head := join(be32(0x00010000), be32(0x00010000), be32(0), be32(0x5F0F3CF5), be16(3), be16(size),
		be32(0), be32(created), be32(0), be32(created),
		be16(xMin), be16(yMin), be16(xMax), be16(yMax), be16(0), be16(3), be16(2), be16(1), be16(0))
	hhea := join(be32(0x00010000), be16(size), be16(0), be16(0), be16(size), be16(minLSB), be16(minRSB), be16(maxExtent),
		be16(1), be16(0), be16(0), make([]byte, 8), be16(0), be16(len(glyphs)))
	maxp := join(be32(0x00010000), be16(len(glyphs)), be16(maxPts), be16(maxContours), be16(0), be16(0),
		be16(1), be16(0), be16(0), be16(0), be16(0), be16(0), be16(0), be16(0), be16(0))
	// cmap: format 4, one segment for the run of marks and the final 0xFFFF one.
	cmap4 := join(be16(4), be16(32), be16(0), be16(4), be16(4), be16(1), be16(0),
		be16(last), be16(0xFFFF), be16(0), be16(firstCode), be16(0xFFFF),
		be16(1-firstCode+0x10000), be16(1), be16(0), be16(0))
	cmap := join(be16(0), be16(1), be16(3), be16(1), be32(12), cmap4)
	os2 := join(be16(4), be16(size), be16(400), be16(5), be16(0), make([]byte, 20), be16(0), make([]byte, 10),
		be32(0), be32(0x10000000), be32(0), be32(0), []byte("NONE"), be16(0x40), be16(firstCode), be16(last),
		be16(size), be16(0), be16(0), be16(size), be16(0), be32(1), be32(0), be16(0), be16(0), be16(0), be16(32), be16(0))
	post := join(be32(0x00030000), be32(0), be16(0xFF9C), be16(50), be32(0), be32(0), be32(0), be32(0), be32(0))

	tables := map[string][]byte{
		"OS/2": os2, "cmap": cmap, "glyf": glyf.Bytes(), "head": head, "hhea": hhea,
		"hmtx": hmtx, "loca": loca.Bytes(), "maxp": maxp, "name": nameTable(), "post": post,
	}
	tags := make([]string, 0, len(tables))
	for t := range tables {
		tags = append(tags, t)
	}
	sort.Strings(tags)

	offset := 12 + 16*len(tags)
	var dir, body bytes.Buffer
	for _, tag := range tags {
		t := tables[tag]
		dir.WriteString(tag)
		dir.Write(be32(checksum(t)))
		dir.Write(be32(uint32(offset + body.Len())))
		dir.Write(be32(uint32(len(t))))
		body.Write(t)
		for body.Len()%4 != 0 {
			body.WriteByte(0)
		}
	}
	// searchRange, entrySelector, rangeShift for 10 tables.
	font := join(be32(0x00010000), be16(len(tags)), be16(128), be16(3), be16(len(tags)*16-128), dir.Bytes(), body.Bytes())
	// head.checkSumAdjustment: the whole file sums to 0xB1B0AFBA.
	headAt := offset
	for i, tag := range tags {
		if tag == "head" {
			headAt = int(binary.BigEndian.Uint32(font[12+16*i+8:]))
		}
	}
	binary.BigEndian.PutUint32(font[headAt+8:], 0xB1B0AFBA-checksum(font))
	return font
}

func nameTable() []byte {
	names := []struct {
		id int
		s  string
	}{
		{1, "Studio Device Marks"}, {2, "Regular"}, {3, "Studio Device Marks Regular"},
		{4, "Studio Device Marks Regular"}, {5, "Version 1.0"}, {6, "StudioDeviceMarks-Regular"},
	}
	var recs, strs bytes.Buffer
	for _, n := range names {
		u := utf16.Encode([]rune(n.s))
		recs.Write(join(be16(3), be16(1), be16(0x409), be16(n.id), be16(len(u)*2), be16(strs.Len())))
		for _, c := range u {
			strs.Write(be16(int(c)))
		}
	}
	return join(be16(0), be16(len(names)), be16(6+12*len(names)), recs.Bytes(), strs.Bytes())
}
