import { img } from './api'
import { monthName, slideList, type Recap, type SlideId, type Item } from './recap'

/** Draws the recap onto canvases: the square-ish summary card and one 9:16 story page per slide. Manga-page look, same as the on-screen version. */

const INK = '#15110f', PAPER = '#f5f0e6'
const DISPLAY = 'Impact, "Arial Black", system-ui, sans-serif'
const BODY = 'system-ui, "Segoe UI", sans-serif'
const fmt = (n: number) => n.toLocaleString()

export interface Art { covers: Map<string, HTMLImageElement | null>; logo: HTMLImageElement | null }

/** Covers come through the app's image protocol, which allows canvas use. A cover that won't load is simply skipped. */
export function loadImage(src: string, ms = 6000): Promise<HTMLImageElement | null> {
  return new Promise((res) => {
    const im = new Image()
    im.crossOrigin = 'anonymous'
    const t = setTimeout(() => res(null), ms)
    im.onload = () => { clearTimeout(t); res(im) }
    im.onerror = () => { clearTimeout(t); res(null) }
    im.src = src
  })
}

export async function preload(r: Recap): Promise<Art> {
  const urls = new Set<string>()
  for (const t of [...r.topShows, ...r.topManga.slice(0, 1)]) if (t.cover) urls.add(t.cover)
  if (r.firstShow?.item.cover) urls.add(r.firstShow.item.cover)
  const covers = new Map<string, HTMLImageElement | null>()
  await Promise.all([...urls].map(async (u) => covers.set(u, await loadImage(img(u)))))
  return { covers, logo: await loadImage('/favicon.svg') }
}

