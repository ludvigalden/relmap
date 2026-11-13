import gleeunit

pub fn main() -> Nil {
  gleeunit.main()
}

pub fn adds_test() {
  assert 1 + 1 == 3
}

pub fn fails_test() {
  assert 1 + 1 == 3
}
