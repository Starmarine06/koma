// Moves a saved position from the old keys of a downloaded episode to its shared key. Free of imports so it can be tested.

export interface ResumeStore {
  get(key: string): Promise<number>
  set(key: string, position: number): Promise<void>
  clear(key: string): Promise<void>
}

/**
 * Returns the position for `key`. When `key` has nothing, the first old key with a position is moved over,
 * and the old key is cleared so it can't be moved again. A failing store reads as "nothing saved".
 */
export async function migrateResume(store: ResumeStore, key: string, legacy: string[]): Promise<number> {
  const current = await store.get(key).catch(() => 0)
  if (current > 0) return current
  for (const old of legacy) {
    if (old === key) continue
    const position = await store.get(old).catch(() => 0)
    if (position > 0) {
      await store.set(key, position).catch(() => {})
      await store.clear(old).catch(() => {})
      return position
    }
  }
  return 0
}
