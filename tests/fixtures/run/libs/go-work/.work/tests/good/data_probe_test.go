package good

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// Data the work test keeps beside it, found through RELMAP_WORK_DIR.
func TestAddData(t *testing.T) {
	b, err := os.ReadFile(filepath.Join(os.Getenv("RELMAP_WORK_DIR"), "testdata", "sum.txt"))
	if err != nil {
		t.Fatal(err)
	}
	if strings.TrimSpace(string(b)) != "four" || Add(2, 2) != 4 {
		t.Fatalf("sum.txt holds %q", b)
	}
}
