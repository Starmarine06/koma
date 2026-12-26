import * as api from './api'
import { player } from './playerstate.svelte'
import { reader } from './readerstate.svelte'
import { keysOf } from './keys.svelte'
import { commandFor, inputsOf, fireList, keyInit, pickNext, controlFor, onControl, type Scope, type Input, type Dir, type Control } from './gamepadmap'

/** Controller support. On by default; Settings > Shortcuts turns it off. */
export const gamepad = $state({ on: localStorage.getItem('koma.gamepad') !== '0', pads: 0 })

let raf = 0
let prev = new Set<Input>()
const timers = new Map<Input, number>()

/** Full-screen modes. Their own elements are aria-modal too, so they are not treated as dialogs. */
function scope(): Scope {
  if (reader.open) return 'reader'
  if (player.open && !player.pip) return 'player'
  return 'app'
}

function connectedPads(): Gamepad[] {
  if (typeof navigator === 'undefined' || !navigator.getGamepads) return []
  return Array.from(navigator.getGamepads()).filter((p): p is Gamepad => !!p && p.connected)
}

/** Same selector idea as the Tab order: links, buttons, fields, anything focusable on purpose. */
const FOCUSABLE = 'a[href],button,input:not([type="hidden"]),select,textarea,[tabindex]:not([tabindex="-1"])'
const DIALOG = '[aria-modal="true"], .menu[role="menu"]'

/** The dialog or menu on top, if one is open. The player and reader are not counted. */
function topDialog(): HTMLElement | null {
  const found = Array.from(document.querySelectorAll<HTMLElement>(DIALOG))
    .filter((el) => el.getAttribute('aria-label') !== 'Player' && !el.classList.contains('reader') && el.getClientRects().length > 0)
  return found.length ? found[found.length - 1] : null
}

function targets(root: ParentNode): HTMLElement[] {
  return Array.from(root.querySelectorAll<HTMLElement>(FOCUSABLE))
    .filter((el) => !el.matches(':disabled') && !el.closest('[inert]') && el.getClientRects().length > 0)
}

function controlOf(el: Element | null): Control {
  if (!(el instanceof HTMLElement)) return 'none'
  return controlFor(el.tagName, (el as HTMLInputElement).type ?? '', el.isContentEditable)
}

function moveFocus(dir: Dir, root: ParentNode) {
  const els = targets(root)
  if (!els.length) return
  const cur = document.activeElement as HTMLElement | null
  const i = cur ? els.indexOf(cur) : -1
  if (i < 0) { els[0].focus(); return }
  const boxes = els.map((el) => el.getBoundingClientRect())
  const next = pickNext(boxes[i], boxes, dir)
  if (next >= 0) {
    els[next].focus()
    els[next].scrollIntoView({ block: 'nearest', inline: 'nearest' })
  }
}

/** Step a slider the way the arrow keys would, and tell Svelte's bindings about it. */
function adjust(el: HTMLInputElement, dir: 1 | -1) {
  try { dir > 0 ? el.stepUp() : el.stepDown() } catch { return }
  el.dispatchEvent(new Event('input', { bubbles: true }))
  el.dispatchEvent(new Event('change', { bubbles: true }))
}

/** Fire a keyboard action the same way a key press would, so the rebindable keys decide what happens. */
function press(id: string) {
  const first = keysOf(id)[0]
  if (!first) return
  window.dispatchEvent(new KeyboardEvent('keydown', { ...keyInit(first), bubbles: true, cancelable: true }))
}

const CLOSE_TEXT = /^(close|cancel|done|not now|no thanks|back|no)$/i

/**
 * B on an open dialog: press its close button if it has one, otherwise send Escape to the
 * focused element inside it. The dialogs stop Escape there, so the player or reader behind is left alone.
 */
function dismiss(dlg: HTMLElement) {
  const btn = Array.from(dlg.querySelectorAll<HTMLElement>('button')).find((b) =>
    CLOSE_TEXT.test((b.textContent ?? '').trim()) || /close/i.test(b.getAttribute('aria-label') ?? ''))
  if (btn) { btn.click(); return }
  const focused = document.activeElement
  const target = focused instanceof HTMLElement && dlg.contains(focused) ? focused : dlg
  target.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }))
}

function run(s: Scope, name: Input, dlg: HTMLElement | null) {
  const cmd = commandFor(s, name)
  if (!cmd) return
  const el = document.activeElement
  if (cmd.kind === 'move') {
    if (onControl(controlOf(el), name) === 'adjust') return adjust(el as HTMLInputElement, name === 'right' ? 1 : -1)
    return moveFocus(cmd.dir, dlg ?? document)
  }
  if (cmd.kind === 'click') {
    const ctl = controlOf(el)
    if (onControl(ctl, 'A') !== 'activate' || !(el instanceof HTMLElement)) return
    // a select opens its list; no click for it, since that would do nothing useful
    if (ctl === 'select') { try { (el as HTMLSelectElement & { showPicker?: () => void }).showPicker?.() } catch { /* needs a real user gesture */ } return }
    el.click()
    return
  }
  if (dlg) { if (cmd.id === 'back') dismiss(dlg); return }
  press(cmd.id)
}

function tick(t: number) {
  const pads = connectedPads()
  gamepad.pads = pads.length
  if (!gamepad.on || !pads.length) {
    raf = 0
    prev = new Set()
    timers.clear()
    return
  }
  const pressed: Input[] = []
  for (const p of pads) pressed.push(...inputsOf(p.buttons.map((b) => b.pressed), p.axes))
  const now = [...new Set(pressed)]
  // An open dialog takes over: app-style moves and A, with B closing it instead of going back.
  const dlg = topDialog()
  const s = dlg ? 'app' : scope()
  for (const name of fireList(s, prev, now, timers, t)) run(s, name, dlg)
  prev = new Set(now)
  raf = requestAnimationFrame(tick)
}

/** Start polling if it is on and a pad is connected. Does nothing otherwise, so idle cost is zero. */
function ensure() {
  if (gamepad.on && !raf && connectedPads().length) raf = requestAnimationFrame(tick)
}

export function setGamepad(on: boolean, save = true) {
  gamepad.on = on
  if (save) {
    localStorage.setItem('koma.gamepad', on ? '1' : '0')
    api.settingSet('gamepad', on ? '1' : '0').catch(() => {})
  }
  if (on) ensure()
  else {
    cancelAnimationFrame(raf)
    raf = 0
    prev = new Set()
    timers.clear()
  }
}

/** Call once from the app shell. */
export function initGamepad() {
  if (typeof window === 'undefined') return
  window.addEventListener('gamepadconnected', () => { gamepad.pads = connectedPads().length; ensure() })
  window.addEventListener('gamepaddisconnected', () => { gamepad.pads = connectedPads().length })
  ensure()
  api.settingGet('gamepad').then((v) => { if (v === '0' || v === '1') setGamepad(v === '1', false) }).catch(() => {})
}
