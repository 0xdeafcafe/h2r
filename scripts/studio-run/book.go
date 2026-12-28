package main

import (
	"bufio"
	"encoding/json"
	"os"
)

// A Row is one feature of the test book. Its number is its place among the
// features of its area.
type Row struct {
	Area    string `json:"area"`
	Feature string `json:"feature"`
	Drawing string `json:"drawing"`
	num     int
}

// Book is the test book, empty when there is none.
type Book struct {
	rows  []*Row
	areas map[string]bool
}

func readBook(o *Options) *Book {
	b := &Book{areas: map[string]bool{}}
	f, err := os.Open(o.book)
	if err != nil {
		return b
	}
	defer f.Close()
	seen := map[string]int{}
	in := bufio.NewScanner(f)
	in.Buffer(nil, 4<<20)
	for in.Scan() {
		r := &Row{}
		if json.Unmarshal(in.Bytes(), r) != nil {
			continue
		}
		seen[r.Area]++
		r.num = seen[r.Area]
		b.rows, b.areas[r.Area] = append(b.rows, r), true
	}
	return b
}

func (b *Book) find(area string, num int) *Row {
	for _, r := range b.rows {
		if r.Area == area && r.num == num {
			return r
		}
	}
	return nil
}
