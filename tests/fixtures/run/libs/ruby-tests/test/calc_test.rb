require "minitest/autorun"

class CalcTest < Minitest::Test
  def test_adds
    assert_equal 2, 1 + 1
  end

  def test_subtracts
    assert_equal 1, 2 - 1
  end
end
