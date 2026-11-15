package good

import "testing"

func TestAddBroken(t *testing.T) {
	var n int = "four"
	if Add(n, 0) != 4 {
		t.Fatal("wrong sum")
	}
}
