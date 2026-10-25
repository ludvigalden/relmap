pub fn total(xs: &[f64]) -> f64 {
    crate::round::half_even(xs.iter().sum())
}
