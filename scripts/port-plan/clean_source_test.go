package main

import "testing"

func TestCleanSourceReason(t *testing.T) {
	for _, tt := range []struct {
		name, source, want string
	}{
		{"next", "pub fn next(count: u32) -> u32 { count.wrapping_add(1) }", ""},
		{"reset", "pub fn reset() {}", ""},
		{"eligible", `/// fn ignored() { unsafe }
pub /* nested /* } */ guest */ fn eligible(
    actor: &Actor, flags: u32,
) -> bool {
    if actor.active { checks::enabled(flags) } else { false }
} // pub fn other() {}`, ""},
		{"bad-name", "pub fn bad-name() {}", "invalid-name"},
		{"match", "pub fn match() {}", "invalid-name"},
		{"_", "pub fn _() {}", "invalid-name"},
		{"next", "pub fn other() {}", "name-mismatch"},
		{"next", "fn next() {}", "expected-plain-pub-fn"},
		{"next", "pub fn next<E>() {}", "expected-plain-pub-fn"},
		{"next", "pub fn next() {} pub fn other() {}", "extra-item"},
		{"next", "pub fn next() { fn other() {} }", "extra-item"},
		{"next", "pub fn next() {} include!()", "macro"},
		{"next", "pub fn next() { todo /* comment */ !() }", "macro"},
		{"next", "pub fn next() { unsafe { run() } }", "unsafe-code"},
		{"next", "pub fn next() { r#unsafe() }", "unsupported-syntax"},
		{"next", "pub fn next() { /* }", "unsupported-syntax"},
		{"next", "pub fn next(broken) {}", "invalid-signature"},
		{"next", "pub fn next() { x[0) }", "invalid-body"},
		{"next", "pub fn next() {", "invalid-body"},
		{"next", "pub fn next() {} {}", "trailing-code"},
		{"next", "pub fn next(cpu: &GuestCpu) {}", "guest-state"},
		{"next", "pub fn next(h: &mut WordHost) {}", "guest-state"},
		{"next", "pub fn next() { h./* foo */callout() }", "guest-state"},
		{"next", "pub fn next() { stack_offset() }", "guest-state"},
		{"next", "pub fn next(eax: u32) {}", "register"},
		{"next", "pub fn next() { result.XMM0_0 }", "register"},
		{"next", "pub fn next() { sub_001a32ef() }", "placeholder"},
		{"sub_123456", "pub fn sub_123456() {}", "placeholder"},
		{"next", "pub fn next(arg0: u32) {}", "placeholder"},
	} {
		if got := cleanSourceReason(tt.source, tt.name); got != tt.want {
			t.Errorf("%q, name %q: got %q, want %q", tt.source, tt.name, got, tt.want)
		}
	}
}
