//! A crate with nothing to report.

/// Adds two numbers.
///
/// ```
/// assert_eq!(good::add(1, 2), 3);
/// ```
///
/// ```ignore
/// good::add(u32::MAX, 1);
/// ```
pub fn add(a: u32, b: u32) -> u32 {
    a + b
}

pub mod child;
// mod commented;
