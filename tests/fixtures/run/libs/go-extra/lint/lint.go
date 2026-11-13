package lint

import "fmt"

// Show prints a number with the wrong verb.
func Show(n int) {
	fmt.Printf("%s\n", n)
}
