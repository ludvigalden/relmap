#[cfg(test)] const fn gated_const() -> u8 { 1 }
#[cfg(test)] unsafe fn gated_unsafe() {}
#[cfg(test)] extern "C" fn gated_extern() {}
