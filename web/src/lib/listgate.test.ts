// @ts-nocheck
// Run with: node --test src/lib/listgate.test.ts
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { progressWrite, retryDelay, LIST_NOT_READY } from './listgate.ts'

test('no progress is written before the list has loaded, even when the cached value reads 0', () => {
  assert.equal(progressWrite(undefined, 5, false), 'not-ready')
  assert.equal(progressWrite(0, 5, false), 'not-ready')
  assert.equal(progressWrite(3, 1, false), 'not-ready')
})

test('a write never lowers real progress', () => {
  assert.equal(progressWrite(12, 11, true), 'lower')
  assert.equal(progressWrite(12, 12, true), 'write')
  assert.equal(progressWrite(12, 13, true), 'write')
})

test('a title not on the list yet can be written from zero once the list has loaded', () => {
  assert.equal(progressWrite(undefined, 0, true), 'write')
  assert.equal(progressWrite(undefined, 4, true), 'write')
})

test('the list is retried with a growing, capped delay', () => {
  assert.equal(retryDelay(0), 5_000)
  assert.equal(retryDelay(1), 10_000)
  assert.equal(retryDelay(2), 20_000)
  assert.equal(retryDelay(20), 120_000)
})

test('the message is plain and has no dashes', () => {
  assert.ok(LIST_NOT_READY.length > 0)
  assert.ok(!LIST_NOT_READY.includes('—') && !LIST_NOT_READY.includes('–'))
})
