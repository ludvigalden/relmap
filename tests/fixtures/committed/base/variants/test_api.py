from api import serve


def test_serve():
    assert serve() == "ok"
