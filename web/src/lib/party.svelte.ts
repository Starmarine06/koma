// The watch-together room this app is in. It outlives the player, so changing episode keeps the room.
import { roomKeys, seal, unseal, newCode, cleanCode, type Beat } from './party'

/** The relay's address. Settable for testing or a relay of your own. */
const RELAY = 'wss://koma-relay.high-utility-api.workers.dev'
const relayUrl = () => localStorage.getItem('koma.relay') || RELAY

export const party = $state({
  code: '',
  /** Whether this app made the room: it is the one that keeps everyone in time. */
  host: false,
  peers: 0,
  status: 'off' as 'off' | 'joining' | 'on',
  error: '',
})

export const relayReady = () => !!relayUrl()

let socket: WebSocket | null = null
let key: CryptoKey | null = null
let listener: ((beat: Beat) => void) | null = null
let attempt = 0

/** The player says what to do with what the room sends. */
export function onBeat(f: ((beat: Beat) => void) | null) { listener = f }

export async function send(beat: Beat) {
  const s = socket, k = key
  if (!s || !k || s.readyState !== WebSocket.OPEN) return
  const sealed = await seal(k, beat)
  if (socket === s && s.readyState === WebSocket.OPEN) s.send(sealed)
}

export function leave(why = '') {
  attempt++
  socket?.close()
  socket = null
  key = null
  Object.assign(party, { code: '', host: false, peers: 0, status: 'off', error: why })
}

async function enter(code: string, host: boolean, hello: () => Beat) {
  leave()
  const mine = attempt
  Object.assign(party, { code, host, status: 'joining' })
  const keys = await roomKeys(code)
  if (mine !== attempt) return
  key = keys.key
  let s: WebSocket
  try { s = new WebSocket(`${relayUrl()}/room/${keys.id}`) } catch { leave('The relay address is not valid.'); return }
  socket = s
  s.onopen = () => { party.status = 'on'; if (!host) send(hello()) }
  s.onmessage = async (e) => {
    const text = String(e.data)
    if (text.startsWith('{')) {
      const n = Number(JSON.parse(text).peers)
      if (Number.isFinite(n)) party.peers = n
      return
    }
    const beat = await unseal(keys.key, text)
    if (beat && socket === s) listener?.(beat)
  }
  s.onclose = () => { if (socket === s) leave(party.status === 'on' ? 'Lost the connection to the room.' : "Couldn't reach the room. It may be full.") }
}

export const createRoom = (hello: () => Beat) => enter(newCode(), true, hello)

export async function joinRoom(text: string, hello: () => Beat) {
  const code = cleanCode(text)
  if (!code) { party.error = 'That code is not right. It has 10 letters and numbers.'; return }
  await enter(code, false, hello)
}
