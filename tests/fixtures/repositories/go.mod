module example.test/rig

go 1.24

require example.test/toolkit-go v0.3.0

// A replacement by a directory, and one by another module.
replace example.test/toolkit-go => ../toolkit-go

replace example.test/old v1.0.0 => example.test/new v1.2.0