class Painter {
  g: CanvasRenderingContext2D
  spot: string
  spot2: string
  constructor(public c: HTMLCanvasElement, hue: number, tone: number) {
    this.g = c.getContext('2d')!
    const h = [[0, 150], [150, 0], [60, 210]][tone % 3]
    this.spot = `oklch(0.84 0.15 ${(hue + h[0]) % 360})`
    this.spot2 = `oklch(0.8 0.16 ${(hue + h[1]) % 360})`
  }
  fit(text: string, max: number, size: number, weight = '', family = DISPLAY, min = 14) {
    let s = size
    this.g.font = `${weight} ${s}px ${family}`
    while (this.g.measureText(text).width > max && s > min) { s -= 2; this.g.font = `${weight} ${s}px ${family}` }
    return s
  }
  panel(x: number, y: number, w: number, h: number, fill = PAPER, skew = 0, border = 12) {
    const g = this.g
    g.save(); g.beginPath()
    g.moveTo(x + skew, y); g.lineTo(x + w, y); g.lineTo(x + w - skew, y + h); g.lineTo(x, y + h); g.closePath()
    g.fillStyle = fill; g.fill(); g.lineWidth = border; g.strokeStyle = INK; g.lineJoin = 'miter'; g.stroke(); g.restore()
  }
  dots(x: number, y: number, w: number, h: number, step = 18, r = 4, fade: 'right' | 'bottom' | 'none' = 'right') {
    const g = this.g
    g.save(); g.beginPath(); g.rect(x, y, w, h); g.clip(); g.fillStyle = INK
    for (let yy = y, row = 0; yy < y + h; yy += step, row++) {
      for (let xx = x + (row % 2 ? step / 2 : 0); xx < x + w; xx += step) {
        const t = fade === 'right' ? (xx - x) / w : fade === 'bottom' ? (yy - y) / h : 0.5
        g.beginPath(); g.arc(xx, yy, r * (fade === 'none' ? 1 : 0.1 + t * 0.9), 0, Math.PI * 2); g.fill()
      }
    }
    g.restore()
  }
  burst(cx: number, cy: number, x: number, y: number, w: number, h: number, rays = 72) {
    const g = this.g
    g.save(); g.beginPath(); g.rect(x, y, w, h); g.clip(); g.fillStyle = INK
    for (let i = 0; i < rays; i++) {
      const a = (i / rays) * Math.PI * 2, d = (Math.PI / rays) * 0.55
      g.beginPath(); g.moveTo(cx + Math.cos(a - d) * 1500, cy + Math.sin(a - d) * 1500); g.lineTo(cx + Math.cos(a + d) * 1500, cy + Math.sin(a + d) * 1500)
      g.lineTo(cx + Math.cos(a) * 250, cy + Math.sin(a) * 250); g.closePath(); g.fill()
    }
    g.restore()
  }
  text(t: string, x: number, y: number, size: number, color = INK, weight = '', family = DISPLAY, align: CanvasTextAlign = 'left') {
    this.g.font = `${weight} ${size}px ${family}`; this.g.fillStyle = color; this.g.textAlign = align; this.g.fillText(t, x, y)
  }
  outlined(t: string, x: number, y: number, size: number, fill: string, align: CanvasTextAlign = 'left', shadow = true) {
    const g = this.g
    g.font = `${size}px ${DISPLAY}`; g.textAlign = align; g.lineJoin = 'round'
    if (shadow) { g.lineWidth = size * 0.16; g.strokeStyle = INK; g.strokeText(t, x + size * 0.05, y + size * 0.05); g.fillStyle = INK; g.fillText(t, x + size * 0.05, y + size * 0.05) }
    g.lineWidth = size * 0.16; g.strokeStyle = INK; g.strokeText(t, x, y); g.fillStyle = fill; g.fillText(t, x, y)
  }
  /** Splits text into at most two balanced lines when one line would be too small. */
  lines(text: string, max: number, size: number): { lines: string[]; size: number } {
    const one = this.fit(text, max, size)
    if (one >= size * 0.55 || !text.includes(' ')) return { lines: [text], size: one }
    const words = text.split(' ')
    let bestAt = 1, bestGap = Infinity
    for (let i = 1; i < words.length; i++) {
      const a = this.g.measureText(words.slice(0, i).join(' ')).width, b = this.g.measureText(words.slice(i).join(' ')).width
      if (Math.abs(a - b) < bestGap) { bestGap = Math.abs(a - b); bestAt = i }
    }
    const l = [words.slice(0, bestAt).join(' '), words.slice(bestAt).join(' ')]
    const s = Math.min(this.fit(l[0], max, size), this.fit(l[1], max, size))
    return { lines: l, size: s }
  }
  wrap(text: string, x: number, y: number, max: number, size: number, lh: number, weight = '700', family = BODY, maxLines = 3, align: CanvasTextAlign = 'left') {
    const g = this.g
    g.font = `${weight} ${size}px ${family}`
    const out: string[] = []
    let line = ''
    for (const w of text.split(' ')) {
      if (g.measureText(line + w).width > max && line) { out.push(line.trim()); line = '' }
      line += w + ' '
    }
    out.push(line.trim())
    const shown = out.slice(0, maxLines)
    if (out.length > maxLines) shown[maxLines - 1] = shown[maxLines - 1].replace(/\s*\S*$/, '…')
    shown.forEach((l, i) => this.text(l, x, y + i * lh, size, INK, weight, family, align))
    return y + shown.length * lh
  }
  /** Draws a cover cropped to fill the box, or a plain block when there is none. */
  cover(im: HTMLImageElement | null | undefined, x: number, y: number, w: number, h: number, label = '') {
    const g = this.g
    g.save(); g.beginPath(); g.rect(x, y, w, h); g.clip()
    if (im) {
      const s = Math.max(w / im.width, h / im.height)
      g.drawImage(im, x + (w - im.width * s) / 2, y + (h - im.height * s) / 2, im.width * s, im.height * s)
    } else {
      g.fillStyle = this.spot2; g.fillRect(x, y, w, h)
      this.text((label[0] ?? '?').toUpperCase(), x + w / 2, y + h / 2 + h * 0.18, h * 0.5, INK, '', DISPLAY, 'center')
    }
    g.restore()
    g.lineWidth = 8; g.strokeStyle = INK; g.strokeRect(x, y, w, h)
  }
  caption(x: number, y: number, t: string, fill = PAPER, size = 54) {
    this.g.font = `${size}px ${DISPLAY}`
    const w = this.g.measureText(t).width + 56
    this.g.fillStyle = fill; this.g.fillRect(x, y, w, size + 42)
    this.g.lineWidth = 9; this.g.strokeStyle = INK; this.g.strokeRect(x, y, w, size + 42)
    this.text(t, x + 28, y + size + 8, size)
    return w
  }
  hatch(x: number, y: number, w: number, h: number, fill = PAPER) {
    const g = this.g
    g.save(); g.fillStyle = fill; g.fillRect(x, y, w, h); g.beginPath(); g.rect(x, y, w, h); g.clip()
    g.strokeStyle = INK; g.lineWidth = 3
    for (let i = -h; i < w; i += 14) { g.beginPath(); g.moveTo(x + i, y + h); g.lineTo(x + i + h, y); g.stroke() }
    g.restore(); g.lineWidth = 8; g.strokeStyle = INK; g.strokeRect(x, y, w, h)
  }
}

