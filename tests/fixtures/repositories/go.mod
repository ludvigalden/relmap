module example.test/rig

go 1.24

require example.test/support-go v0.3.0

// A replacement by a directory, and one by another module.
replace example.test/support-go => ../support-go

replace example.test/old v1.0.0 => example.test/new v1.2.0
