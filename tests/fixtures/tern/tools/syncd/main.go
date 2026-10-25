package main

import "github.com/tern-dev/tern/pkg/go/internal/wire"

const batchSize = 500

func main() { wire.Send(batchSize) }
