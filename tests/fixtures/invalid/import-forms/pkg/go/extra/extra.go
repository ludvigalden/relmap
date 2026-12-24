package extra

import "fmt"; import ledger "github.com/tern-dev/tern/pkg/go/ledgerclient"

func Run() { fmt.Println(); ledger.Post(1) }
