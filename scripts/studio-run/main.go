// Command studio-run starts one ick (and one game, when a step asks for it)
// and does every step of the steps files against it, in a row, over one kept
// connection. What came of each step is in OUT/result.jsonl as it goes, and
// OUT/result.html shows it all (docs/dev/studio-run.md).
//
//	go -C scripts/studio-run run . --studio H2STUDIO --disc ISO --steps DIR --out DIR
//	        [--tags DIR] [--imports DIR] [--game H2 --image DIR] [--only AREA] [--from N] [--data DIR]
//	go -C scripts/studio-run run . --dry --steps DIR
package main

import (
	"flag"
	"fmt"
	"os"
	"os/signal"
	"path/filepath"
	"syscall"
	"time"
)

// Options are the command line's.
type Options struct {
	studio, disc, steps, out, tags, data, imports string
	game, image, gameArgs                         string
	only                                          string
	from                                          int
	dry, answers                                  bool
	repo, book, design                            string
	crashAt                                       int
	goOn                                          bool
	all, ickGame, outside                         bool
}

func main() {
	o := &Options{}
	flag.StringVar(&o.studio, "studio", "", "the h2studio to start; h2 and level-view stand beside it")
	flag.StringVar(&o.disc, "disc", "", "the Halo 2 disc image")
	flag.StringVar(&o.steps, "steps", "", "the folder of NN-AREA.steps files, or one file")
	flag.StringVar(&o.out, "out", "", "the folder for the results")
	flag.StringVar(&o.tags, "tags", "", "a tags folder: a copy that shares its blocks is ick's own `tags`")
	flag.StringVar(&o.imports, "imports", "", "a data folder that Halo 3 levels were imported to: ick's own data gets a copy of their light, pictures and water")
	flag.StringVar(&o.data, "data", "", "keep ick's data in this folder (default: a new one, gone at the end)")
	flag.StringVar(&o.game, "game", "", "the h2 that serves the game, for g lines")
	flag.StringVar(&o.image, "image", "", "the built game image, for g lines")
	flag.StringVar(&o.gameArgs, "game-args", "", "more words for h2 serve")
	flag.StringVar(&o.only, "only", "", "only these files: a number, a name or an area, commas between")
	flag.IntVar(&o.from, "from", 0, "start at the file with this number")
	flag.BoolVar(&o.dry, "dry", false, "check the steps files and start nothing")
	flag.BoolVar(&o.answers, "answers", false, "also keep each whole answer in OUT/answers.jsonl")
	flag.StringVar(&o.repo, "repo", "", "the checkout --dry reads the methods from (default: this one)")
	flag.StringVar(&o.book, "book", "", "rows.jsonl of the test book (default: ../../book beside --steps)")
	flag.StringVar(&o.design, "design", "", "the drawings, NAME.png (default: ../../design beside --steps)")
	flag.IntVar(&o.crashAt, "crash-at", 0, "a trial of the runner: kill its own ick before the Nth call")
	flag.BoolVar(&o.goOn, "go-on", false, "while writing steps: a failed step ends nothing and resets nothing")
	flag.BoolVar(&o.all, "all", false, "do the optional features too")
	flag.BoolVar(&o.ickGame, "ick-game", false, "let ick start a game of its own where a step asks it to")
	flag.BoolVar(&o.outside, "outside", false, "allow calls that use an account, a model or a linked device")
	flag.Parse()
	if err := o.settle(); err != nil {
		fmt.Fprintln(os.Stderr, "studio-run:", err)
		os.Exit(2)
	}
	files, bad := readSteps(o.steps, o.only, o.from)
	if o.dry {
		bad = append(bad, dry(o, files)...)
	}
	for _, e := range bad {
		fmt.Println(e)
	}
	if o.dry {
		count(files, len(bad))
	}
	if len(bad) > 0 {
		os.Exit(1)
	}
	if o.dry {
		return
	}
	r, err := newRun(o, files)
	if err != nil {
		fmt.Fprintln(os.Stderr, "studio-run:", err)
		os.Exit(1)
	}
	// Stopping the runner ends what it started and leaves the page.
	stop := make(chan os.Signal, 1)
	signal.Notify(stop, os.Interrupt, syscall.SIGTERM)
	go func() {
		<-stop
		r.stopping.Store(true)
		<-stop
		os.Exit(130)
	}()
	err = r.all()
	if e := r.close(); err == nil {
		err = e
	}
	if err != nil {
		fmt.Fprintln(os.Stderr, "studio-run:", err)
		os.Exit(1)
	}
}

func (o *Options) settle() error {
	if o.steps == "" {
		return fmt.Errorf("--steps DIR is needed")
	}
	for _, p := range []*string{&o.studio, &o.disc, &o.steps, &o.out, &o.tags, &o.data, &o.imports, &o.game, &o.image, &o.repo, &o.book, &o.design} {
		if *p != "" {
			a, err := filepath.Abs(*p)
			if err != nil {
				return err
			}
			*p = a
		}
	}
	keep := filepath.Dir(filepath.Dir(o.steps))
	if st, err := os.Stat(o.steps); err == nil && !st.IsDir() {
		keep = filepath.Dir(keep)
	}
	if b := filepath.Join(keep, "book", "rows.jsonl"); o.book == "" && isFile(b) {
		o.book = b
	}
	if d := filepath.Join(keep, "design"); o.design == "" {
		if _, err := os.Stat(d); err == nil {
			o.design = d
		}
	}
	if o.dry {
		if o.repo == "" {
			// go -C puts us in scripts/studio-run.
			o.repo, _ = filepath.Abs("../..")
		}
		return nil
	}
	if !isFile(o.studio) || !isFile(o.disc) || o.out == "" {
		return fmt.Errorf("--studio H2STUDIO, --disc ISO and --out DIR are needed")
	}
	return nil
}

func count(files []*File, bad int) {
	var features, optional, steps, proved, eyes, pics, only, left int
	for _, f := range files {
		all := append([]*Step{}, f.Setup...)
		for _, ft := range f.Features {
			if ft.Optional {
				optional++
				continue
			}
			features++
			all = append(all, ft.Steps...)
		}
		for _, s := range all {
			if s.Kind == "left" {
				left++
				continue
			}
			if s.Kind != "c" && s.Kind != "g" {
				continue
			}
			steps++
			w, e := false, false
			for _, l := range s.After {
				w = w || (l.Kind == "want" && l.Op != "ok")
				e = e || l.Kind == "see"
				if l.Kind == "pic" {
					pics++
				}
			}
			if w {
				proved++
			}
			if e {
				eyes++
			}
			if !w && !e {
				only++
			}
		}
	}
	fmt.Printf("%d files, %d features and %d optional; without those %d calls, %d pictures: %d proved by a want, %d for the eyes, %d only have to answer; %d left; %d faults\n",
		len(files), features, optional, steps, pics, proved, eyes, only, left, bad)
}

func seconds(d time.Duration) string { return fmt.Sprintf("%.1f s", d.Seconds()) }
