const ROOT: &std::ffi::CStr = cr"\";
use tern_report::csv;

pub fn total(xs: &[f64]) -> f64 {
    crate::round::half_even(xs.iter().sum())
}
