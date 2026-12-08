import { mount } from 'svelte'
import './app.css'
import App from './App.svelte'
import Pip from './lib/Pip.svelte'
import { getCurrentWindow } from '@tauri-apps/api/window'

document.addEventListener('visibilitychange', () => document.documentElement.classList.toggle('away', document.hidden))

const app = mount(getCurrentWindow().label === 'pip' ? Pip : App, {
  target: document.getElementById('app')!,
})

export default app
