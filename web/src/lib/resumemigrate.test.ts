// @ts-nocheck
// Run with: node --test src/lib/resumemigrate.test.ts
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { migrateResume } from './resumemigrate.ts'

function memStore(init = {}, failGet = false) {
  const m = new Map(Object.entries(init))
  return {
    m,
    get: async (k) => { if (failGet) throw new Error('down'); return m.get(k) ?? 0 },
    set: async (k, v) => { m.set(k, v) },
    clear: async (k) => { m.delete(k) },
  }
}

test('a saved position under the shared key is used as is', async () => {
  const s = memStore({ 'dl|7|Ep 1': 300, 'dl|3': 50 })
  assert.equal(await migrateResume(s, 'dl|7|Ep 1', ['dl|3']), 300)
  assert.equal(s.m.get('dl|3'), 50, 'old key untouched')
})

test('an old show-page position moves to the shared key once', async () => {
  const s = memStore({ 'src|/ch/1': 420 })
  assert.equal(await migrateResume(s, 'dl|7|Ep 1', ['src|/ch/1', 'dl|3']), 420)
  assert.equal(s.m.get('dl|7|Ep 1'), 420)
  assert.equal(s.m.has('src|/ch/1'), false)
  // a second look finds the shared key, not the old one
  assert.equal(await migrateResume(s, 'dl|7|Ep 1', ['src|/ch/1']), 420)
})

test('an old Downloads-tab position is found too', async () => {
  const s = memStore({ 'dl|3': 90 })
  assert.equal(await migrateResume(s, 'dl|7|Ep 1', ['src|/ch/1', 'dl|3']), 90)
  assert.equal(s.m.has('dl|3'), false)
})

test('nothing saved anywhere reads as 0 and writes nothing', async () => {
  const s = memStore({})
  assert.equal(await migrateResume(s, 'dl|7|Ep 1', ['src|/ch/1']), 0)
  assert.equal(s.m.size, 0)
})

test('a failing store reads as nothing saved', async () => {
  const s = memStore({}, true)
  assert.equal(await migrateResume(s, 'dl|7|Ep 1', ['src|/ch/1']), 0)
})
