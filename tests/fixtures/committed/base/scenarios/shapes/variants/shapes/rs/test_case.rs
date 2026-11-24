pub fn a() {}

#[test_case(1 ; "one")]
#[test_case(2 ; "two")]
fn numbered(n: u32) {
    assert!(n > 0);
}
