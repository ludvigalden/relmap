//! A crate that compiles, with findings of every other kind.

/// Doubles a number; see [`missing_item`].
pub fn double(x: u32) -> u32 {
    return x * 2;
}

pub fn  spaced( ) -> u32 { 1 }

#[cfg(test)]
mod tests {
    #[test]
    fn doubles() {
        assert_eq!(super::double(2), 4);
    }

    #[test]
    fn fails() {
        assert_eq!(super::double(2), 5);
    }
}