const W = 1080, H = 1920, M = 90

function newPage(r: Recap, hue: number, tone: number, n: number, total: number) {
  const c = document.createElement('canvas'); c.width = W; c.height = H
  const p = new Painter(c, hue, tone)
  p.g.fillStyle = '#0e1517'; p.g.fillRect(0, 0, W, H)
  // spot-colour shadow, then the page
  p.g.fillStyle = p.spot; p.g.fillRect(58, 58, W - 70, H - 70)
  p.g.fillStyle = PAPER; p.g.fillRect(36, 36, W - 72, H - 72)
  p.g.lineWidth = 16; p.g.strokeStyle = INK; p.g.strokeRect(44, 44, W - 88, H - 88)
  p.text(`KOMA RECAP ${r.year}`, M, H - 100, 34, INK, '', DISPLAY)
  p.text(`${n}/${total}`, W - M, H - 100, 34, INK, '', DISPLAY, 'right')
  return p
}

const PX = M, PW = W - 2 * M

function burstNumber(p: Painter, o: { kicker?: string; big: string; label: string; sfx?: string; caption?: string; fill?: string }) {
  const y = 250, h = 1230
  p.panel(PX, y, PW, h)
  p.burst(W / 2, y + h / 2, PX + 6, y + 6, PW - 12, h - 12, 80)
  p.g.save(); p.g.beginPath(); p.g.ellipse(W / 2, y + h / 2, 400, 330, -0.05, 0, Math.PI * 2); p.g.fillStyle = PAPER; p.g.fill(); p.g.lineWidth = 12; p.g.strokeStyle = INK; p.g.stroke(); p.g.restore()
  const cy = y + h / 2
  const s = p.fit(o.big, 640, 400)
  const base = cy + s * 0.2
  if (o.kicker) p.text(o.kicker, W / 2, base - s * 0.8 - 36, 52, INK, '', DISPLAY, 'center')
  p.outlined(o.big, W / 2, base, s, o.fill ?? p.spot, 'center')
  const lab = o.label.toUpperCase(), ls = p.fit(lab, 600, 62)
  p.text(lab, W / 2, base + s * 0.17 + 66, ls, INK, '', DISPLAY, 'center')
  if (o.sfx) { p.g.save(); p.g.translate(W - M - 150, y + 130); p.g.rotate(0.18); p.outlined(o.sfx, 0, 0, 130, p.spot2, 'center'); p.g.restore() }
  if (o.caption) p.caption(PX, 1560, o.caption, PAPER, 50)
}

function nameBlock(p: Painter, o: { caption: string; name: string; h?: number; y?: number }) {
  const y = o.y ?? 250 + 130, h = o.h ?? 760
  p.caption(PX, 250, o.caption, p.spot, 54)
  p.panel(PX, y, PW, h, p.spot)
  p.dots(PX + 6, y + 6, PW - 12, h - 12, 20, 5, 'right')
  const { lines, size } = p.lines(o.name.toUpperCase(), PW - 120, 170)
  const total = lines.length * size * 1.0
  lines.forEach((l, i) => p.outlined(l, W / 2, y + h / 2 - total / 2 + size * (i + 0.82), size, PAPER, 'center'))
  return y + h
}

