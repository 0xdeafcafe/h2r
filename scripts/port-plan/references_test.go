package main

import "testing"

func TestRegisteredCodeRootsUnconvertedCalleesAndCallbacks(t *testing.T) {
	inv, err := readInventory(discoveryWrite(t, discoveryFixture()))
	if err != nil {
		t.Fatal(err)
	}
	installed := map[string]bool{"00001000": true}
	if got := callbackReferences(inv, installed); got != "0x00002000,0x00002004,0x00003000," {
		t.Fatalf("held interior address and table target: %q", got)
	}
	installed["00002000"] = true
	if got := callbackReferences(inv, installed); got != "0x00002004,0x00003000," {
		t.Fatalf("registered callback retained or its own table lost: %q", got)
	}
}
