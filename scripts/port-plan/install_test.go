package main

import (
	"strings"
	"testing"
)

func TestEntryABI(t *testing.T) {
	src := "pub fn lookup<E>(ecx: u32, stack: u32, host: &mut impl WordHost<Error = E>,) -> Result<(u32, u32), E> {"
	got, err := invocation("table::lookup", "edi", src)
	if err != nil || got != "(h.cpu.eax,h.cpu.edi) = oxidised::table::lookup(h.cpu.ecx,h.cpu.esp,&mut *h)?;" {
		t.Fatal(got, err)
	}
	for _, bad := range []string{"xmm0", "esp", "eax", "edi,edi", ""} {
		if _, err := invocation("lookup", bad, src); err == nil {
			t.Errorf("accepted result %q", bad)
		}
	}
	if _, err := invocation("lookup", "edi", strings.Replace(src, "ecx", "xmm0", 1)); err == nil {
		t.Error("accepted XMM argument")
	}
	if _, err := invocation("bad();::lookup", "edi", src); err == nil {
		t.Error("accepted invalid symbol")
	}
}
