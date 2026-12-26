import { invoke } from '@tauri-apps/api/core'

export interface Profile { id: string; name: string; has_pin: boolean }

export const profiles = $state({ active: 'default', locked: false, list: [] as Profile[] })

export async function loadProfiles() {
  try {
    Object.assign(profiles, await invoke<{ active: string; locked: boolean; list: Profile[] }>('profiles_get'))
  } catch { /* only the one profile */ }
}
loadProfiles()

export const unlockProfile = (pin: string) => invoke('profile_unlock', { pin }).then(loadProfiles)
export const createProfile = (name: string, pin: string) => invoke('profile_create', { name, pin }).then(loadProfiles)
export const updateProfile = (id: string, pin: string, change: { name?: string; newPin?: string }) =>
  invoke('profile_update', { id, pin, ...change }).then(loadProfiles)
export const deleteProfile = (id: string, pin: string) => invoke('profile_delete', { id, pin }).then(loadProfiles)
/** Restarts Koma into the other profile. */
export const switchProfile = (id: string, pin: string) => invoke('profile_switch', { id, pin })
