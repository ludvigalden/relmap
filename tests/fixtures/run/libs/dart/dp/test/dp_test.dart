import 'package:test/test.dart';
import 'package:dp/dp.dart';

void main() {
  test('adds', () => expect(add(1, 1), 2));
  test('fails', () => expect(add(1, 1), 3));
}
