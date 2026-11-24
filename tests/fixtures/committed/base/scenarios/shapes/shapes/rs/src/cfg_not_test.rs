#[cfg(not(test))]
pub fn real() {}

#[cfg(all(unix, not(test)))]
mod platform {
    pub fn b() {}
}

#[cfg(feature = "test-utils")]
pub mod fixtures {}
