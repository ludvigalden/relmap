import { test } from 'vitest'
import { one } from './one.js'

test('one is one', () => {
  if (one !== 1) throw new Error('one')
})
