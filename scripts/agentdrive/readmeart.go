package main

import (
	"encoding/json"
	"flag"
	"fmt"
	"image"
	"image/draw"
	_ "image/jpeg"
	"image/png"
	"io"
	"math"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"sort"
	"strconv"
	"strings"
)

// readme-art builds the README's 1600x500 and 3200x1000 headers and its
// 1280x720 looping gameplay WebP from captured clips and fallback JPEGs
// (scripts/readme-art.sh). Each mix-* clip becomes its own 640x360 looping
// mix-*.webp and the daynight clip the 1280x720 daynight.webp; --clips-only
// writes just those. WebP encoding goes through cwebp and img2webp
// (brew install webp); --master also needs ffmpeg with libx265.

const (
	raFPS    = 30
	raBudget = 8_000_000

	// A mix-* clip (readme-video.sh's mix scenes) is its own 640x360 loop for
	// the README's "Mix and match" section; the daynight clip the 1280x720
	// day at the README's top.
	raMixW, raMixH   = 640, 360
	raMixBudget      = 2_500_000
	raMixPrefix      = "mix-"
	raDaynight       = "daynight"
	raDaynightBudget = 9_000_000
)

var (
	raLevelOrder = []string{"oldmombasa", "deltaapproach", "ascension"}
	raFrameName  = regexp.MustCompile(`^frame-([0-9]+)\.png$`)
)

type raClip struct {
	name   string
	frames []string
	fps    int
}

// raster is an 8-bit image with c interleaved channels.
type raster struct {
	w, h, c int
	pix     []uint8
}

func raFail(format string, a ...any) int {
	fmt.Fprintf(os.Stderr, "readme-art: "+format+"\n", a...)
	return 1
}

func runReadmeArt(args []string) int {
	fs := flag.NewFlagSet("readme-art", flag.ContinueOnError)
	src := fs.String("src", "", "source JPEG folder")
	framesFlag := fs.String("frames", "", "clip folders (default: <src>/frames)")
	destFlag := fs.String("dest", "", "output folder (default: <src>)")
	header := fs.Int("header", 3, "number of header panels")
	master := fs.String("master", "", "also write individual and joined HEVC MP4s to `DIR` outside git")
	clipsOnly := fs.Bool("clips-only", false, "write only the mix-*.webp clips and daynight.webp")
	if err := fs.Parse(args); err != nil {
		return 2
	}
	usageErr := func(format string, a ...any) int {
		fmt.Fprintf(os.Stderr, "readme-art: error: "+format+"\n", a...)
		return 2
	}
	if *src == "" {
		return usageErr("--src is required")
	}
	if *header < 1 {
		return usageErr("--header must be positive")
	}
	if *framesFlag != "" {
		if st, err := os.Stat(*framesFlag); err != nil || !st.IsDir() {
			return usageErr("frame directory does not exist: %s", *framesFlag)
		}
	}
	if _, err := exec.LookPath("img2webp"); err != nil {
		return usageErr("img2webp is required (brew install webp)")
	}
	if _, err := exec.LookPath("cwebp"); err != nil {
		return usageErr("cwebp is required (brew install webp)")
	}
	masterDir := ""
	if *master != "" {
		abs, err := filepath.Abs(*master)
		if err != nil {
			return usageErr("%v", err)
		}
		if r, err := filepath.EvalSymlinks(abs); err == nil {
			abs = r
		}
		masterDir = abs
		for p := masterDir; ; p = filepath.Dir(p) {
			if _, err := os.Stat(filepath.Join(p, ".git")); err == nil {
				return usageErr("--master must be outside a Git checkout")
			}
			if filepath.Dir(p) == p {
				break
			}
		}
		if _, err := exec.LookPath("ffmpeg"); err != nil {
			return usageErr("--master requires ffmpeg with libx265")
		}
	}

	framesDir := *framesFlag
	if framesDir == "" {
		framesDir = filepath.Join(*src, "frames")
	}
	dest := *destFlag
	if dest == "" {
		dest = *src
	}
	clips, err := raFindClips(*src, framesDir)
	if err != nil {
		return raFail("%v", err)
	}
	if len(clips) == 0 {
		return usageErr("no frame folders in %s or JPEGs in %s", framesDir, *src)
	}
	for _, c := range clips {
		if len(c.frames) > 1 {
			fmt.Printf("%s: %d frames at %d fps\n", c.name, len(c.frames), c.fps)
		} else {
			fmt.Printf("%s: still %s\n", c.name, filepath.Base(c.frames[0]))
		}
	}

	// The WebPs run at 30 fps: take every (fps/30)th frame. A mix-* clip
	// is its own looping WebP, and the daynight clip one too; the rest make
	// the headers and the montage.
	type named struct {
		name   string
		frames []string
	}
	var mixes, daynight []named
	var sub [][]string
	for _, c := range clips {
		var frames []string
		step := c.fps / raFPS
		for j := 0; j < len(c.frames); j += step {
			frames = append(frames, c.frames[j])
		}
		switch {
		case strings.HasPrefix(c.name, raMixPrefix):
			if len(c.frames) > 1 {
				mixes = append(mixes, named{c.name, frames})
			}
		case c.name == raDaynight:
			if len(c.frames) > 1 {
				daynight = append(daynight, named{c.name, frames})
			}
		default:
			sub = append(sub, frames)
		}
	}
	scratch, err := os.MkdirTemp(os.Getenv("TMPDIR"), "readme-art.")
	if err != nil {
		return raFail("%v", err)
	}
	defer os.RemoveAll(scratch)
	var outputs []string
	if !*clipsOnly {
		if len(sub) == 0 {
			return usageErr("no level clips for the headers in %s or %s", framesDir, *src)
		}
		n := *header
		if n > len(sub) {
			n = len(sub)
		}
		if err := raMakeHeaders(sub[:n], scratch); err != nil {
			return raFail("%v", err)
		}
		if err := raMakeGameplay(sub, scratch); err != nil {
			return raFail("%v", err)
		}
		outputs = []string{"header.webp", "header@2x.webp", "gameplay.webp"}
	} else if len(mixes) == 0 && len(daynight) == 0 {
		return usageErr("--clips-only found no mix-* or daynight frame folders in %s", framesDir)
	}
	for _, m := range mixes {
		if err := raMakeMix(m.name, m.frames, scratch); err != nil {
			return raFail("%v", err)
		}
	}
	for _, d := range daynight {
		if err := raMakeDaynight(d.frames, scratch); err != nil {
			return raFail("%v", err)
		}
		outputs = append(outputs, raDaynight+".webp")
	}
	for _, m := range mixes {
		outputs = append(outputs, m.name+".webp")
	}
	if err := os.MkdirAll(dest, 0o755); err != nil {
		return raFail("%v", err)
	}
	for _, name := range outputs {
		out := filepath.Join(dest, name)
		if err := raMove(filepath.Join(scratch, name), out); err != nil {
			return raFail("%v", err)
		}
		st, _ := os.Stat(out)
		fmt.Printf("wrote %s (%s bytes)\n", out, raComma(st.Size()))
	}
	if masterDir != "" {
		if err := raMakeMasters(clips, masterDir); err != nil {
			return raFail("%v", err)
		}
	}
	return 0
}

