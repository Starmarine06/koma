// @ts-nocheck
// Run with: node --test src/lib/party.test.ts
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { newCode, cleanCode, roomKeys, seal, unseal, expectedAt, isNews } from './party.ts'

test('codes can be typed back in', () => {
  const code = newCode()
  assert.equal(cleanCode(` ${code.slice(0, 5).toLowerCase()}-${code.slice(5)} `), code)
  assert.equal(cleanCode('short'), '')
  assert.equal(cleanCode('OOOOOOOOOO'), '')
})

test('only someone with the code can read a message', async () => {
  const a = await roomKeys('ABCDEFGHJK')
  const b = await roomKeys('ABCDEFGHJM')
  assert.equal(a.id.length, 64)
  assert.notEqual(a.id, b.id)
  const beat = { kind: 'state', paused: false, at: 12.5, show: 'Frieren', ep: 3 }
  const sealed = await seal(a.key, beat)
  assert.ok(!sealed.includes('Frieren'))
  assert.deepEqual(await unseal(a.key, sealed), beat)
  assert.equal(await unseal(b.key, sealed), null)
  assert.equal(await unseal(a.key, 'junk'), null)
})

test('a change from the room is not sent back to it', () => {
  const room = { paused: false, at: 100, heard: 1000 }
  assert.equal(expectedAt(room, 3000), 102)
  assert.equal(isNews(room, false, 102.5, 3000), false)
  assert.equal(isNews(room, true, 102, 3000), true)
  assert.equal(isNews(room, false, 130, 3000), true)
  assert.equal(isNews(null, false, 0, 0), true)
})
