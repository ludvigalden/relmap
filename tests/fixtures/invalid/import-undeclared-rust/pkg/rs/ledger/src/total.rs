// The ledger names the report crate, which its manifest does not list:
// the report crate depends on the ledger, not the other way round.
use tern_report::PdfWriter;

pub fn total(xs: &[f64]) -> f64 {
    crate::round::half_even(xs.iter().sum())
}
