package extra

import (
	"fmt"

	"github.com/tern-dev/tern/pkg/go/ledgerclient"
)

func Run() {
	fmt.Println("run")
	ledgerclient.Post(1)
}
