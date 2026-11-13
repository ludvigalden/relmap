package lint

import (
	"fmt"
	"os"
)

// Show prints a number with the wrong verb.
func Show(n int) {
	fmt.Printf("%s\n", n)
}

// Remove ignores the error it gets.
func Remove(path string) {
	os.Remove(path)
}

func  Spaced() int { return 1 }
