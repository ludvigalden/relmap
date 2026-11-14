package lint

import "testing"

func TestPasses(t *testing.T) {}

func TestFails(t *testing.T) {
	t.Errorf("got %d, want %d", 1, 2)
}
