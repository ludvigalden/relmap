use super::*;

#[test]
fn inner_adds() {
    let n: u32 = "three";
    assert_eq!(add(n, 4), 7);
}
