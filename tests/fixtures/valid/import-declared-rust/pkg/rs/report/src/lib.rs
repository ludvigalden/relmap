// The report crate imports the ledger, which its manifest lists. The
// generator and the binary are named only in comments and a string,
// which are not imports.
// use tern_gen::theme;
/* use tern_bin::cmd;
use tern_gen::theme; */
use std::fmt;
use tern_ledger::total;

mod csv;
mod pdf;

const DOC: &str = "
use tern_gen::theme;
";

pub fn first<'a>(xs: &'a [u8]) -> &'a [u8] {
    xs
}
