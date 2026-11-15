pub fn three() -> u32 {
    3
}

#[test]
fn three_is_three() {
    assert_eq!(three(), 3);
}
