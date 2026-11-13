from sample import add


def test_adds() -> None:
    assert add(1, 2) == 3


def test_fails() -> None:
    assert add(1, 2) == 4
