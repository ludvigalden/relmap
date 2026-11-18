import os, sys
from typing import List


def double(x: int) -> int:
    return x * 2


def names(items: List[str]) -> list[str]:
    unused = 1
    return [str(i) for i in items]


def wrong() -> int:
    return "not a number"
