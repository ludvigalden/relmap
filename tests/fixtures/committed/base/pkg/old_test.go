package x

import "testing"

func TestOld(t *testing.T) {
	if Add(1, 1) != 2 {
		t.Fatal("sum")
	}
}

func TestOlder(t *testing.T) {}
