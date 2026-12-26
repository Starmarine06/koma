// @ts-nocheck
// Run with: node --test src/lib/readerlogic.test.ts
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { resumeKey, startPage, spreadGroups, spreadStartOf, nextSpreadStart, displayOrder, clampZoom, zoomBy, maxPan, clampPan, ZOOM_MAX } from './readerlogic.ts'

test('resume key is reader-specific and per chapter', () => {
  assert.equal(resumeKey('mangadex', '/ch/1'), 'rd|mangadex|/ch/1')
  assert.notEqual(resumeKey('mangadex', '/ch/1'), resumeKey('mangadex', '/ch/2'))
})

test('a saved middle page resumes there', () => {
  assert.equal(startPage(7, 20), 7)
  assert.equal(startPage(7.9, 20), 7)
})

test('page 0, the last page and bad values open at the first page', () => {
  assert.equal(startPage(0, 20), 0)
  assert.equal(startPage(19, 20), 0, 'last page means finished, start over')
  assert.equal(startPage(50, 20), 0, 'saved past the end (chapter got shorter)')
  assert.equal(startPage(NaN, 20), 0)
  assert.equal(startPage(-3, 20), 0)
  assert.equal(startPage(1, 0), 0)
  assert.equal(startPage(1, 1), 0)
})

test('paged without spreads gives one page per group', () => {
  assert.deepEqual(spreadGroups(3, false, false), [[0], [1], [2]])
})

test('spreads pair pages from the start', () => {
  assert.deepEqual(spreadGroups(6, true, false), [[0, 1], [2, 3], [4, 5]])
})

test('spreads with a lone cover shift the pairs', () => {
  assert.deepEqual(spreadGroups(6, true, true), [[0], [1, 2], [3, 4], [5]])
})

test('an odd last page sits alone', () => {
  assert.deepEqual(spreadGroups(5, true, false), [[0, 1], [2, 3], [4]])
  assert.deepEqual(spreadGroups(4, true, true), [[0], [1, 2], [3]])
})

test('empty and single page chapters', () => {
  assert.deepEqual(spreadGroups(0, true, true), [])
  assert.deepEqual(spreadGroups(1, true, false), [[0]])
  assert.deepEqual(spreadGroups(1, true, true), [[0]])
})

test('spreadStartOf finds the group start for any page in it', () => {
  const g = spreadGroups(6, true, false)
  assert.equal(spreadStartOf(g, 0), 0)
  assert.equal(spreadStartOf(g, 3), 2)
  assert.equal(spreadStartOf(g, 5), 4)
  assert.equal(spreadStartOf([], 3), 0)
})

test('nextSpreadStart moves by whole groups and reports the ends', () => {
  const g = spreadGroups(5, true, false) // [0,1] [2,3] [4]
  assert.equal(nextSpreadStart(g, 0, 1), 2)
  assert.equal(nextSpreadStart(g, 3, 1), 4)
  assert.equal(nextSpreadStart(g, 4, 1), null)
  assert.equal(nextSpreadStart(g, 1, -1), null)
  assert.equal(nextSpreadStart(g, 3, -1), 0)
  assert.equal(nextSpreadStart([], 0, 1), null)
})

test('right-to-left swaps only pairs', () => {
  assert.deepEqual(displayOrder([0, 1], true), [1, 0])
  assert.deepEqual(displayOrder([0, 1], false), [0, 1])
  assert.deepEqual(displayOrder([4], true), [4])
  assert.deepEqual(displayOrder([0, 1], true), [1, 0], 'does not mutate the input group')
})

test('zoom stays between 1 and the max and snaps near 1 back to 1', () => {
  assert.equal(clampZoom(0.2), 1)
  assert.equal(clampZoom(99), ZOOM_MAX)
  assert.equal(clampZoom(NaN), 1)
  assert.equal(clampZoom(1.01), 1)
  assert.equal(clampZoom(2.5), 2.5)
  assert.equal(zoomBy(1, 1.25), 1.25)
  assert.equal(zoomBy(1.25, 1 / 1.25), 1)
  assert.equal(zoomBy(1, 0.5), 1)
})

test('pan is limited to the overflow at the current zoom', () => {
  // 400px image in a 500px view: no room at zoom 1, 200px of overflow each way at zoom 2
  assert.equal(maxPan(400, 500, 1), 0)
  assert.equal(maxPan(400, 500, 2), 150)
  assert.equal(clampPan(999, 400, 500, 2), 150)
  assert.equal(clampPan(-999, 400, 500, 2), -150)
  assert.equal(clampPan(40, 400, 500, 2), 40)
  assert.equal(clampPan(40, 400, 500, 1), 0)
})
