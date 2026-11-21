// A package importing its own module, whose path lies below the root
// module's: the longer module path names it.
package main

import "github.com/tern-dev/tern/pkg/go/extra"

func main() { extra.Run() }
