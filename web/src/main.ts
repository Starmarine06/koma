import { mount } from 'svelte'
import './app.css'
import App from './App.svelte'
import Pip from './lib/Pip.svelte'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { initMedia } from './lib/media'

document.addEventListener('visibilitychange', () => document.documentElement.classList.toggle('away', document.hidden))

// media addresses are built while components render, so their base has to be known first
const app = initMedia().then(() => mount(getCurrentWindow().label === 'pip' ? Pip : App, {
  target: document.getElementById('app')!,
}))

export default app
