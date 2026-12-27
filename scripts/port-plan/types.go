package main

// Each Method is one emitted desktop entry. The export only adds evidence.
type Method struct {
	Entry, Module, Name, Section, Source string
	Bytes                                int
	Callers, Slots, Interior, Rust       []string
	Status, Reason, Blocker, File, Line  string
	Callees                              []string
	References                           []string // Address-taken callbacks and tables, excluding ordinary calls.
	AddressTaken                         bool     // A stored or held address can have callers outside the direct graph.
	Shared                               []string
}

type Inventory struct {
	Image, Keep string
	Methods     map[string]*Method
}
