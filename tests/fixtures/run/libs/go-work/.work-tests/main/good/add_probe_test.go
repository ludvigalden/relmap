package good

import "testing"

func TestAddProbe(t *testing.T) {
	if Add(2, 2) != 4 {
		t.Fatal("wrong sum")
	}
}

func TestAddWrong(t *testing.T) {
	if got := Add(2, 2); got != 5 {
		t.Errorf("Add(2, 2) is %d", got)
	}
}