func raComma(n int64) string {
	s := strconv.FormatInt(n, 10)
	for i := len(s) - 3; i > 0; i -= 3 {
		s = s[:i] + "," + s[i:]
	}
	return s
}

func raMove(from, to string) error {
	if err := os.Rename(from, to); err == nil {
		return nil
	}
	in, err := os.Open(from)
	if err != nil {
		return err
	}
	defer in.Close()
	out, err := os.Create(to)
	if err != nil {
		return err
	}
	if _, err := io.Copy(out, in); err != nil {
		out.Close()
		return err
	}
	if err := out.Close(); err != nil {
		return err
	}
	return os.Remove(from)
}

func raFindClips(src, framesDir string) ([]raClip, error) {
	clips := map[string]raClip{}
	stills, _ := filepath.Glob(filepath.Join(src, "*.jpg"))
	sort.Strings(stills)
	for _, still := range stills {
		stem := strings.TrimSuffix(filepath.Base(still), ".jpg")
		name := strings.TrimSuffix(stem, "-4x")
		clips[name] = raClip{name, []string{still}, raFPS}
	}
	entries, _ := os.ReadDir(framesDir)
	for _, e := range entries {
		folder := filepath.Join(framesDir, e.Name())
		if st, err := os.Stat(folder); err != nil || !st.IsDir() || strings.HasPrefix(e.Name(), ".") {
			continue
		}
		type numbered struct {
			n    int
			path string
		}
		var frames []numbered
		files, _ := os.ReadDir(folder)
		for _, f := range files {
			m := raFrameName.FindStringSubmatch(f.Name())
			if m == nil || f.IsDir() {
				continue
			}
			n, err := strconv.Atoi(m[1])
			if err != nil {
				continue
			}
			frames = append(frames, numbered{n, filepath.Join(folder, f.Name())})
		}
		if len(frames) == 0 {
			continue
		}
		sort.Slice(frames, func(i, j int) bool { return frames[i].n < frames[j].n })
		first := frames[0].n
		fps := raFPS
		meta := filepath.Join(folder, "capture.json")
		if data, err := os.ReadFile(meta); err == nil {
			var m map[string]any
			dec := json.NewDecoder(strings.NewReader(string(data)))
			dec.UseNumber()
			if err := dec.Decode(&m); err != nil {
				return nil, fmt.Errorf("%s: invalid capture metadata (%v)", meta, err)
			}
			num, ok := m["fps"].(json.Number)
			v, convErr := strconv.Atoi(string(num))
			if !ok || convErr != nil {
				if _, present := m["fps"]; !present {
					return nil, fmt.Errorf("%s: invalid capture metadata (missing fps)", meta)
				}
				return nil, fmt.Errorf("%s: fps must be 30, 60 or 120", meta)
			}
			if v != 30 && v != 60 && v != 120 {
				return nil, fmt.Errorf("%s: fps must be 30, 60 or 120", meta)
			}
			fps = v
		}
		consecutive := true
		for i, f := range frames {
			if f.n != first+i {
				consecutive = false
			}
		}
		if len(frames) < 2*fps || !consecutive {
			return nil, fmt.Errorf("%s: expected at least %d consecutive PNG frames", folder, 2*fps)
		}
		paths := make([]string, len(frames))
		for i, f := range frames {
			paths[i] = f.path
		}
		clips[e.Name()] = raClip{e.Name(), paths, fps}
	}
	var names []string
	for _, n := range raLevelOrder {
		if _, ok := clips[n]; ok {
			names = append(names, n)
		}
	}
	var rest []string
	for n := range clips {
		if !contains(raLevelOrder, n) {
			rest = append(rest, n)
		}
	}
	sort.Strings(rest)
	names = append(names, rest...)
	out := make([]raClip, len(names))
	for i, n := range names {
		out[i] = clips[n]
	}
	return out, nil
}

