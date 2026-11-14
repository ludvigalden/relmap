package dep

import "example.com/sample/broken"

// Twice calls a package that does not compile.
func Twice() int {
	return broken.Wrong() * 2
}
