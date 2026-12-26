// @ts-nocheck
// Run with: node --test src/lib/fillerlogic.test.ts
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { tagFor, fillerNumbers, nextUnskipped } from './fillerlogic.ts'

const flags = [
  { number: 1, filler: false, recap: false },
  { number: 2, filler: false, recap: true },
  { number: 3, filler: true, recap: false },
  { number: 4, filler: true, recap: true },
  { number: 5, filler: false, recap: false },
]

test('tagFor gives Filler or Recap, filler first, and nothing for canon or unknown episodes', () => {
  assert.equal(tagFor(flags, 1), null)
  assert.equal(tagFor(flags, 2), 'Recap')
  assert.equal(tagFor(flags, 3), 'Filler')
  assert.equal(tagFor(flags, 4), 'Filler')
  assert.equal(tagFor(flags, 99), null)
  assert.equal(tagFor([], 3), null)
  assert.equal(tagFor(flags, 0), null)
  assert.equal(tagFor(flags, NaN), null)
})

test('fillerNumbers keeps only filler episodes', () => {
  assert.deepEqual([...fillerNumbers(flags)].sort(), [3, 4])
})

test('next without skipping just steps one chapter, same as before', () => {
  const nums = [5, 4, 3, 2, 1] // newest first, as the chapter list is
  const f = new Set<number>([3])
  assert.equal(nextUnskipped(4, nums, false, f), 3)
  assert.equal(nextUnskipped(0, nums, false, f), -1)
})

test('next with skipping passes over filler chapters', () => {
  // index 0 is the newest episode, so Next walks towards index 0
  const nums = [6, 5, 4, 3, 2, 1]
  const f = new Set<number>([2, 3])
  assert.equal(nextUnskipped(5, nums, true, f), 2) // from ep 1: ep 2 and ep 3 are filler, lands on ep 4
  assert.equal(nextUnskipped(5, nums, false, f), 4) // without skipping it is just ep 2
})

test('next returns -1 when only filler is left', () => {
  const nums = [3, 2, 1]
  const f = new Set<number>([2, 3])
  assert.equal(nextUnskipped(2, nums, true, f), -1)
})

test('previous moves backwards and can use the same rule', () => {
  const nums = [1, 2, 3, 4]
  assert.equal(nextUnskipped(0, nums, true, new Set([2]), 1), 2)
})
