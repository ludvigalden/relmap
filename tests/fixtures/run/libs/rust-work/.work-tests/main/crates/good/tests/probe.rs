#[test]
fn probe_adds() {
    assert_eq!(good::add(2, 2), 4);
}

#[test]
fn probe_wrong() {
    assert_eq!(good::add(2, 2), 5);
}
