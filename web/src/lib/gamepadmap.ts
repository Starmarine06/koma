// Pure mapping from controller input to Koma commands. No DOM and no stores here,
// so node:test can run it. gamepad.svelte.ts does the polling and the DOM work.

export type Scope = 'app' | 'player' | 'reader'
export type Dir = 'up' | 'down' | 'left' | 'right'

/** Input names in W3C "standard" gamepad order. Index 12 to 15 are the d-pad. */
export const BUTTON_NAMES = [
  'A', 'B', 'X', 'Y', 'LB', 'RB', 'LT', 'RT', 'Back', 'Start', 'L3', 'R3', 'up', 'down', 'left', 'right',
] as const
export type Input = typeof BUTTON_NAMES[number]

/**
 * move: shift focus to the next control in a direction.
 * click: press the focused control.
 * action: run a keyboard action id from keys.svelte.ts (the id is looked up at press time, so rebinds apply).
 */
export type Cmd =
  | { kind: 'move'; dir: Dir }
  | { kind: 'click' }
  | { kind: 'action'; id: string; repeat?: boolean }

const move = (dir: Dir): Cmd => ({ kind: 'move', dir })
const act = (id: string, repeat = false): Cmd => ({ kind: 'action', id, repeat })

const TABLES: Record<Scope, Partial<Record<Input, Cmd>>> = {
  app: {
    up: move('up'), down: move('down'), left: move('left'), right: move('right'),
    A: { kind: 'click' },
    B: act('back'),
  },
  player: {
    A: act('p-toggle'),
    B: act('p-close'),
    left: act('p-seek-back', true),
    right: act('p-seek-fwd', true),
    up: act('p-vol-up', true),
    down: act('p-vol-down', true),
    LB: act('p-skip-back'),
    RB: act('p-skip-fwd'),
    LT: act('p-prev'),
    RT: act('p-next'),
    X: act('p-skip-intro'),
    Y: act('p-fullscreen'),
    Back: act('p-mute'),
    Start: act('p-episodes'),
  },
  reader: {
    A: act('r-next-page'),
    B: act('r-close'),
    left: act('r-left'),
    right: act('r-right'),
    up: act('r-scroll-up', true),
    down: act('r-scroll-down', true),
    LB: act('r-prev-chapter'),
    RB: act('r-next-chapter'),
    Y: act('r-mode'),
  },
}

export function commandFor(scope: Scope, input: Input): Cmd | undefined {
  return TABLES[scope][input]
}

function repeats(cmd: Cmd): boolean {
  return cmd.kind === 'move' || (cmd.kind === 'action' && !!cmd.repeat)
}

/** Button presses and left-stick directions as input names. The stick counts as a d-pad. */
export function inputsOf(pressed: readonly boolean[], axes: readonly number[], deadzone = 0.5): Input[] {
  const out: Input[] = []
  BUTTON_NAMES.forEach((name, i) => { if (pressed[i]) out.push(name) })
  const x = axes[0] ?? 0
  const y = axes[1] ?? 0
  if (Math.abs(x) >= deadzone || Math.abs(y) >= deadzone) {
    if (Math.abs(x) >= Math.abs(y)) out.push(x < 0 ? 'left' : 'right')
    else out.push(y < 0 ? 'up' : 'down')
  }
  return out
}

export const FIRST_DELAY = 400
export const REPEAT_EVERY = 110

/**
 * Which inputs fire this frame. A press fires once; held movement and seek keys
 * repeat after FIRST_DELAY, then every REPEAT_EVERY ms. `timers` is updated in place.
 */
export function fireList(
  scope: Scope,
  prev: ReadonlySet<Input>,
  now: readonly Input[],
  timers: Map<Input, number>,
  t: number,
): Input[] {
  const current = new Set(now)
  for (const name of [...timers.keys()]) if (!current.has(name)) timers.delete(name)
  const fired: Input[] = []
  for (const name of current) {
    const cmd = commandFor(scope, name)
    if (!cmd) continue
    if (!prev.has(name)) {
      fired.push(name)
      if (repeats(cmd)) timers.set(name, t + FIRST_DELAY)
    } else if (repeats(cmd) && t >= (timers.get(name) ?? Infinity)) {
      fired.push(name)
      timers.set(name, t + REPEAT_EVERY)
    }
  }
  return fired
}

/** Turn a keys.svelte.ts combo ("Ctrl+Shift+ArrowLeft", "Space") into KeyboardEvent init values. */
export function keyInit(combo: string): { key: string; ctrlKey: boolean; altKey: boolean; shiftKey: boolean } {
  const parts = combo.split('+')
  const key = parts.pop() ?? ''
  const mods = new Set(parts)
  return {
    key: key === 'Space' ? ' ' : key,
    ctrlKey: mods.has('Ctrl'),
    altKey: mods.has('Alt'),
    shiftKey: mods.has('Shift'),
  }
}

export interface Box { left: number; top: number; right: number; bottom: number }

/**
 * Index of the best candidate to move to from `from`, or -1 if none lies that way.
 * Things straight ahead win over things off to the side. `from` itself is never picked.
 */
export function pickNext(from: Box, cands: readonly Box[], dir: Dir): number {
  const fx = (from.left + from.right) / 2
  const fy = (from.top + from.bottom) / 2
  let best = -1
  let bestScore = Infinity
  cands.forEach((c, i) => {
    const dx = (c.left + c.right) / 2 - fx
    const dy = (c.top + c.bottom) / 2 - fy
    const horizontal = dir === 'left' || dir === 'right'
    const along = dir === 'right' || dir === 'down' ? (horizontal ? dx : dy) : (horizontal ? -dx : -dy)
    const across = Math.abs(horizontal ? dy : dx)
    if (along <= 1) return
    const score = along + across * 2
    if (score < bestScore) { bestScore = score; best = i }
  })
  return best
}

/** What the focused element is, for deciding what A and the d-pad do on it. */
export type Control = 'text' | 'range' | 'select' | 'toggle' | 'other' | 'none'

const TEXT_TYPES = new Set(['', 'text', 'search', 'email', 'url', 'tel', 'password', 'number', 'date', 'time', 'datetime-local', 'month', 'week'])

/** Classify an element by its tag, input type and whether it is editable. */
export function controlFor(tag: string, type: string, editable = false): Control {
  const t = tag.toUpperCase()
  if (!t) return 'none'
  if (editable || t === 'TEXTAREA') return 'text'
  if (t === 'SELECT') return 'select'
  if (t === 'INPUT') {
    const kind = type.toLowerCase()
    if (kind === 'checkbox' || kind === 'radio') return 'toggle'
    if (kind === 'range') return 'range'
    return TEXT_TYPES.has(kind) ? 'text' : 'other'
  }
  return 'other'
}

/**
 * What a pad input does on the focused control. A on a text field does nothing, since there is no
 * keyboard to type with. Left and right change a slider. Every other d-pad or stick direction moves
 * focus away, so the pad can always leave a control.
 */
export function onControl(control: Control, input: Input): 'move' | 'adjust' | 'activate' | 'none' {
  if (input === 'A') {
    if (control === 'none' || control === 'text' || control === 'range') return 'none'
    return 'activate'
  }
  if (control === 'range' && (input === 'left' || input === 'right')) return 'adjust'
  if (input === 'up' || input === 'down' || input === 'left' || input === 'right') return 'move'
  return 'none'
}
