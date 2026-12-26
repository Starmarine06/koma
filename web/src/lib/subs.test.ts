// @ts-nocheck
// Run with: node --test src/lib/subs.test.ts
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { parseCues, activeAt, hlsSubSegments, vttTimestampOffset, shiftCues, assCues, toVtt } from './subs.ts'

test('a playlist gives absolute segment addresses and skips tags', () => {
  const pl = '#EXTM3U\r\n#EXT-X-TARGETDURATION:6\n#EXTINF:6.0,\nseg1.vtt\n#EXTINF:6.0,\n/abs/seg2.vtt?x=1\n#EXT-X-ENDLIST\n'
  assert.deepEqual(hlsSubSegments(pl, 'https://cdn.example.com/show/subs/index.m3u8'), [
    'https://cdn.example.com/show/subs/seg1.vtt',
    'https://cdn.example.com/abs/seg2.vtt?x=1',
  ])
})

test('an empty or tag-only playlist has no segments', () => {
  assert.deepEqual(hlsSubSegments('#EXTM3U\n#EXT-X-ENDLIST', 'https://a.test/p.m3u8'), [])
})

test('the X-TIMESTAMP-MAP header shifts cues onto the playlist timeline', () => {
  const vtt = 'WEBVTT\nX-TIMESTAMP-MAP=MPEGTS:900000,LOCAL:00:00:00.000\n\n00:00:01.000 --> 00:00:02.000\nhi\n'
  // 900000 / 90000 = 10 seconds
  assert.equal(vttTimestampOffset(vtt), 10)
  const cues = parseCues(vtt)
  assert.deepEqual(shiftCues(cues, 10)[0], { start: 11, end: 12, html: 'hi' })
})

test('a local timestamp that is not zero is taken off the shift', () => {
  const vtt = 'WEBVTT\nX-TIMESTAMP-MAP=MPEGTS:90000,LOCAL:00:00:02.000\n'
  assert.equal(vttTimestampOffset(vtt), -1)
})

test('without a map there is no shift', () => {
  assert.equal(vttTimestampOffset('WEBVTT\n\n00:00:01.000 --> 00:00:02.000\nhi\n'), 0)
  assert.equal(vttTimestampOffset('WEBVTT\nX-TIMESTAMP-MAP=MPEGTS:abc\n'), 0)
})

test('shifted cues still show at the right moment', () => {
  const cues = shiftCues(parseCues('1\n00:00:01,000 --> 00:00:02,000\nhello\n'), 5)
  assert.equal(activeAt(cues, 6.5).length, 1)
  assert.equal(activeAt(cues, 2).length, 0)
})

test('cues that end before zero after a shift are dropped', () => {
  const cues = shiftCues(parseCues('1\n00:00:01,000 --> 00:00:02,000\nhello\n'), -5)
  assert.equal(cues.length, 0)
})

test('styled subtitles become plain cues and then WebVTT', () => {
  const ass = '[Events]\nDialogue: 0,0:00:01.50,0:00:03.00,Default,,0,0,0,,{\\an8}Hello, there\\Nfriend\nDialogue: 0,0:00:04.00,0:00:05.00,Sign,,0,0,0,,{\\p1}m 0 0 l 10 10\n'
  const cues = assCues(ass)
  assert.deepEqual(cues, [{ start: 1.5, end: 3, html: 'Hello, there<br>friend' }])
  assert.equal(toVtt(cues, 0.5), 'WEBVTT\n\n00:00:02.000 --> 00:00:03.500\nHello, there\nfriend\n')
})
