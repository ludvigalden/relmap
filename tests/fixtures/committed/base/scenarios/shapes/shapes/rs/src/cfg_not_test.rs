#[cfg(not(test))]
pub fn real() {}

#[cfg(all(unix, not(test)))]
mod platform {
    pub fn b() {}
}

#[cfg(feature = "test-utils")]
pub mod fixtures {}

#[cfg(not(all(test, unix)))]
pub fn not_all() {}

#[cfg(not(any(test, windows)))]
pub fn not_any() {}
