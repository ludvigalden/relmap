package lex

// TKT-1 in a line comment.
var a = "TKT-2 in a string" // TKT-1 after a string
var b = `TKT-2 in a raw string // still the string`
var c = '"' /* TKT-1 in a block */ + "\"TKT-2"
/*
TKT-1 on a line of a block
*/
var d = "// TKT-2 is no comment"
var e = 1 //nolint:lll // TKT-8 in a comment that speaks to a tool
