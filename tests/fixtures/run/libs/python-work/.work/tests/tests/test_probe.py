from sample import add


def test_probe_adds() -> None:
    assert add(2, 2) == 4


def test_probe_wrong() -> None:
    assert add(2, 2) == 5
