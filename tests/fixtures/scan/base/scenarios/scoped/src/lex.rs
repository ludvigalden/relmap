// TKT-1 in a line comment.
/* outer /* inner */ TKT-1 after the inner block */
fn f<'a>(s: &'a str) -> char { '"' } // TKT-1 after a char
const R: &str = r#"TKT-2 in a raw string // "# ;
const S: &str = "TKT-2 /* in a string */";
const T: &[u8] = b"TKT-2"; // TKT-1 after a byte string
