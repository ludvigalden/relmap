package ledgerclient

import "github.com/tern-dev/tern/pkg/go/internal/wire"

func Post(n int) { wire.Send(n) }
