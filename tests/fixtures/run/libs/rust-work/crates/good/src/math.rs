//! Arithmetic kept to itself.

fn double(n: u32) -> u32 {
    n * 2
}

/// Four times a number.
pub fn quadruple(n: u32) -> u32 {
    double(double(n))
}
