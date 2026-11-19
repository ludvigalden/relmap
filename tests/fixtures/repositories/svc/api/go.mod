module example.test/rig/svc/api

go 1.24

require (
	example.test/toolkit-go v0.3.0
	example.test/rig v0.0.0
)

replace (
	example.test/toolkit-go => ../../../toolkit-go // the sibling
	example.test/rig => ../..
	example.test/moved v1.0.0 => example.test/elsewhere v1.0.1
)
