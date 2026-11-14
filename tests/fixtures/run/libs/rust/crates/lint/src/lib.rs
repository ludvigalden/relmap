//! A crate that compiles, with findings of every other kind.

/// Doubles a number; see [`missing_item`].
pub fn double(x: u32) -> u32 {
    return x * 2;
}

pub fn  spaced( ) -> u32 { 1 }

/// Doubles twice.
///
/// ```
/// assert_eq!(lint::quadruple(1), 4);
/// ```
///
/// ```
/// assert_eq!(lint::quadruple(1), 5);
/// ```
pub fn quadruple(x: u32) -> u32 {
    double(double(x))
}