func contains(list []string, s string) bool {
	for _, x := range list {
		if x == s {
			return true
		}
	}
	return false
}

func raLoad(path string) (raster, error) {
	f, err := os.Open(path)
	if err != nil {
		return raster{}, err
	}
	defer f.Close()
	img, _, err := image.Decode(f)
	if err != nil {
		return raster{}, fmt.Errorf("%s: %v", path, err)
	}
	b := img.Bounds()
	rgba := image.NewRGBA(image.Rect(0, 0, b.Dx(), b.Dy()))
	draw.Draw(rgba, rgba.Bounds(), img, b.Min, draw.Src)
	r := raster{b.Dx(), b.Dy(), 3, make([]uint8, b.Dx()*b.Dy()*3)}
	for i := 0; i < b.Dx()*b.Dy(); i++ {
		r.pix[i*3], r.pix[i*3+1], r.pix[i*3+2] = rgba.Pix[i*4], rgba.Pix[i*4+1], rgba.Pix[i*4+2]
	}
	return r, nil
}

type raCoeff struct {
	start int
	w     []float64
}

func raLanczos(x float64) float64 {
	if x <= -3 || x >= 3 {
		return 0
	}
	if x == 0 {
		return 1
	}
	px := math.Pi * x
	return math.Sin(px) / px * math.Sin(px/3) / (px / 3)
}

// raCoeffs are Lanczos-3 taps mapping box [b0, b1) of an inSize line onto
// outSize pixels, with the support widened when shrinking.
func raCoeffs(outSize int, b0, b1 float64, inSize int) []raCoeff {
	scale := (b1 - b0) / float64(outSize)
	fs := math.Max(scale, 1)
	support := 3 * fs
	out := make([]raCoeff, outSize)
	for i := range out {
		center := b0 + (float64(i)+0.5)*scale
		xmin := int(center - support + 0.5)
		if xmin < 0 {
			xmin = 0
		}
		xmax := int(center + support + 0.5)
		if xmax > inSize {
			xmax = inSize
		}
		w := make([]float64, 0, xmax-xmin)
		total := 0.0
		for x := xmin; x < xmax; x++ {
			v := raLanczos((float64(x) - center + 0.5) / fs)
			w = append(w, v)
			total += v
		}
		if total != 0 {
			for k := range w {
				w[k] /= total
			}
		}
		out[i] = raCoeff{xmin, w}
	}
	return out
}

// raResize resamples box (x0,y0)-(x1,y1) of s to ow x oh with Lanczos-3.
func raResize(s raster, ow, oh int, x0, y0, x1, y1 float64) raster {
	hor := raCoeffs(ow, x0, x1, s.w)
	ver := raCoeffs(oh, y0, y1, s.h)
	ymin, ymax := s.h, 0
	for _, v := range ver {
		if v.start < ymin {
			ymin = v.start
		}
		if e := v.start + len(v.w); e > ymax {
			ymax = e
		}
	}
	c := s.c
	tmp := make([]float32, (ymax-ymin)*ow*c)
	for y := ymin; y < ymax; y++ {
		row := s.pix[y*s.w*c:]
		dst := tmp[(y-ymin)*ow*c:]
		for x, h := range hor {
			for ch := 0; ch < c; ch++ {
				var sum float64
				for k, w := range h.w {
					sum += w * float64(row[(h.start+k)*c+ch])
				}
				dst[x*c+ch] = float32(sum)
			}
		}
	}
	out := raster{ow, oh, c, make([]uint8, ow*oh*c)}
	for y, v := range ver {
		for i := 0; i < ow*c; i++ {
			var sum float64
			for k, w := range v.w {
				sum += w * float64(tmp[(v.start-ymin+k)*ow*c+i])
			}
			out.pix[y*ow*c+i] = raClamp8(sum)
		}
	}
	return out
}

