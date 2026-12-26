// @ts-nocheck
// Run with: node --test src/lib/gamepadmap.test.ts
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { commandFor, inputsOf, fireList, keyInit, pickNext, controlFor, onControl, FIRST_DELAY, REPEAT_EVERY } from './gamepadmap.ts'

test('app scope: d-pad moves focus, A clicks, B goes back', () => {
  assert.deepEqual(commandFor('app', 'right'), { kind: 'move', dir: 'right' })
  assert.deepEqual(commandFor('app', 'A'), { kind: 'click' })
  assert.deepEqual(commandFor('app', 'B'), { kind: 'action', id: 'back', repeat: false })
  assert.equal(commandFor('app', 'X'), undefined)
})

test('player scope drives the existing player actions', () => {
  assert.equal(commandFor('player', 'A').id, 'p-toggle')
  assert.equal(commandFor('player', 'B').id, 'p-close')
  assert.equal(commandFor('player', 'left').id, 'p-seek-back')
  assert.equal(commandFor('player', 'up').id, 'p-vol-up')
  assert.equal(commandFor('player', 'RB').id, 'p-skip-fwd')
  assert.equal(commandFor('player', 'Y').id, 'p-fullscreen')
})

test('reader scope turns pages and closes', () => {
  assert.equal(commandFor('reader', 'A').id, 'r-next-page')
  assert.equal(commandFor('reader', 'B').id, 'r-close')
  assert.equal(commandFor('reader', 'down').id, 'r-scroll-down')
})

test('inputsOf reads buttons, d-pad and the left stick', () => {
  const pressed = Array(16).fill(false)
  pressed[0] = true
  pressed[14] = true
  assert.deepEqual(inputsOf(pressed, [0, 0]), ['A', 'left'])
  assert.deepEqual(inputsOf(Array(16).fill(false), [0.9, 0.1]), ['right'])
  assert.deepEqual(inputsOf(Array(16).fill(false), [0.1, -0.8]), ['up'])
  assert.deepEqual(inputsOf(Array(16).fill(false), [0.3, 0.3]), [])
})

test('fireList fires a press once and repeats only held movement', () => {
  const timers = new Map()
  const none = new Set()
  assert.deepEqual(fireList('app', none, ['A', 'down'], timers, 0), ['A', 'down'])
  // still held, too early: nothing
  assert.deepEqual(fireList('app', new Set(['A', 'down']), ['A', 'down'], timers, FIRST_DELAY - 1), [])
  // held past the first delay: movement fires again, the button does not
  assert.deepEqual(fireList('app', new Set(['A', 'down']), ['A', 'down'], timers, FIRST_DELAY), ['down'])
  assert.deepEqual(fireList('app', new Set(['A', 'down']), ['A', 'down'], timers, FIRST_DELAY + REPEAT_EVERY), ['down'])
})

test('fireList clears the timer on release', () => {
  const timers = new Map()
  fireList('player', new Set(), ['left'], timers, 0)
  fireList('player', new Set(['left']), [], timers, 10)
  assert.equal(timers.has('left'), false)
})

test('keyInit parses combos into KeyboardEvent fields', () => {
  assert.deepEqual(keyInit('Space'), { key: ' ', ctrlKey: false, altKey: false, shiftKey: false })
  assert.deepEqual(keyInit('Alt+ArrowLeft'), { key: 'ArrowLeft', ctrlKey: false, altKey: true, shiftKey: false })
  assert.deepEqual(keyInit('Ctrl+Shift+k'), { key: 'k', ctrlKey: true, altKey: false, shiftKey: true })
  assert.equal(keyInit('Shift+ArrowRight').shiftKey, true)
})

test('pickNext chooses the control straight ahead', () => {
  const row = [
    { left: 0, top: 0, right: 10, bottom: 10 },
    { left: 20, top: 0, right: 30, bottom: 10 },
    { left: 40, top: 0, right: 50, bottom: 10 },
  ]
  assert.equal(pickNext(row[0], row, 'right'), 1)
  assert.equal(pickNext(row[1], row, 'left'), 0)
  assert.equal(pickNext(row[2], row, 'right'), -1)
})

test('pickNext prefers the one directly below over a closer diagonal one', () => {
  const from = { left: 0, top: 0, right: 10, bottom: 10 }
  const cands = [
    from,
    { left: 30, top: 20, right: 40, bottom: 30 }, // diagonal, far to the side
    { left: 0, top: 22, right: 10, bottom: 32 }, // straight below
  ]
  assert.equal(pickNext(from, cands, 'down'), 2)
})

test('controlFor classifies focused elements', () => {
  assert.equal(controlFor('INPUT', 'checkbox'), 'toggle')
  assert.equal(controlFor('INPUT', 'radio'), 'toggle')
  assert.equal(controlFor('INPUT', 'range'), 'range')
  assert.equal(controlFor('INPUT', 'text'), 'text')
  assert.equal(controlFor('INPUT', ''), 'text')
  assert.equal(controlFor('TEXTAREA', ''), 'text')
  assert.equal(controlFor('DIV', '', true), 'text')
  assert.equal(controlFor('SELECT', ''), 'select')
  assert.equal(controlFor('BUTTON', 'button'), 'other')
  assert.equal(controlFor('', ''), 'none')
})

test('onControl: A toggles checkboxes and radios and opens selects', () => {
  assert.equal(onControl('toggle', 'A'), 'activate')
  assert.equal(onControl('select', 'A'), 'activate')
  assert.equal(onControl('other', 'A'), 'activate')
  assert.equal(onControl('text', 'A'), 'none')
  assert.equal(onControl('range', 'A'), 'none')
  assert.equal(onControl('none', 'A'), 'none')
})

test('onControl: the pad can always move away from a control', () => {
  for (const c of ['text', 'select', 'toggle', 'other', 'range', 'none'] as const) {
    assert.equal(onControl(c, 'up'), 'move')
    assert.equal(onControl(c, 'down'), 'move')
  }
  assert.equal(onControl('text', 'left'), 'move')
  assert.equal(onControl('text', 'right'), 'move')
  assert.equal(onControl('select', 'right'), 'move')
  assert.equal(onControl('toggle', 'left'), 'move')
})

test('onControl: left and right adjust a slider instead of moving', () => {
  assert.equal(onControl('range', 'left'), 'adjust')
  assert.equal(onControl('range', 'right'), 'adjust')
  assert.equal(onControl('range', 'B'), 'none')
})
