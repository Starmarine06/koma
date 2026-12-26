// Watch together: the room code, the message encryption and the rules for keeping players in step.

/** No 0/O or 1/I/L, so a code can be read out loud. */
const ALPHABET = 'ABCDEFGHJKMNPQRSTUVWXYZ23456789'
export const CODE_LENGTH = 10
/** Two players closer together than this are left alone. */
export const DRIFT = 1.5

export function newCode(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(CODE_LENGTH))
  return Array.from(bytes, (b) => ALPHABET[b % ALPHABET.length]).join('')
}

/** A typed or pasted code, tidied. Empty when it can't be one. */
export function cleanCode(text: string): string {
  const c = text.toUpperCase().replace(/[\s-]/g, '')
  return c.length === CODE_LENGTH && [...c].every((x) => ALPHABET.includes(x)) ? c : ''
}

const digest = async (text: string) => new Uint8Array(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(text)))

/** What the relay sees (a hash of the code) and the key it never sees. */
export async function roomKeys(code: string): Promise<{ id: string; key: CryptoKey }> {
  const id = Array.from(await digest(`koma-room:${code}`), (b) => b.toString(16).padStart(2, '0')).join('')
  const key = await crypto.subtle.importKey('raw', await digest(`koma-key:${code}`), 'AES-GCM', false, ['encrypt', 'decrypt'])
  return { id, key }
}

export interface Beat {
  /** "hello" asks the room to say where it is. */
  kind: 'state' | 'hello'
  paused: boolean
  /** Seconds into the video, before anyone's own offset. */
  at: number
  /** Which show and episode, so different episodes are never synced. */
  show: string
  ep: number
}

export async function seal(key: CryptoKey, beat: Beat): Promise<string> {
  const iv = crypto.getRandomValues(new Uint8Array(12))
  const body = new Uint8Array(await crypto.subtle.encrypt({ name: 'AES-GCM', iv }, key, new TextEncoder().encode(JSON.stringify(beat))))
  return btoa(String.fromCharCode(...iv, ...body))
}

/** The message, or null when it isn't from someone with the code. */
export async function unseal(key: CryptoKey, text: string): Promise<Beat | null> {
  try {
    const bytes = Uint8Array.from(atob(text), (c) => c.charCodeAt(0))
    const plain = await crypto.subtle.decrypt({ name: 'AES-GCM', iv: bytes.subarray(0, 12) }, key, bytes.subarray(12))
    const b = JSON.parse(new TextDecoder().decode(plain))
    const ok = (b.kind === 'state' || b.kind === 'hello') && typeof b.paused === 'boolean' && Number.isFinite(b.at) && typeof b.show === 'string' && Number.isFinite(b.ep)
    return ok ? b : null
  } catch {
    return null
  }
}

/** Where the room should be by now: `heard` is when its last message arrived (ms). */
export function expectedAt(room: { paused: boolean; at: number; heard: number }, now: number): number {
  return room.paused ? room.at : room.at + (now - room.heard) / 1000
}

/** Whether what this player is doing is news to the room (rather than the room's own change echoing back). */
export function isNews(room: { paused: boolean; at: number; heard: number } | null, paused: boolean, at: number, now: number): boolean {
  return !room || room.paused !== paused || Math.abs(expectedAt(room, now) - at) > DRIFT
}