func raClamp8(v float64) uint8 {
	v = math.RoundToEven(v)
	if v < 0 {
		return 0
	}
	if v > 255 {
		return 255
	}
	return uint8(v)
}

// raFit centre-crops s to the aspect of w x h, then resizes (ImageOps.fit).
func raFit(s raster, w, h int) raster {
	outRatio := float64(w) / float64(h)
	liveRatio := float64(s.w) / float64(s.h)
	cw, ch := float64(s.w), float64(s.h)
	var x0, y0 float64
	if liveRatio >= outRatio {
		cw = outRatio * float64(s.h)
		x0 = (float64(s.w) - cw) / 2
	} else {
		ch = float64(s.w) / outRatio
		y0 = (float64(s.h) - ch) / 2
	}
	return raResize(s, w, h, x0, y0, x0+cw, y0+ch)
}

func raCropRows(s raster, top, bottom int) raster {
	return raster{s.w, bottom - top, s.c, s.pix[top*s.w*s.c : bottom*s.w*s.c]}
}

func raRound(v float64) int { return int(math.RoundToEven(v)) }

// raUpperBand stops above the crosshair even for JPEGs with the full HUD; the
// JPEGs also need the shield and ammo indicators trimmed off the top.
func raUpperBand(s raster, still bool) raster {
	top := 0.08
	if still {
		top = 0.19
	}
	return raCropRows(s, raRound(float64(s.h)*top), raRound(float64(s.h)*0.42))
}

func raSharpness(path string) (float64, error) {
	img, err := raLoad(path)
	if err != nil {
		return 0, err
	}
	band := raUpperBand(img, false)
	gray := raster{band.w, band.h, 1, make([]uint8, band.w*band.h)}
	for i := range gray.pix {
		r, g, b := int(band.pix[i*3]), int(band.pix[i*3+1]), int(band.pix[i*3+2])
		gray.pix[i] = uint8((r*299 + g*587 + b*114 + 500) / 1000)
	}
	if gray.w > 320 || gray.h > 320 {
		scale := math.Min(320/float64(gray.w), 320/float64(gray.h))
		w := max(1, raRound(float64(gray.w)*scale))
		h := max(1, raRound(float64(gray.h)*scale))
		gray = raResize(gray, w, h, 0, 0, float64(gray.w), float64(gray.h))
	}
	if gray.w < 3 || gray.h < 3 {
		return 0, nil
	}
	g := func(x, y int) float64 { return float64(gray.pix[y*gray.w+x]) }
	var sum, sum2 float64
	n := float64((gray.w - 2) * (gray.h - 2))
	for y := 1; y < gray.h-1; y++ {
		for x := 1; x < gray.w-1; x++ {
			l := (g(x, y-1) - 2*g(x, y) + g(x, y+1)) + (g(x-1, y) - 2*g(x, y) + g(x+1, y))
			sum += l
			sum2 += l * l
		}
	}
	mean := sum / n
	return sum2/n - mean*mean, nil
}

func raSRGBToLinear(v float32) float32 {
	if v <= 0.04045 {
		return v / 12.92
	}
	return float32(math.Pow((float64(v)+0.055)/1.055, 2.4))
}

func raLinearToSRGB(v float32) float32 {
	if v <= 0.0031308 {
		return 12.92 * v
	}
	return float32(1.055*math.Pow(float64(v), 1/2.4) - 0.055)
}

// raHeaderPanel is the clip's sharpest middle frame, banded and fitted to
// size, as linear float RGB.
func raHeaderPanel(clip []string, w, h int) ([]float32, error) {
	still := len(clip) == 1
	path := clip[0]
	if !still {
		center := len(clip) / 2
		best := math.Inf(-1)
		for _, p := range clip[center-raFPS/2 : center+raFPS/2] {
			s, err := raSharpness(p)
			if err != nil {
				return nil, err
			}
			if s > best {
				best, path = s, p
			}
		}
	}
	img, err := raLoad(path)
	if err != nil {
		return nil, err
	}
	panel := raFit(raUpperBand(img, still), w, h)
	out := make([]float32, len(panel.pix))
	for i, v := range panel.pix {
		out[i] = raSRGBToLinear(float32(v) / 255)
	}
	return out, nil
}

func raPercentile(vals []float32, q float64) float64 {
	sorted := append([]float32(nil), vals...)
	sort.Slice(sorted, func(i, j int) bool { return sorted[i] < sorted[j] })
	pos := q / 100 * float64(len(sorted)-1)
	lo := int(math.Floor(pos))
	hi := min(lo+1, len(sorted)-1)
	frac := pos - float64(lo)
	return float64(sorted[lo])*(1-frac) + float64(sorted[hi])*frac
}

