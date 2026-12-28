package main

import (
	"bytes"
	_ "embed"
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"time"
)

//go:embed page.html
var pageHTML []byte

// page writes result.html, at most once a minute until the end.
func (r *Run) page(end bool) {
	if !end && time.Since(r.paged) < time.Minute {
		return
	}
	r.paged = time.Now()
	data := map[string]any{
		"results": r.results,
		"began":   r.began.Format("2006-01-02 15:04"),
		"took":    seconds(time.Since(r.began)),
		"calls":   r.calls, "crashes": r.crashes, "starts": r.ick.starts, "done": end,
		"book": len(r.book.rows),
	}
	b, err := json.Marshal(data) // json escapes < and >, so it may stand in a script
	if err != nil {
		return
	}
	path := filepath.Join(r.o.out, "result.html")
	if err := os.WriteFile(path+".new", bytes.Replace(pageHTML, []byte("{{DATA}}"), b, 1), 0o644); err == nil {
		err = os.Rename(path+".new", path)
	}
	if err != nil {
		fmt.Fprintln(os.Stderr, "the page:", err)
	}
}
