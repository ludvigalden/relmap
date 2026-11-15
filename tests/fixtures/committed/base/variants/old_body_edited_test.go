package x

import "testing"

func TestOld(t *testing.T) {
	if Add(2, 1) != 3 {
		t.Fatal("sum of three")
	}
}

func TestOlder(t *testing.T) {}
