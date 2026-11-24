pub fn a() {}

#[rstest]
#[case(1)]
fn cases(#[case] n: u32) {
    assert!(n > 0);
}