func raMakeHeaders(clips [][]string, scratch string) error {
	const width, height = 3200, 1000
	count := len(clips)
	panelWidth := int(math.Ceil(float64(width) / (float64(count) - 0.30*float64(count-1))))
	stride := 0.0
	if count > 1 {
		stride = float64(width-panelWidth) / float64(count-1)
	}
	panels := make([][]float32, count)
	lum := make([]float64, count)
	for i, clip := range clips {
		p, err := raHeaderPanel(clip, panelWidth, height)
		if err != nil {
			return err
		}
		panels[i] = p
		l := make([]float32, panelWidth*height)
		for j := range l {
			l[j] = 0.2126*p[j*3] + 0.7152*p[j*3+1] + 0.0722*p[j*3+2]
		}
		lum[i] = math.Max(0.02, raPercentile(l, 60))
	}
	sortedLum := append([]float64(nil), lum...)
	sort.Float64s(sortedLum)
	target := sortedLum[count/2]
	if count%2 == 0 {
		target = (sortedLum[count/2-1] + sortedLum[count/2]) / 2
	}
	canvas := make([]float32, height*width*3)
	end := 0
	for i, panel := range panels {
		// Partly match midtone exposure, then apply the same mild contrast.
		exposure := float32(math.Min(math.Max(math.Sqrt(target/lum[i]), 0.72), 1.38))
		for j, v := range panel {
			v *= exposure
			v -= 0.18
			v *= 1.06
			v += 0.18
			panel[j] = min(max(v, 0), 1)
		}
		start := raRound(float64(i) * stride)
		overlap := end - start
		mix := make([]float32, max(overlap, 0))
		for x := range mix {
			phase := 0.0
			if overlap > 1 {
				phase = float64(x) * math.Pi / float64(overlap-1)
			}
			mix[x] = float32((1 - float64(float32(math.Cos(phase)))) / 2)
		}
		for y := 0; y < height; y++ {
			row := canvas[y*width*3:]
			prow := panel[y*panelWidth*3:]
			for x := 0; x < overlap; x++ {
				for ch := 0; ch < 3; ch++ {
					row[(start+x)*3+ch] = row[(start+x)*3+ch]*(1-mix[x]) + prow[x*3+ch]*mix[x]
				}
			}
			for x := overlap; x < panelWidth; x++ {
				for ch := 0; ch < 3; ch++ {
					row[(start+x)*3+ch] = prow[x*3+ch]
				}
			}
		}
		end = start + panelWidth
	}
	big := raster{width, height, 3, make([]uint8, len(canvas))}
	for y := 0; y < height; y++ {
		b := float64(y) / float64(height-1)
		t := math.Min(math.Max((b-0.64)/0.36, 0), 1)
		g := float32(1 - 0.23*t*t)
		for i := y * width * 3; i < (y+1)*width*3; i++ {
			big.pix[i] = raClamp8(float64(raLinearToSRGB(canvas[i]*g)) * 255)
		}
	}
	small := raResize(big, 1600, 500, 0, 0, width, height)
	if err := raCwebp(big, filepath.Join(scratch, "header@2x.webp"), scratch); err != nil {
		return err
	}
	return raCwebp(small, filepath.Join(scratch, "header.webp"), scratch)
}

func raWritePNG(r raster, path string, level png.CompressionLevel) error {
	img := image.NewRGBA(image.Rect(0, 0, r.w, r.h))
	for i := 0; i < r.w*r.h; i++ {
		img.Pix[i*4], img.Pix[i*4+1], img.Pix[i*4+2], img.Pix[i*4+3] = r.pix[i*3], r.pix[i*3+1], r.pix[i*3+2], 255
	}
	f, err := os.Create(path)
	if err != nil {
		return err
	}
	enc := png.Encoder{CompressionLevel: level}
	if err := enc.Encode(f, img); err != nil {
		f.Close()
		return err
	}
	return f.Close()
}

func raCwebp(r raster, out, scratch string) error {
	tmp := out + ".png"
	if err := raWritePNG(r, tmp, png.DefaultCompression); err != nil {
		return err
	}
	defer os.Remove(tmp)
	cmd := exec.Command("cwebp", "-quiet", "-q", "82", "-m", "6", tmp, "-o", out)
	cmd.Stderr = os.Stderr
	if err := cmd.Run(); err != nil {
		return fmt.Errorf("cwebp: %v", err)
	}
	return nil
}

func raVideoFrame(path string) (raster, error) {
	img, err := raLoad(path)
	if err != nil {
		return raster{}, err
	}
	return raFit(img, 1280, 720), nil
}

func raBlend(a, b raster, alpha float64) raster {
	out := raster{a.w, a.h, a.c, make([]uint8, len(a.pix))}
	for i := range out.pix {
		out.pix[i] = raClamp8(float64(a.pix[i])*(1-alpha) + float64(b.pix[i])*alpha)
	}
	return out
}