function coverPage(p: Painter, o: { tag: string; cover: HTMLImageElement | null | undefined; label: string; bubble: string; meta: string }) {
  const y = 250, h = 1030
  p.panel(PX, y, PW, h, p.spot)
  p.dots(PX + 6, y + 6, PW - 12, h - 12, 20, 5, 'right')
  const cw = 560, ch = 840, cx = W / 2 - cw / 2 + 30, cy = y + 100
  p.g.save(); p.g.translate(W / 2, y + h / 2 + 10); p.g.rotate(-0.05); p.g.translate(-W / 2, -(y + h / 2 + 10))
  p.g.fillStyle = INK; p.g.fillRect(cx + 22, cy + 22, cw, ch)
  p.cover(o.cover, cx, cy, cw, ch, o.label)
  p.g.restore()
  p.g.save(); p.g.translate(PX + 40, y + 70); p.g.rotate(-0.07)
  p.g.font = `100px ${DISPLAY}`; const tw = p.g.measureText(o.tag).width + 60
  p.g.fillStyle = PAPER; p.g.fillRect(0, -90, tw, 124); p.g.lineWidth = 9; p.g.strokeStyle = INK; p.g.strokeRect(0, -90, tw, 124)
  p.text(o.tag, 30, 4, 100); p.g.restore()
  const by = y + h + 40, bh = 1640 - by
  p.panel(PX, by, PW, bh)
  p.g.fillStyle = '#fff'; p.g.beginPath(); p.g.roundRect(PX + 36, by + 34, PW - 72, bh - 150, 56); p.g.fill(); p.g.lineWidth = 9; p.g.strokeStyle = INK; p.g.stroke()
  p.g.beginPath(); p.g.moveTo(PX + 140, by + bh - 116); p.g.lineTo(PX + 100, by + bh - 70); p.g.lineTo(PX + 220, by + bh - 116); p.g.closePath(); p.g.fillStyle = '#fff'; p.g.fill(); p.g.stroke()
  p.g.fillStyle = '#fff'; p.g.fillRect(PX + 112, by + bh - 124, 100, 14)
  p.wrap(o.bubble, PX + 76, by + 112, PW - 150, 62, 70, '800', BODY, 2)
  p.text(o.meta, PX + 40, by + bh - 28, 38, INK, '600', BODY)
}

function bars(p: Painter, o: { values: number[]; labels: string[]; peak: number; y: number; h: number }) {
  p.panel(PX, o.y, PW, o.h)
  const n = o.values.length, gap = n > 12 ? 8 : 14, bw = (PW - 80 - gap * (n - 1)) / n
  const max = Math.max(1, ...o.values), top = o.y + 50, base = o.y + o.h - 90
  o.values.forEach((v, i) => {
    const bh = Math.max(10, (v / max) * (base - top)), x = PX + 40 + i * (bw + gap)
    if (i === o.peak) { p.g.fillStyle = p.spot; p.g.fillRect(x, base - bh, bw, bh); p.g.lineWidth = 8; p.g.strokeStyle = INK; p.g.strokeRect(x, base - bh, bw, bh) } else p.hatch(x, base - bh, bw, bh)
    if (o.labels[i]) p.text(o.labels[i], x + bw / 2, base + 56, 38, INK, '', DISPLAY, 'center')
  })
}

