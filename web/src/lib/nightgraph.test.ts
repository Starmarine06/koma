// @ts-nocheck
// Run with: node --test src/lib/nightgraph.test.ts
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { NIGHT, nightRoute, canRouteSound } from './nightgraph.ts'

test('night off routes the sound straight through with no processing', () => {
  assert.deepEqual(nightRoute(false), [])
})

test('night on runs voice lift, then compressor, then makeup gain, in that order', () => {
  assert.deepEqual(nightRoute(true), ['voice', 'comp', 'makeup'])
})

test('the chain stays gentle', () => {
  assert.ok(NIGHT.ratio > 1 && NIGHT.ratio <= 6)
  assert.ok(NIGHT.threshold < 0 && NIGHT.threshold > -40)
  assert.ok(NIGHT.makeup > 1 && NIGHT.makeup < 2)
  assert.ok(NIGHT.voiceDb > 0 && NIGHT.voiceDb <= 4)
})

test('sound is only routed when the browser can read it', () => {
  // files load with crossOrigin set, so they can be read
  assert.equal(canRouteSound('anonymous', false), true)
  // hls.js and dash.js play through MediaSource, which is never cross-origin
  assert.equal(canRouteSound(null, true), true)
  // a plain cross-origin element without CORS would go silent once routed
  assert.equal(canRouteSound(null, false), false)
  assert.equal(canRouteSound('', false), false)
})