// raTimeline calls emit for each gameplay frame and how many 30 Hz ticks it
// is held.
func raTimeline(clips [][]string, emit func(raster, int) error) error {
	for i, clip := range clips {
		next := clips[(i+1)%len(clips)]
		var still *raster
		if len(clip) == 1 {
			f, err := raVideoFrame(clip[0])
			if err != nil {
				return err
			}
			still = &f
			// Four seconds of a still between the incoming and outgoing fades.
			if err := emit(f, 4*raFPS); err != nil {
				return err
			}
			if len(clips) == 1 {
				return nil
			}
		} else {
			for _, p := range clip[raFPS : len(clip)-raFPS] {
				f, err := raVideoFrame(p)
				if err != nil {
					return err
				}
				if err := emit(f, 1); err != nil {
					return err
				}
			}
		}
		// The first second of each clip is used by the previous transition.
		// This includes the first clip, so the final dissolve leads into its
		// motion at the beginning of the loop.
		var nextStill *raster
		if len(next) == 1 {
			f, err := raVideoFrame(next[0])
			if err != nil {
				return err
			}
			nextStill = &f
		}
		for off := 0; off < raFPS; off++ {
			var a, b raster
			var err error
			if still != nil {
				a = *still
			} else if a, err = raVideoFrame(clip[len(clip)-raFPS+off]); err != nil {
				return err
			}
			if nextStill != nil {
				b = *nextStill
			} else if b, err = raVideoFrame(next[off]); err != nil {
				return err
			}
			if err := emit(raBlend(a, b, float64(off+1)/float64(raFPS+1)), 1); err != nil {
				return err
			}
		}
	}
	return nil
}

func raMakeGameplay(clips [][]string, scratch string) error {
	output := filepath.Join(scratch, "gameplay.webp")
	var frameArgs []string
	ticks, i := 0, 0
	err := raTimeline(clips, func(f raster, count int) error {
		name := fmt.Sprintf("%06d.png", i)
		i++
		if err := raWritePNG(f, filepath.Join(scratch, name), png.BestSpeed); err != nil {
			return err
		}
		// Round cumulative time to milliseconds so 33/34 ms frames stay at 30 Hz.
		duration := raRound(float64(ticks+count)*1000/raFPS) - raRound(float64(ticks)*1000/raFPS)
		frameArgs = append(frameArgs, "-d", strconv.Itoa(duration), name)
		ticks += count
		return nil
	})
	if err != nil {
		return err
	}
	// Make every frame a keyframe. WebP delta coding can add an alpha channel
	// to otherwise opaque RGB sources.
	quality := 0
	for _, quality = range []int{80, 72, 64, 56} {
		opts := []string{"-loop", "0", "-kmax", "1", "-lossy", "-q", strconv.Itoa(quality), "-m", "4"}
		line := strings.Join(append(append(opts, frameArgs...), "-o", "gameplay.webp"), " ") + "\n"
		if err := os.WriteFile(filepath.Join(scratch, "webp-args.txt"), []byte(line), 0o644); err != nil {
			return err
		}
		cmd := exec.Command("img2webp", "webp-args.txt")
		cmd.Dir = scratch
		cmd.Stdout, cmd.Stderr = os.Stderr, os.Stderr
		if err := cmd.Run(); err != nil {
			return fmt.Errorf("img2webp: %v", err)
		}
		st, err := os.Stat(output)
		if err != nil {
			return err
		}
		fmt.Printf("gameplay.webp quality %d: %s bytes\n", quality, raComma(st.Size()))
		if st.Size() < raBudget {
			break
		}
		if quality == 56 {
			fmt.Fprintf(os.Stderr, "gameplay.webp exceeds the %s-byte target at quality %d\n", raComma(raBudget), quality)
		}
	}
	// An alpha channel shows as the VP8X alpha flag.
	f, err := os.Open(output)
	if err != nil {
		return err
	}
	defer f.Close()
	head := make([]byte, 30)
	if _, err := io.ReadFull(f, head); err == nil && string(head[12:16]) == "VP8X" && head[20]&0x10 != 0 {
		return fmt.Errorf("gameplay.webp has an alpha channel")
	}
	return nil
}

