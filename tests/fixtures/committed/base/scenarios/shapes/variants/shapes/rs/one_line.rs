pub fn a() {}

#[cfg(test)]
mod checks {
    #[test] fn one_line() { assert_eq!(1, 1); }
}
