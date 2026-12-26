// Koma's watch-together relay: passes small messages between the people in a room.
// Messages are encrypted by the app with the room code, which never reaches this server.
const MAX_PEOPLE = 8
const MAX_MESSAGE = 2048
const MAX_PER_SECOND = 20

export default {
  fetch(request, env) {
    const room = new URL(request.url).pathname.match(/^\/room\/([0-9a-f]{64})$/)
    if (!room) return new Response('Koma relay', { status: 404 })
    if (request.headers.get('Upgrade') !== 'websocket') return new Response('Expected a WebSocket', { status: 426 })
    return env.ROOMS.get(env.ROOMS.idFromName(room[1])).fetch(request)
  },
}

export class Room {
  constructor(ctx) {
    this.ctx = ctx
    this.rate = new WeakMap()
  }

  fetch() {
    if (this.ctx.getWebSockets().length >= MAX_PEOPLE) return new Response('Room is full', { status: 429 })
    const [client, server] = Object.values(new WebSocketPair())
    this.ctx.acceptWebSocket(server)
    this.count()
    return new Response(null, { status: 101, webSocket: client })
  }

  count(leaving) {
    const here = this.ctx.getWebSockets().filter((s) => s !== leaving)
    for (const s of here) this.send(s, JSON.stringify({ peers: here.length }))
  }

  send(socket, message) {
    try { socket.send(message) } catch { /* already gone */ }
  }

  webSocketMessage(socket, message) {
    if (typeof message !== 'string' || message.length > MAX_MESSAGE) return socket.close(1009, 'too big')
    const now = Math.floor(Date.now() / 1000)
    const r = this.rate.get(socket)
    const n = r && r.second === now ? r.n + 1 : 1
    this.rate.set(socket, { second: now, n })
    if (n > MAX_PER_SECOND) return
    for (const other of this.ctx.getWebSockets()) if (other !== socket) this.send(other, message)
  }

  webSocketClose(socket) {
    this.count(socket)
  }

  webSocketError(socket) {
    this.count(socket)
  }
}