// raWriteWebP encodes frames (each held count 30 Hz ticks) as a looping,
// lossy WebP under budget. A fixed or slow camera changes little from frame
// to frame, so these clips keep img2webp's delta frames (a day at 1280x720
// and 30 fps is about 7 MB with them and 18 MB with every frame a
// keyframe). A delta frame can carry alpha, so the file is checked to
// composite opaque at every frame (raCheckOpaque).
func raWriteWebP(next func(emit func(raster, int) error) error, output string, budget int64) error {
	scratch, stem := filepath.Dir(output), strings.TrimSuffix(filepath.Base(output), ".webp")
	var frameArgs []string
	ticks, i := 0, 0
	err := next(func(f raster, count int) error {
		name := fmt.Sprintf("%s-%06d.png", stem, i)
		i++
		if err := raWritePNG(f, filepath.Join(scratch, name), png.BestSpeed); err != nil {
			return err
		}
		duration := raRound(float64(ticks+count)*1000/raFPS) - raRound(float64(ticks)*1000/raFPS)
		frameArgs = append(frameArgs, "-d", strconv.Itoa(duration), name)
		ticks += count
		return nil
	})
	if err != nil {
		return err
	}
	argsName := stem + "-args.txt"
	qualities := []int{78, 70, 62, 54, 46}
	for _, quality := range qualities {
		opts := []string{"-loop", "0", "-lossy", "-q", strconv.Itoa(quality), "-m", "4"}
		line := strings.Join(append(append(opts, frameArgs...), "-o", filepath.Base(output)), " ") + "\n"
		if err := os.WriteFile(filepath.Join(scratch, argsName), []byte(line), 0o644); err != nil {
			return err
		}
		cmd := exec.Command("img2webp", argsName)
		cmd.Dir = scratch
		cmd.Stdout, cmd.Stderr = os.Stderr, os.Stderr
		if err := cmd.Run(); err != nil {
			return fmt.Errorf("img2webp: %v", err)
		}
		st, err := os.Stat(output)
		if err != nil {
			return err
		}
		fmt.Printf("%s quality %d: %s bytes\n", filepath.Base(output), quality, raComma(st.Size()))
		if st.Size() < budget {
			break
		}
		if quality == qualities[len(qualities)-1] {
			fmt.Fprintf(os.Stderr, "%s exceeds the %s-byte target at quality %d\n", filepath.Base(output), raComma(budget), quality)
		}
	}
	return raCheckOpaque(output)
}

// raCheckOpaque reads an animated WebP's frames (RIFF ANMF chunks) and
// refuses one that can composite with a see-through pixel: a first frame
// that does not cover the canvas or carries alpha, a later frame with
// alpha drawn without blending over the canvas, or a frame before the last
// disposed to the background. The source frames are opaque, so a frame
// whose alpha blends over the opaque canvas keeps it opaque.
func raCheckOpaque(path string) error {
	data, err := os.ReadFile(path)
	if err != nil {
		return err
	}
	name := filepath.Base(path)
	if len(data) < 12 || string(data[0:4]) != "RIFF" || string(data[8:12]) != "WEBP" {
		return fmt.Errorf("%s: not a WebP", name)
	}
	u24 := func(b []byte) int { return int(b[0]) | int(b[1])<<8 | int(b[2])<<16 }
	u32 := func(b []byte) int { return int(b[0]) | int(b[1])<<8 | int(b[2])<<16 | int(b[3])<<24 }
	type chunk struct {
		id   string
		body []byte
	}
	chunks := func(b []byte) []chunk {
		var out []chunk
		for len(b) >= 8 {
			n := u32(b[4:8])
			if 8+n > len(b) {
				break
			}
			out = append(out, chunk{string(b[0:4]), b[8 : 8+n]})
			b = b[8+n+n%2:]
		}
		return out
	}
	canvasW, canvasH := 0, 0
	var frames []chunk
	for _, c := range chunks(data[12:]) {
		switch c.id {
		case "VP8X":
			if len(c.body) >= 10 {
				canvasW, canvasH = u24(c.body[4:7])+1, u24(c.body[7:10])+1
			}
		case "ANMF":
			frames = append(frames, c)
		}
	}
	if len(frames) == 0 {
		return nil // a still: img2webp wrote no animation
	}
	for i, f := range frames {
		if len(f.body) < 16 {
			return fmt.Errorf("%s: frame %d is truncated", name, i)
		}
		x, y := 2*u24(f.body[0:3]), 2*u24(f.body[3:6])
		w, h := u24(f.body[6:9])+1, u24(f.body[9:12])+1
		noBlend, dispose := f.body[15]&2 != 0, f.body[15]&1 != 0
		alpha := false
		for _, s := range chunks(f.body[16:]) {
			switch s.id {
			case "ALPH":
				alpha = true
			case "VP8L":
				// The alpha_is_used bit of the lossless header.
				if len(s.body) >= 5 && s.body[4]&0x10 != 0 {
					alpha = true
				}
			}
		}
		switch {
		case i == 0 && (x != 0 || y != 0 || w != canvasW || h != canvasH):
			return fmt.Errorf("%s: frame 0 does not cover the canvas", name)
		case i == 0 && alpha:
			return fmt.Errorf("%s: frame 0 is not opaque", name)
		case alpha && noBlend:
			return fmt.Errorf("%s: frame %d is not opaque", name, i)
		case dispose && i < len(frames)-1:
			return fmt.Errorf("%s: frame %d is disposed to the background", name, i)
		}
	}
	return nil
}

