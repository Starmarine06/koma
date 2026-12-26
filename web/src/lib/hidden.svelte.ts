import * as api from './api'

/** Titles the user tucked away from browsing, Home and Discover. Lives on in Settings > Content. */
export interface HiddenTitle { id: number; kind: api.Kind; title: string }
const LS = 'koma.hidden'
const KEY = 'hidden_titles'
export const hidden = $state<{ items: HiddenTitle[] }>({ items: [] })

function merge(raw: string | null | undefined) {
  if (!raw) return
  try {
    const a = JSON.parse(raw)
    if (!Array.isArray(a)) return
    const seen = new Set(hidden.items.map((h) => h.kind + h.id))
    for (const h of a as HiddenTitle[]) {
      if (!h || !h.id || seen.has(h.kind + h.id)) continue
      seen.add(h.kind + h.id)
      hidden.items.push({ id: h.id, kind: h.kind, title: h.title })
    }
  } catch { /* start fresh */ }
}
merge(localStorage.getItem(LS))
api.settingGet(KEY).then(merge).catch(() => {})

function save() {
  const json = JSON.stringify($state.snapshot(hidden.items))
  localStorage.setItem(LS, json)
  api.settingSet(KEY, json).catch(() => {})
}

export const isHidden = (kind: api.Kind, id: number | null | undefined) => !!id && hidden.items.some((h) => h.id === id && h.kind === kind)

export function hideTitle(t: HiddenTitle) {
  if (isHidden(t.kind, t.id)) return
  hidden.items = [{ id: t.id, kind: t.kind, title: t.title }, ...hidden.items]
  save()
}

export function unhideTitle(kind: api.Kind, id: number) {
  hidden.items = hidden.items.filter((h) => !(h.id === id && h.kind === kind))
  save()
}
