// @ts-nocheck
// Run with: node --test src/lib/playerlogic.test.ts
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { matchLabel, stepVolume, countdownStep, shouldReconnect, showKey, audioLabels, pickAudio, STALL_MS, MAX_STALL_RETRIES, castVideo } from './playerlogic.ts'

test('matchLabel prefers an exact label, then a loose match', () => {
  assert.equal(matchLabel(['Japanese', 'English'], 'english'), 1)
  assert.equal(matchLabel(['[SubsPlease] English', 'Spanish'], 'English'), 0)
  assert.equal(matchLabel(['Eng', 'Spa'], 'English'), 0)
  assert.equal(matchLabel(['Japanese'], 'German'), -1)
  assert.equal(matchLabel(['Japanese'], ''), -1)
  assert.equal(matchLabel(['Japanese'], undefined), -1)
})

test('stepVolume stays in range and avoids float drift', () => {
  assert.equal(stepVolume(0.1, 0.05), 0.15)
  assert.equal(stepVolume(0.98, 0.05), 1)
  assert.equal(stepVolume(0.02, -0.05), 0)
  assert.equal(stepVolume(0.8, 0.05), 0.85)
})

test('countdown counts down and fires once at zero', () => {
  assert.deepEqual(countdownStep(3), { next: 2, fire: false })
  assert.deepEqual(countdownStep(2), { next: 1, fire: false })
  assert.deepEqual(countdownStep(1), { next: null, fire: true })
  assert.deepEqual(countdownStep(null), { next: null, fire: false })
})

test('stall reconnect waits the full timeout and gives up after the retry cap', () => {
  assert.equal(shouldReconnect(STALL_MS - 1, 0, false), false)
  assert.equal(shouldReconnect(STALL_MS, 0, false), true)
  assert.equal(shouldReconnect(STALL_MS, MAX_STALL_RETRIES, false), false)
  assert.equal(shouldReconnect(STALL_MS, 0, true), false)
})

test('show memory is keyed by AniList id, then title', () => {
  assert.equal(showKey(42, 'Frieren'), '42')
  assert.equal(showKey(0, 'Frieren'), 'Frieren')
  assert.equal(showKey(null, 'Frieren'), 'Frieren')
})

test('audio labels prefer a real name, then the language, and number duplicates', () => {
  // the two English tracks are told apart by number, not both shown as "eng"
  assert.deepEqual(audioLabels([{ name: 'audio_1', lang: 'eng' }, { name: 'audio_2', lang: 'eng' }]), ['eng 1', 'eng 2'])
  // a real track name is used as is
  assert.deepEqual(audioLabels([{ name: 'Japanese', lang: 'jpn' }, { name: 'Commentary', lang: 'eng' }]), ['Japanese', 'Commentary'])
  // no name at all falls back to the language, then to a plain position
  assert.deepEqual(audioLabels([{ name: '', lang: 'jpn' }, {}]), ['jpn', 'Track 2'])
  // a single track of a language is not numbered
  assert.deepEqual(audioLabels([{ name: 'audio_1', lang: 'eng' }, { name: 'audio_2', lang: 'jpn' }]), ['eng', 'jpn'])
})

test('a remembered numbered audio track picks that track and no other', () => {
  const labels = ['eng 1', 'eng 2']
  assert.equal(pickAudio(labels, 'eng 2'), 1)
  assert.equal(pickAudio(labels, 'eng 1'), 0)
  // a single English track on the next episode is not the commentary
  assert.equal(pickAudio(['eng', 'jpn'], 'eng 2'), -1)
  // plain language memories still match loosely
  assert.equal(pickAudio(['Japanese', 'English'], 'english'), 1)
  assert.equal(pickAudio(['Japanese'], ''), -1)
})

test('casting reads the source address, never the player proxy', () => {
  const bases = { local: 'http://klocal.localhost/', trans: 'http://ktrans.localhost/', stream: 'http://kstream.localhost/' }
  const up = { url: 'https://cdn.example/a.mp4', headers: [['Referer', 'https://x']] }
  assert.deepEqual(castVideo('http://kstream.localhost/https%3A%2F%2Fcdn?h=1', false, up, bases), { kind: 'remote', path: up.url, headers: up.headers })
  assert.deepEqual(castVideo('http://klocal.localhost/Show%2F1.mp4', false, up, bases), { kind: 'file', path: 'Show/1.mp4', headers: [] })
  assert.deepEqual(castVideo('http://ktrans.localhost/abc/master.m3u8', true, up, bases), { kind: 'converted', path: 'abc/master.m3u8', headers: [] })
})