function drawSlide(p: Painter, id: SlideId, r: Recap, art: Art, hue: number) {
  const cov = (it?: Item | null) => (it?.cover ? art.covers.get(it.cover) ?? null : null)
  switch (id) {
    case 'intro': {
      burstNumber(p, { kicker: `CHAPTER ${r.year}`, big: String(r.year), label: `IN ANIME${r.chapters ? ' & MANGA' : ''}`, caption: 'Let’s see what you were up to.' })
      if (art.logo) { p.g.drawImage(art.logo, W - M - 190, 250 + 1230 - 190, 150, 150) }
      break
    }
    case 'hours': burstNumber(p, { big: fmt(Math.round(r.hours)), label: 'hours watching', sfx: 'DON!', caption: `That’s ${fmt(r.episodes)} episodes.` }); break
    case 'fun': burstNumber(p, { big: fmt(r.films), label: 'feature films back to back', sfx: 'ZUUN!', caption: 'Roughly 110 minutes each.' }); break
    case 'streak': burstNumber(p, { big: String(r.streak), label: 'days in a row', sfx: 'GOGOGO', caption: 'Your longest streak this year.' }); break
    case 'day': burstNumber(p, { kicker: 'YOUR BIGGEST DAY', big: r.busiestDay!.date, label: `${r.busiestDay!.episodes} episodes in one day`, sfx: 'BAAN!', caption: r.favouriteWeekday ? `You’re a ${r.favouriteWeekday} person.` : undefined }); break
    case 'manga': {
      const m = r.topManga[0]
      if (m && cov(m)) coverPage(p, { tag: `${fmt(r.chapters)} CH`, cover: cov(m), label: m.title, bubble: m.title, meta: `${fmt(r.chapters)} chapters read this year.` })
      else burstNumber(p, { big: fmt(r.chapters), label: 'chapters read', caption: m ? `Most read: ${m.title}` : undefined })
      break
    }
    case 'top': {
      const t = r.topShows[0]
      coverPage(p, { tag: 'No. 1', cover: cov(t), label: t.title, bubble: t.title, meta: `${fmt(t.units)} episodes. About ${fmt(Math.round(t.minutes / 60))} hours.` })
      break
    }
    case 'first': {
      const f = r.firstShow!
      coverPage(p, { tag: 'First up', cover: cov(f.item), label: f.item.title, bubble: f.item.title, meta: `Where your year began: ${f.date}.` })
      break
    }
    case 'list': {
      p.caption(PX, 250, 'Your top five', p.spot, 54)
      r.topShows.slice(0, 5).forEach((t, i) => {
        const y = 400 + i * 248
        p.panel(PX, y, PW, 224, PAPER, 28)
        p.cover(cov(t), PX + 40, y + 12, 134, 200, t.title)
        p.g.fillStyle = i === 0 ? p.spot : INK; p.g.fillRect(PX + 40, y + 12, 52, 56)
        p.text(String(i + 1), PX + 66, y + 58, 44, i === 0 ? INK : PAPER, '', DISPLAY, 'center')
        const fs = p.fit(t.title, PW - 520, 56, '800', BODY, 30)
        p.wrap(t.title, PX + 210, y + 96, PW - 470, fs, fs * 1.15, '800', BODY, 2)
        p.text(`${fmt(Math.round(t.minutes / 60))}H`, PX + PW - 50, y + 130, 78, INK, '', DISPLAY, 'right')
      })
      break
    }
    case 'genres': {
      const end = nameBlock(p, { caption: 'What you reach for', name: r.genres[0].name, y: 380, h: 520 })
      r.genres.forEach((g, i) => {
        const y = end + 50 + i * 100
        p.text(g.name, PX, y + 52, p.fit(g.name, 300, 50, '800', BODY, 28), INK, '800', BODY)
        p.panel(PX + 330, y + 8, PW - 330 - 150, 60, PAPER, 0, 8)
        p.hatch(PX + 334, y + 12, Math.max(20, (PW - 330 - 158) * (g.share / r.genres[0].share)), 52, INK)
        p.text(`${Math.round(g.share * 100)}%`, PX + PW, y + 56, 56, INK, '', DISPLAY, 'right')
      })
      break
    }
    case 'aura': {
      const y = 380, h = 1060
      p.caption(PX, 250, `Your ${r.year} aura`, p.spot, 54)
      p.panel(PX, y, PW, h, '#10181a')
      p.g.save(); p.g.beginPath(); p.g.rect(PX + 6, y + 6, PW - 12, h - 12); p.g.clip()
      p.g.filter = 'blur(110px)'
      r.aura.forEach((a, i) => {
        p.g.fillStyle = `oklch(0.74 0.2 ${a.hue})`
        const cx = [PX + 250, PX + 700, W / 2][i % 3], cy = [y + 330, y + 380, y + 820][i % 3]
        p.g.beginPath(); p.g.arc(cx, cy, 320 - i * 40, 0, Math.PI * 2); p.g.fill()
      })
      p.g.filter = 'none'; p.g.restore()
      p.dots(PX + 6, y + 6, PW - 12, h - 12, 18, 3.4, 'bottom')
      p.panel(PX, y, PW, h, 'rgba(0,0,0,0)')
      r.aura.forEach((a, i) => { p.caption(PX + 40, y + h - 150 - i * 130, a.genre, PAPER, 60) })
      p.caption(PX, 1500, 'Made from your top genres.', PAPER, 46)
      break
    }
    case 'months': {
      p.caption(PX, 250, 'Your busiest month', p.spot, 54)
      p.panel(PX, 400, PW, 280, PAPER)
      const mn = monthName(r.busiestMonth!).toUpperCase(), s = p.fit(mn, PW - 100, 200)
      p.outlined(mn, W / 2, 400 + 140 + s * 0.34, s, PAPER, 'center')
      bars(p, { values: r.months, labels: r.months.map((_, i) => monthName(i)[0]), peak: r.busiestMonth!, y: 720, h: 780 })
      break
    }
    case 'clock': {
      const c = r.clock!
      p.caption(PX, 250, 'When you watch', p.spot, 54)
      p.panel(PX, 400, PW, 320, PAPER)
      p.outlined(c.label, W / 2, 400 + 150, 170, p.spot, 'center')
      p.text(c.name.toUpperCase(), W / 2, 400 + 270, 78, INK, '', DISPLAY, 'center')
      bars(p, { values: c.hours, labels: c.hours.map((_, i) => (i % 6 === 0 ? String(i) : '')), peak: c.hour, y: 760, h: 740 })
      break
    }
    case 'studio': {
      nameBlock(p, { caption: 'The studio you kept coming back to', name: r.studios[0].name })
      p.caption(PX, 1500, `${Math.round(r.studios[0].share * 100)}% of your watch time.`, PAPER, 50)
      break
    }
    case 'persona': {
      const end = nameBlock(p, { caption: 'Character profile', name: r.persona.name, y: 380, h: 520 })
      p.panel(PX, end + 30, PW, 250)
      p.g.fillStyle = '#fff'; p.g.beginPath(); p.g.roundRect(PX + 30, end + 56, PW - 60, 196, 48); p.g.fill(); p.g.lineWidth = 9; p.g.strokeStyle = INK; p.g.stroke()
      p.wrap(r.persona.line, PX + 70, end + 130, PW - 140, 54, 64, '800', BODY, 2)
      const stats: [string, string][] = [['Hours', fmt(Math.round(r.hours))], ['Shows', fmt(r.titles)], ['Finished', fmt(r.completed)], [r.avgScore ? 'Avg score' : 'Episodes', r.avgScore ? `${r.avgScore}/10` : fmt(r.episodes)]]
      stats.forEach(([k, v], i) => {
        const x = PX + (i % 2) * (PW / 2 + 10), y = end + 330 + Math.floor(i / 2) * 150, w = PW / 2 - 10
        p.panel(x, y, w, 130)
        p.text(k.toUpperCase(), x + 24, y + 44, 30, INK, '800', BODY)
        p.text(v, x + 24, y + 108, 68)
      })
      break
    }
    case 'share': {
      burstNumber(p, { big: 'TO BE', label: 'continued…', caption: 'Made with Koma.' })
      if (art.logo) p.g.drawImage(art.logo, W - M - 190, 250 + 1230 - 190, 150, 150)
      break
    }
  }
  void hue
}

