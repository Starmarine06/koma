// Pure reader logic: resume position, spread pairing and zoom math. Import-free so node:test can load it directly.

export const ZOOM_MIN = 1
export const ZOOM_MAX = 4

/** Key a chapter's last page is stored under. Online and downloaded copies of one chapter share it. */
export function resumeKey(sourceId: string, chapterUrl: string): string {
  return `rd|${sourceId}|${chapterUrl}`
}

/**
 * Page a chapter opens on. A saved page in the middle resumes there. Page 0 and the last page
 * leave nothing to resume (the chapter is done or was never started), so both open at the first page.
 */
export function startPage(saved: number, count: number): number {
  if (!Number.isFinite(saved) || count <= 0) return 0
  const p = Math.floor(saved)
  return p > 0 && p < count - 1 ? p : 0
}

/**
 * Page indexes grouped by what is shown together. Without spreads every page is its own group.
 * With spreads the pairs run [0, 1], [2, 3]... and a lone cover goes first when asked for.
 */
export function spreadGroups(count: number, spread: boolean, coverAlone: boolean): number[][] {
  const out: number[][] = []
  if (count <= 0) return out
  if (!spread) {
    for (let i = 0; i < count; i++) out.push([i])
    return out
  }
  let i = 0
  if (coverAlone) { out.push([0]); i = 1 }
  while (i < count) {
    out.push(i + 1 < count ? [i, i + 1] : [i])
    i += 2
  }
  return out
}

/** First page of the group that shows `page`. */
export function spreadStartOf(groups: number[][], page: number): number {
  const g = groups.find((x) => x.includes(page))
  return g ? g[0] : 0
}

/** First page of the group `dir` steps away from the one showing `page`, or null when that runs past either end. */
export function nextSpreadStart(groups: number[][], page: number, dir: number): number | null {
  const at = groups.findIndex((x) => x.includes(page))
  if (at < 0) return null
  const j = at + dir
  if (j < 0 || j >= groups.length) return null
  return groups[j][0]
}

/** Left-to-right draw order for a group. Right-to-left reading puts the later page on the left. */
export function displayOrder(group: number[], rtl: boolean): number[] {
  return rtl && group.length === 2 ? [group[1], group[0]] : [...group]
}

export function clampZoom(z: number): number {
  if (!Number.isFinite(z)) return ZOOM_MIN
  const c = Math.min(ZOOM_MAX, Math.max(ZOOM_MIN, z))
  return c < 1.02 ? ZOOM_MIN : c
}

export function zoomBy(z: number, factor: number): number {
  return clampZoom(z * factor)
}

/** How far a `box` px wide or tall image can slide at `zoom` before its edge pulls away from the `view` px area. */
export function maxPan(box: number, view: number, zoom: number): number {
  return Math.max(0, (box * zoom - view) / 2)
}

export function clampPan(pan: number, box: number, view: number, zoom: number): number {
  const m = maxPan(box, view, zoom)
  return Math.min(m, Math.max(-m, pan))
}
