#[cfg_attr(test, derive(Debug))]
pub struct Plain;

#[cfg_attr(test, mutants::skip)]
pub fn plain() {}