/** One 1080x1920 page per slide, in the order of the on-screen recap. */
export function renderStories(r: Recap, art: Art, hue: number): { name: string; canvas: HTMLCanvasElement }[] {
  const list = slideList(r)
  return list.map((s, i) => {
    const p = newPage(r, hue, s.tone, i + 1, list.length)
    drawSlide(p, s.id, r, art, hue)
    return { name: `${String(i + 1).padStart(2, '0')}-${s.id}.png`, canvas: p.c }
  })
}

/** The single share card (1080x1350): hours, top five with covers, top genre and who you are. */
export function renderSummary(r: Recap, art: Art, hue: number): HTMLCanvasElement {
  const Wd = 1080, Ht = 1350, B = 10, Mg = 36
  const c = document.createElement('canvas'); c.width = Wd; c.height = Ht
  const p = new Painter(c, hue, 0)
  const g = p.g
  g.fillStyle = PAPER; g.fillRect(0, 0, Wd, Ht)

  p.panel(Mg, Mg, Wd - 2 * Mg, 470, PAPER, 0, B)
  p.burst(Wd / 2, Mg + 250, Mg + B / 2, Mg + B / 2, Wd - 2 * Mg - B, 470 - B, 64)
  g.save(); g.beginPath(); g.ellipse(Wd / 2, Mg + 250, 360, 190, 0, 0, Math.PI * 2); g.fillStyle = PAPER; g.fill(); g.restore()
  const hrs = fmt(Math.round(r.hours)), s1 = p.fit(hrs, 520, 270)
  p.outlined(hrs, Wd / 2, Mg + 330, s1, p.spot, 'center')
  p.text(`HOURS OF ANIME IN ${r.year}`, Wd / 2, Mg + 395, 40, INK, '', DISPLAY, 'center')
  g.save(); g.translate(Wd - Mg - 120, Mg + 90); g.rotate(0.2); p.outlined('DON!', 0, 0, 88, p.spot2, 'center'); g.restore()
  p.caption(Mg + 24, Mg + 24, 'KOMA RECAP', PAPER, 34)

  const y2 = Mg + 470 + 18
  p.panel(Mg, y2, Wd - 2 * Mg, 440, PAPER, 0, B)
  const n5 = Math.min(5, r.topShows.length), gap = 14, tw = Math.floor((Wd - 2 * Mg - 56 - gap * 4) / 5), th = Math.round(tw * 1.5)
  r.topShows.slice(0, 5).forEach((t, i) => {
    const tx = Mg + 28 + i * (tw + gap), ty = y2 + 26
    g.fillStyle = INK; g.fillRect(tx + 8, ty + 8, tw, th)
    p.cover(t.cover ? art.covers.get(t.cover) : null, tx, ty, tw, th, t.title)
    g.fillStyle = i === 0 ? p.spot : INK; g.fillRect(tx, ty, 46, 50)
    p.text(String(i + 1), tx + 23, ty + 40, 40, i === 0 ? INK : PAPER, '', DISPLAY, 'center')
    p.wrap(t.title, tx, ty + th + 36, tw, 22, 25, 'bold', BODY, 2)
    p.text(`${fmt(Math.round(t.minutes / 60))} HRS`, tx, ty + th + 100, 28, INK, '', DISPLAY)
  })
  void n5

  const y3 = y2 + 440 + 18, h3 = Ht - Mg - y3, wL = (Wd - 2 * Mg - 18) * 0.46
  p.panel(Mg, y3, wL, h3, p.spot, 0, B)
  p.text('TOP GENRE', Mg + 28, y3 + 52, 34)
  const gname = (r.genres[0]?.name ?? 'Everything').toUpperCase(), gs = p.fit(gname, wL - 56, 84)
  p.text(gname, Mg + 28, y3 + 150, gs)
  p.text(`${r.genres[0] ? Math.round(r.genres[0].share * 100) : 0}% OF YOUR TIME`, Mg + 28, y3 + 200, 30)
  p.text(`${fmt(r.episodes)} EPISODES${r.chapters ? ` · ${fmt(r.chapters)} CH` : ''}`, Mg + 28, y3 + h3 - 28, 28)
  const xR = Mg + wL + 18, wR = Wd - Mg - xR
  p.panel(xR, y3, wR, h3, PAPER, 0, B)
  p.text('THIS YEAR YOU WERE', xR + 28, y3 + 52, 32)
  const pn = r.persona.name.toUpperCase(), ps = p.fit(pn, wR - 56, 70)
  p.text(pn, xR + 28, y3 + 132, ps)
  p.wrap(r.persona.line, xR + 28, y3 + 190, wR - 56, 30, 38, '500', BODY, 3)
  p.text('TO BE CONTINUED…', Wd - Mg - 24, y3 + h3 - 26, 30, INK, '', DISPLAY, 'right')
  void art; void hue
  return c
}
