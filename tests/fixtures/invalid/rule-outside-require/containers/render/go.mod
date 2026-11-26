module github.com/demo/containers/render

go 1.25

require (
	github.com/demo/pkg/go/jobs v0.0.0
	github.com/acme/queue v1.4.0
	golang.org/x/text v0.20.0 // indirect
)

replace github.com/demo/pkg/go/jobs => ../../pkg/go/jobs