// raMakeMix writes one mix clip as its own loop: the last second dissolves
// into the first.
func raMakeMix(name string, clip []string, scratch string) error {
	if len(clip) < 3*raFPS {
		return fmt.Errorf("%s: a mix clip needs at least three seconds of frames", name)
	}
	frame := func(path string) (raster, error) {
		img, err := raLoad(path)
		if err != nil {
			return raster{}, err
		}
		return raFit(img, raMixW, raMixH), nil
	}
	frames := func(emit func(raster, int) error) error {
		for _, path := range clip[raFPS : len(clip)-raFPS] {
			f, err := frame(path)
			if err != nil {
				return err
			}
			if err := emit(f, 1); err != nil {
				return err
			}
		}
		for off := 0; off < raFPS; off++ {
			a, err := frame(clip[len(clip)-raFPS+off])
			if err != nil {
				return err
			}
			b, err := frame(clip[off])
			if err != nil {
				return err
			}
			if err := emit(raBlend(a, b, float64(off+1)/float64(raFPS+1)), 1); err != nil {
				return err
			}
		}
		return nil
	}
	return raWriteWebP(frames, filepath.Join(scratch, name+".webp"), raMixBudget)
}

// raMakeDaynight writes the daynight clip: the clock runs a whole day
// through it, so it loops with no blend.
func raMakeDaynight(clip []string, scratch string) error {
	frames := func(emit func(raster, int) error) error {
		for _, path := range clip {
			f, err := raVideoFrame(path)
			if err != nil {
				return err
			}
			if err := emit(f, 1); err != nil {
				return err
			}
		}
		return nil
	}
	return raWriteWebP(frames, filepath.Join(scratch, raDaynight+".webp"), raDaynightBudget)
}

func raMakeMasters(clips []raClip, dest string) error {
	var captures []raClip
	for _, c := range clips {
		if len(c.frames) > 1 {
			captures = append(captures, c)
		}
	}
	if len(captures) == 0 {
		return fmt.Errorf("--master needs at least one captured PNG clip")
	}
	type format struct{ w, h, fps int }
	formats := map[format]bool{}
	var one format
	for _, c := range captures {
		f, err := os.Open(c.frames[0])
		if err != nil {
			return err
		}
		cfg, _, err := image.DecodeConfig(f)
		f.Close()
		if err != nil {
			return fmt.Errorf("%s: %v", c.frames[0], err)
		}
		one = format{cfg.Width, cfg.Height, c.fps}
		formats[one] = true
	}
	if len(formats) != 1 {
		return fmt.Errorf("--master needs the same size and frame rate in every captured clip")
	}
	if one.w%2 != 0 || one.h%2 != 0 {
		return fmt.Errorf("--master needs even frame dimensions for HEVC")
	}
	if err := os.MkdirAll(dest, 0o755); err != nil {
		return err
	}
	staging, err := os.MkdirTemp(dest, ".readme-master.")
	if err != nil {
		return err
	}
	defer os.RemoveAll(staging)
	ffmpeg := []string{"-nostdin", "-hide_banner", "-loglevel", "error"}
	type pair struct{ from, to string }
	var outputs []pair
	for i, c := range captures {
		first := raFrameName.FindStringSubmatch(filepath.Base(c.frames[0]))[1]
		output := filepath.Join(staging, fmt.Sprintf("%d.mp4", i))
		args := append(append([]string(nil), ffmpeg...),
			"-framerate", strconv.Itoa(c.fps), "-start_number", first,
			"-i", fmt.Sprintf("frame-%%0%dd.png", len(first)),
			"-frames:v", strconv.Itoa(len(c.frames)), "-c:v", "libx265",
			"-preset", "fast", "-crf", "12", "-pix_fmt", "yuv420p",
			"-tag:v", "hvc1", "-movflags", "+faststart", output)
		cmd := exec.Command("ffmpeg", args...)
		cmd.Dir = filepath.Dir(c.frames[0])
		cmd.Stdout, cmd.Stderr = os.Stderr, os.Stderr
		if err := cmd.Run(); err != nil {
			return fmt.Errorf("ffmpeg: %v", err)
		}
		outputs = append(outputs, pair{output, filepath.Join(dest, "clip-"+c.name+".mp4")})
	}
	manifest := filepath.Join(staging, "clips.ffconcat")
	var list strings.Builder
	list.WriteString("ffconcat version 1.0\n")
	for _, o := range outputs {
		list.WriteString("file " + filepath.Base(o.from) + "\n")
	}
	if err := os.WriteFile(manifest, []byte(list.String()), 0o644); err != nil {
		return err
	}
	joined := filepath.Join(staging, "gameplay.mp4")
	args := append(append([]string(nil), ffmpeg...), "-f", "concat", "-i", manifest, "-c", "copy",
		"-tag:v", "hvc1", "-movflags", "+faststart", joined)
	cmd := exec.Command("ffmpeg", args...)
	cmd.Stdout, cmd.Stderr = os.Stderr, os.Stderr
	if err := cmd.Run(); err != nil {
		return fmt.Errorf("ffmpeg: %v", err)
	}
	outputs = append(outputs, pair{joined, filepath.Join(dest, "gameplay.mp4")})
	for _, o := range outputs {
		if err := os.Rename(o.from, o.to); err != nil {
			return err
		}
		st, _ := os.Stat(o.to)
		fmt.Printf("wrote %s (%s bytes)\n", o.to, raComma(st.Size()))
	}
	return nil
}
