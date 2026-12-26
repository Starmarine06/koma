<script lang="ts">
  import { SUB_LANGS } from './subs'
  import PlayerStyle from './PlayerStyle.svelte'
  import KeysSettings from './KeysSettings.svelte'
  import { gamepad, setGamepad } from './gamepad.svelte'
  import { recoPrefs, showShelf, unmuteGenre } from './recoprefs.svelte'
  import { behavior, setCardClick, setSwipeBack, setReco, cards, saveCards, resetCards, FACTS, type Fact } from './behavior.svelte'
  import { hidden, unhideTitle } from './hidden.svelte'
  import { askConfirm } from './confirm.svelte'
  import { sanitize } from './theme.svelte'
  import * as api from './api'
  import Icon from './Icon.svelte'
  import Label from './Label.svelte'
  import { prefs, presets, save, reset, type Prefs } from './theme.svelte'
  import { session, signIn, signOut } from './session.svelte'
  import { data, refreshSources } from './data.svelte'
  import { toast } from './toast.svelte'
  import { listen } from '@tauri-apps/api/event'
  import { errText } from './util'
  import SourceSettings from './SourceSettings.svelte'
  import ProfileSettings from './ProfileSettings.svelte'
  import { playerPrefs, savePlayerPrefs } from './playerstate.svelte'
  import { backupList, backupExport, backupPreview, backupRestore, backupOpenFolder, backupRestart, applyLocal, bytesText, countsText, updateStatus, openExternal, type BackupFile, type Preview, type UpdateStatus } from './backup'

  type Tab = 'look' | 'player' | 'keys' | 'accounts' | 'sources' | 'content' | 'cards' | 'playback' | 'storage' | 'about'
  const tabs: [Tab, string][] = [
    ['look', 'Appearance'], ['player', 'Player'], ['keys', 'Shortcuts'], ['accounts', 'Accounts'], ['sources', 'Sources'], ['content', 'Content'], ['cards', 'Cards'], ['playback', 'Playback'], ['storage', 'Storage'], ['about', 'About'],
  ]
  let tab = $state<Tab>('look')

  // Settings search: a static index of what each tab holds. Picking a result opens its tab.
  let query = $state('')
  const SEARCH: { tab: Tab; label: string; words: string }[] = [
    { tab: 'look', label: 'Theme', words: 'dark light colour color mode' },
    { tab: 'look', label: 'Accent colour', words: 'accent swatch colour' },
    { tab: 'look', label: 'Layout and sidebar', words: 'sidebar density size compact' },
    { tab: 'player', label: 'Player look', words: 'subtitles colour font style' },
    { tab: 'keys', label: 'Keyboard shortcuts', words: 'keys bind rebind keyboard' },
    { tab: 'keys', label: 'Game controller', words: 'gamepad controller pad joystick' },
    { tab: 'accounts', label: 'AniList account', words: 'sign in login anilist' },
    { tab: 'accounts', label: 'Profiles', words: 'profile pin lock kids family user switch' },
    { tab: 'sources', label: 'Sources and repos', words: 'extensions repo source install' },
    { tab: 'content', label: 'Home recommendations', words: 'recommendations reco shelf home' },
    { tab: 'content', label: 'Hidden shelves', words: 'hide shelf show again' },
    { tab: 'content', label: 'Muted genres', words: 'mute genre unmute recommendations' },
    { tab: 'content', label: 'Hidden titles', words: 'hide unhide browse discover' },
    { tab: 'cards', label: 'Clicking a poster', words: 'click poster open play' },
    { tab: 'cards', label: 'Status tags', words: 'badge airing finished upcoming' },
    { tab: 'cards', label: 'Hover details', words: 'hover delay facts tooltip' },
    { tab: 'cards', label: 'Right-click menu', words: 'list menu copy link' },
    { tab: 'playback', label: 'Open in mpv', words: 'mpv external player path' },
    { tab: 'playback', label: 'Subtitles', words: 'subtitles language sub downloads' },
    { tab: 'playback', label: 'Quality and version', words: 'quality 1080 720 dub sub version' },
    { tab: 'playback', label: 'Skip openings and endings', words: 'skip intro outro opening ending' },
    { tab: 'playback', label: 'Next episode and score', words: 'autoplay next score ask' },
    { tab: 'playback', label: 'Touchpad swipe', words: 'swipe touchpad back forward navigation' },
    { tab: 'storage', label: 'Downloads folder', words: 'download folder storage disk' },
    { tab: 'storage', label: 'App data', words: 'data reset clear storage' },
    { tab: 'storage', label: 'Backup and restore', words: 'backup restore export import save move new pc copy' },
    { tab: 'about', label: 'Update notice', words: 'update version new release notice check' },
    { tab: 'about', label: 'About Koma', words: 'version update info' },
  ]
  const tabName = (id: Tab) => tabs.find(([t]) => t === id)?.[1] ?? ''
  const hits = $derived.by(() => {
    const words = query.trim().toLowerCase().split(/\s+/).filter(Boolean)
    if (!words.length) return []
    return SEARCH.filter((s) => {
      const hay = `${s.label} ${s.words} ${tabName(s.tab)}`.toLowerCase()
      return words.every((w) => hay.includes(w))
    })
  })

  let themePaste = $state(false)
  let themeText = $state('')
  async function copyTheme() {
    try { await navigator.clipboard.writeText(JSON.stringify($state.snapshot(prefs))); toast('Theme copied. Paste it on another PC or send it to a friend.', 'info') } catch { toast('Couldn’t copy.', 'error') }
  }
  function applyTheme() {
    try { Object.assign(prefs, sanitize(JSON.parse(themeText))); save(); themePaste = false; themeText = ''; toast('Theme applied.', 'info') } catch { toast('That isn’t a theme.', 'error') }
  }
  const set = <K extends keyof Prefs>(k: K, v: Prefs[K]) => { prefs[k] = v; save() }

  // ---- backup and restore ----
  let backups = $state<BackupFile[]>([])
  let backupBusy = $state(false)
  let picked = $state<{ file: BackupFile; preview: Preview } | null>(null)
  let updateInfo = $state<UpdateStatus | null>(null)
  let updateOn = $state(true)
  async function loadBackups() {
    try { backups = await backupList() } catch (e) { toast(errText(e), 'error') }
  }
  $effect(() => {
    loadBackups()
    updateStatus().then((s) => (updateInfo = s)).catch(() => {})
    api.settingGet('update_check').then((v) => (updateOn = v !== '0')).catch(() => {})
  })
  async function makeBackup() {
    backupBusy = true
    try {
      const f = await backupExport()
      toast(`Backup saved as ${f.name}`, 'ok', 6000)
      await loadBackups()
    } catch (e) { toast(`Couldn’t make a backup. ${errText(e)}`, 'error', 8000) } finally { backupBusy = false }
  }
  async function pickBackup(file: BackupFile) {
    try { picked = { file, preview: await backupPreview(file.name) } } catch (e) { toast(errText(e), 'error', 8000) }
  }
  async function restoreBackup(mode: 'merge' | 'replace') {
    if (!picked) return
    const replace = mode === 'replace'
    const ok = await askConfirm(
      replace
        ? 'Replace your data with this backup? Koma saves a copy of what you have now first, then restarts.'
        : 'Merge this backup into your data? New things get added and matching items take the backup’s copy. Koma saves a copy of what you have now first, then restarts.',
      replace ? 'Replace' : 'Merge',
    )
    if (!ok) return
    backupBusy = true
    try {
      const out = await backupRestore(picked.file.name, mode)
      applyLocal(out.local, replace)
      toast('Backup restored. Koma is restarting.', 'ok', 6000)
      await backupRestart()
    } catch (e) {
      toast(errText(e), 'error', 9000)
      backupBusy = false
    }
  }
  async function setUpdateCheck(on: boolean) {
    updateOn = on
    await api.settingSet('update_check', on ? '1' : '0').catch(() => toast('Couldn’t save that.', 'error'))
  }

  // ---- sources ----
  let repos = $state<string[]>([])
  let newRepo = $state('')
  let adding = $state(false)
  let listing = $state<api.Listing | null>(null)
  let listingBusy = $state(false)
  let installing = $state<string | null>(null)
  let filter = $state('')
  let configuring = $state<api.Installed | null>(null)

  $effect(() => { api.repoList().then((r) => (repos = r)).catch(() => {}) })

  async function addRepo() {
    const u = newRepo.trim()
    if (!u) return
    adding = true
    try {
      if (/^stremio:\/\//i.test(u) || /manifest\.json(\?|$)/i.test(u)) {
        const row = await api.stremioAdd(u)
        await refreshSources()
        newRepo = ''
        toast(`${row.name} added as a Stremio addon`, 'ok', 6000)
        return
      }
      listing = await api.repoAdd(u)
      repos = await api.repoList()
      newRepo = ''
      toast(`Added. ${listing.entries.length} sources available${listing.skipped ? `, ${listing.skipped} use a format Koma can’t run` : ''}.`, 'ok', 6000)
    } catch (e) { toast(errText(e), 'error', 7000) } finally { adding = false }
  }
  async function openRepo(u: string) {
    listingBusy = true
    try { listing = await api.repoBrowse(u) } catch (e) { toast(errText(e), 'error', 7000) } finally { listingBusy = false }
  }
  async function install(e: api.IndexEntry & { installed: boolean }) {
    installing = e.key
    try {
      if (e.format !== 'mangayomi' && e.format !== 'sora' && !engine?.ready) toast('First Android extension: Koma is fetching what it needs (extension host, Java, Python). This can take a few minutes.', 'info', 9000)
      await api.extInstall(e, listing?.url ?? null)
      await refreshSources()
      if (listing) listing = await api.repoBrowse(listing.url)
      toast(`${e.name} installed`, 'ok')
      api.engineStatus().then((st) => (engine = st)).catch(() => {})
    } catch (err) { toast(`Couldn’t install ${e.name}: ${errText(err)}`, 'error', 8000) } finally { installing = null }
  }
  async function removeRepo(u: string) {
    if (!(await askConfirm('Remove this repo from your list?', 'Remove repo'))) return
    await api.repoRemove(u)
    repos = await api.repoList()
    if (listing?.url === u) listing = null
  }
  async function uninstall(s: api.Installed) {
    if (!(await askConfirm(`Remove ${s.name}? You can install it again from its repo.`))) return
    await api.extRemove(s.id)
    await refreshSources()
    toast(`${s.name} removed`)
  }
  let fKind = $state<'all' | 'anime' | 'manga'>('all')
  let fLang = $state('')
  let fState = $state<'all' | 'new' | 'installed' | 'update'>('all')
  let showNsfw = $state(false)
  let limit = $state(60)
  const have = $derived(new Map(data.sources.map((x) => [x.name, x.version])))
  const stateOf = (e: api.IndexEntry & { installed: boolean }) => (!e.installed ? 'new' : have.get(e.name) && have.get(e.name) !== e.version ? 'update' : 'installed')
  const base = $derived((listing?.entries ?? []).filter((e) => (showNsfw || !e.nsfw) && (fKind === 'all' || e.kind === fKind)))
  const langList = $derived.by(() => {
    const m = new Map<string, number>()
    for (const e of base) m.set(e.lang, (m.get(e.lang) ?? 0) + 1)
    return [...m.entries()].sort((a, b) => b[1] - a[1]).slice(0, 14)
  })
  const matches = $derived(
    base
      .filter((e) => (!fLang || e.lang === fLang) && (fState === 'all' || stateOf(e) === fState))
      .filter((e) => !filter.trim() || (e.name + ' ' + e.lang + ' ' + e.kind).toLowerCase().includes(filter.trim().toLowerCase()))
      .sort((a, b) => a.name.localeCompare(b.name)),
  )
  const shown = $derived(matches.slice(0, limit))
  const updates = $derived((listing?.entries ?? []).filter((e) => stateOf(e) === 'update').length)
  async function installMany(list: (api.IndexEntry & { installed: boolean })[]) {
    for (const e of list) { if (installing === null) await install(e) }
  }

  // ---- Android extension engine ----
  let engine = $state<api.EngineStatus | null>(null)
  let engineBusy = $state(false)
  let engineStep = $state('')
  let langs = $state('en')
  $effect(() => {
    api.engineStatus().then((s) => (engine = s)).catch(() => {})
    api.settingGet('langs').then((v) => v && (langs = v))
    const un = listen<{ step: string; done: number; total: number }>('engine', (e) => {
      const { step, done, total } = e.payload
      engineStep = total ? `${step} ${Math.round((done / total) * 100)}%` : step
    })
    return () => { un.then((f) => f()) }
  })
  async function setupEngine() {
    engineBusy = true
    try { engine = await api.engineSetup(); toast('Extension engine is ready', 'ok') } catch (e) { toast(errText(e), 'error', 9000) } finally { engineBusy = false; engineStep = '' }
  }

  // ---- playback settings kept in the database ----
  let quality = $state('auto')
  let autoSkip = $state(false)
  let autoNext = $state(false)
  let skipLoad = $state(false)
  let mpvPath = $state('')
  let external = $state(false)
  let flavour = $state('any')
  let fallback = $state(true)
  let autoLink = $state(true)
  let prefSrc = $state<Record<string, string>>({ anime: '', manga: '' })
  let dlDir = $state('')
  let dlSubs = $state<string[]>([])
  function toggleDlSub(c: string) {
    dlSubs = dlSubs.includes(c) ? dlSubs.filter((x) => x !== c) : [...dlSubs, c]
    put('dl_sub_langs', JSON.stringify(dlSubs))
  }
  $effect(() => {
    api.settingGet('quality').then((v) => v && (quality = v))
    api.settingGet('auto_skip').then((v) => (autoSkip = v === '1'))
    api.settingGet('autoplay_next').then((v) => (autoNext = v === '1'))
    api.settingGet('skip_load').then((v) => (skipLoad = v === '1'))
    api.settingGet('mpv_path').then((v) => (mpvPath = v ?? ''))
    api.settingGet('external_player').then((v) => (external = v === '1'))
    api.settingGet('stream_flavour').then((v) => v && (flavour = v))
    api.settingGet('source_fallback').then((v) => (fallback = v !== '0'))
    api.settingGet('auto_link').then((v) => (autoLink = v !== '0'))
    for (const k of ['anime', 'manga']) api.settingGet('pref_source_' + k).then((v) => (prefSrc[k] = v ?? ''))
    api.settingGet('downloads_dir').then((v) => (dlDir = v ?? ''))
    api.settingGet('dl_sub_langs').then((v) => (dlSubs = v ? JSON.parse(v) : [playerPrefs.subLang]))
  })
  const put = (k: string, v: string) => api.settingSet(k, v).catch((e) => toast(errText(e), 'error'))
  async function saveMpv() {
    await put('mpv_path', mpvPath.trim())
    data.mpv = await api.mpvAvailable()
    toast(data.mpv ? 'mpv found' : 'mpv still not found at that path', data.mpv ? 'ok' : 'error')
  }
  async function saveDir() {
    await put('downloads_dir', dlDir.trim())
    toast('Downloads folder updated for new downloads', 'ok')
  }

  const sample = { title: 'A Sample Title', status: 'CURRENT', progress: 7, total: 12 }
</script>

<div class="page">
  <div class="page-head"><h1>Settings</h1></div>
  <div class="search">
    <input class="field" type="search" placeholder="Search settings" aria-label="Search settings" bind:value={query} />
  </div>
  {#if query.trim()}
    {#if hits.length}
      <ul class="ext" aria-label="Matching settings">
        {#each hits as m (m.label)}
          <li>
            <button class="btn ghost" onclick={() => { tab = m.tab; query = '' }}>{m.label}</button>
            <small class="dim">{tabName(m.tab)}</small>
          </li>
        {/each}
      </ul>
    {:else}
      <p class="dim">Nothing matches “{query.trim()}”. Try a shorter word, or pick a tab above.</p>
    {/if}
  {/if}
  <div class="tabs seg" role="group" aria-label="Settings sections">
    {#each tabs as [id, label]}
      <button aria-pressed={tab === id} class:on={tab === id} onclick={() => (tab = id)}>{label}</button>
    {/each}
  </div>

  {#if !query.trim()}
  {#if tab === 'look'}
    <div class="two">
      <div class="col">
        <section>
          <h3>Theme</h3>
          <div class="seg">
            {#each [['dark', 'Dark'], ['light', 'Light'], ['amoled', 'AMOLED'], ['system', 'System']] as [v, l]}
              <button class:on={prefs.theme === v} aria-pressed={prefs.theme === v} onclick={() => set('theme', v as Prefs['theme'])}>{l}</button>
            {/each}
          </div>
        </section>
        <section>
          <h3>Accent</h3>
          <div class="sw">
            {#each presets as p}
              <button class="swatch" class:on={Math.abs(prefs.hue - p.hue) < 1} aria-pressed={Math.abs(prefs.hue - p.hue) < 1} style="--h: {p.hue}" onclick={() => set('hue', p.hue)} aria-label={p.name} title={p.name}></button>
            {/each}
          </div>
          <label class="row"><span>Hue</span><input type="range" min="0" max="360" value={prefs.hue} oninput={(e) => set('hue', +e.currentTarget.value)} /><b class="legend">{prefs.hue}</b></label>
          <label class="row"><span>Vividness</span><input type="range" min="4" max="22" value={Math.round(prefs.chroma * 100)} oninput={(e) => set('chroma', +e.currentTarget.value / 100)} /><b class="legend">{Math.round(prefs.chroma * 100)}</b></label>
          <p class="dim small">The accent also tints the sidebar, panels and borders.</p>
        </section>
        <section>
          <h3>Layout</h3>
          <div class="row"><span>Density</span>
            <div class="seg">
              {#each [['compact', 'Compact'], ['comfortable', 'Comfortable'], ['spacious', 'Spacious']] as [v, l]}
                <button class:on={prefs.density === v} aria-pressed={prefs.density === v} onclick={() => set('density', v as Prefs['density'])}>{l}</button>
              {/each}
            </div>
          </div>
          <div class="row"><span>Sidebar</span>
            <div class="seg">
              <button class:on={prefs.sidebar === 'full'} aria-pressed={prefs.sidebar === 'full'} onclick={() => set('sidebar', 'full')}>Full</button>
              <button class:on={prefs.sidebar === 'compact'} aria-pressed={prefs.sidebar === 'compact'} onclick={() => set('sidebar', 'compact')}>Icons only</button>
            </div>
          </div>
          <label class="row"><span>Poster size</span><input type="range" min="110" max="260" value={prefs.poster} oninput={(e) => set('poster', +e.currentTarget.value)} /><b class="legend">{prefs.poster}</b></label>
          <label class="row"><span>Corner radius</span><input type="range" min="0" max="18" value={prefs.radius} oninput={(e) => set('radius', +e.currentTarget.value)} /><b class="legend">{prefs.radius}</b></label>
          <label class="row"><span>Text size</span><input type="range" min="12" max="19" value={prefs.font} oninput={(e) => set('font', +e.currentTarget.value)} /><b class="legend">{prefs.font}</b></label>
          <div class="row"><span>Animations</span>
            <div class="seg">
              <button class:on={prefs.motion === 'on'} aria-pressed={prefs.motion === 'on'} onclick={() => set('motion', 'on')}>On</button>
              <button class:on={prefs.motion === 'off'} aria-pressed={prefs.motion === 'off'} onclick={() => set('motion', 'off')}>Off</button>
            </div>
          </div>
        </section>
        <section>
          <h3>Look and feel</h3>
          <div class="row"><span>Font</span>
            <div class="seg">
              {#each [['system', 'System'], ['humanist', 'Friendly'], ['serif', 'Classic'], ['mono', 'Code']] as [v, l]}
                <button class:on={prefs.fontFamily === v} aria-pressed={prefs.fontFamily === v} onclick={() => set('fontFamily', v as Prefs['fontFamily'])}>{l}</button>
              {/each}
            </div>
          </div>
          <div class="row"><span>Page background</span>
            <div class="seg">
              <button class:on={prefs.bg === 'gradient'} aria-pressed={prefs.bg === 'gradient'} onclick={() => set('bg', 'gradient')}>Accent glow</button>
              <button class:on={prefs.bg === 'flat'} aria-pressed={prefs.bg === 'flat'} onclick={() => set('bg', 'flat')}>Flat</button>
            </div>
          </div>
          <div class="row"><span>Text contrast</span>
            <div class="seg">
              <button class:on={prefs.contrast === 'normal'} aria-pressed={prefs.contrast === 'normal'} onclick={() => set('contrast', 'normal')}>Normal</button>
              <button class:on={prefs.contrast === 'high'} aria-pressed={prefs.contrast === 'high'} onclick={() => set('contrast', 'high')}>High</button>
            </div>
          </div>
        </section>
        <div class="acts">
          <button class="btn" onclick={reset}><Icon name="refresh" size={16} /> Reset appearance</button>
          <button class="btn" onclick={copyTheme}>Copy theme</button>
          <button class="btn" onclick={() => (themePaste = !themePaste)}>Paste theme…</button>
        </div>
        {#if themePaste}
          <div class="paste"><textarea class="field" rows="3" bind:value={themeText} placeholder="Paste a theme here"></textarea><button class="btn primary" onclick={applyTheme}>Apply</button></div>
        {/if}
      </div>
      <div class="prev panel">
        <h3>Preview</h3>
        <div class="pv"><Label title={sample.title} image={null} status={sample.status} progress={sample.progress} total={sample.total} onopen={() => {}} /></div>
        <div class="pv"><Label title="Another Title With A Longer Name" image={null} status="COMPLETED" progress={24} total={24} onopen={() => {}} /></div>
        <div class="pv"><button class="btn primary">Primary</button> <button class="btn">Secondary</button> <span class="chip on">Chip</span></div>
      </div>
    </div>
  {:else if tab === 'player'}
    <PlayerStyle />
  {:else if tab === 'keys'}
    <section class="narrow">
      <label class="row"><span>Use a game controller</span><input type="checkbox" checked={gamepad.on} onchange={(e) => setGamepad(e.currentTarget.checked)} /></label>
      <p class="dim small">The D-pad or left stick moves between buttons, A picks, B goes back. In the player, A plays or pauses, the bumpers skip and the stick seeks and sets volume. {gamepad.pads ? 'A controller is connected.' : 'Nothing is connected yet. Press a button on the controller to wake it up.'}</p>
    </section>
    <KeysSettings />
  {:else if tab === 'accounts'}
    <section class="narrow">
      <h3>AniList</h3>
      <div class="panel card">
        {#if session.user}
          {#if session.user.avatar}<img class="av" src={api.img(session.user.avatar)} alt="" />{/if}
          <div class="grow"><strong>{session.user.name}</strong><small class="dim">{session.lists.length} titles synced</small></div>
          <button class="btn" onclick={signOut}>Sign out</button>
        {:else}
          <div class="grow"><strong>Not signed in</strong><small class="dim">Opens your browser so you can approve Koma. Waits up to 3 minutes.</small></div>
          <button class="btn primary" disabled={session.busy} onclick={signIn}>{session.busy ? 'Waiting for browser…' : 'Sign in'}</button>
        {/if}
      </div>
      {#if session.error}<p class="err selectable">{session.error}</p>{/if}
      <ProfileSettings />
    </section>
  {:else if tab === 'sources'}
    <section class="narrow">
      <h3>Repos</h3>
      <p class="dim small">A repo is a link to a list of sources. Koma ships with none. Only add repos you trust: a source is a script that runs on your PC (sandboxed, with network access to the web only).</p>
      <div class="add">
        <input class="field grow" placeholder="Paste a repo, module or Stremio addon link (https://…)" aria-label="Repo, module or Stremio addon link" bind:value={newRepo} onkeydown={(e) => e.key === 'Enter' && addRepo()} />
        <button class="btn primary" onclick={addRepo} disabled={adding || !newRepo.trim()}>{adding ? 'Checking…' : 'Add'}</button>
      </div>
      <h3>Android extensions</h3>
      <p class="dim small">Mihon (manga) and Aniyomi (anime) extensions run on a small Java engine that Koma starts only when needed. It downloads once, about 180 MB, and is checked against a known checksum.</p>
      <div class="panel card">
        <div class="grow">
          <strong>{engine?.ready ? 'Engine ready' : 'Engine not set up'}</strong>
          <small class={engine?.ready ? 'ok' : 'dim'}>
            {#if engineBusy}Downloading {engineStep}…{:else if engine?.ready}{engine.java}, {engine.python}{engine.running ? ', running' : ''}{:else if engine}Needs: {engine.missing.join(', ')}{:else}Checking…{/if}
          </small>
        </div>
        {#if engine && !engine.ready}<button class="btn primary" disabled={engineBusy} onclick={setupEngine}>{engineBusy ? 'Setting up…' : 'Set up'}</button>{/if}
      </div>
      <label class="row"><span>Languages to add</span>
        <input class="field grow" bind:value={langs} onchange={() => put('langs', langs.trim() || 'en')} placeholder="en, ja, es" />
      </label>
      <p class="dim small">Extensions often offer dozens of languages. Koma adds only these (comma separated; "all" sources are always added).</p>
      {#if repos.length}
        <ul class="repos">
          {#each repos as r}
            <li class="panel">
              <span class="grow selectable">{r}</span>
              <button class="btn" onclick={() => openRepo(r)} disabled={listingBusy}>Browse</button>
              <button class="btn ghost icon danger" onclick={() => removeRepo(r)} aria-label="Remove repo" title="Remove"><Icon name="trash" size={16} /></button>
            </li>
          {/each}
        </ul>
      {/if}

      {#if listing}
        <div class="lhead">
          <h3>Available from this repo <small class="dim">{matches.length} of {listing.entries.length}</small></h3>
          <input class="field" placeholder="Search sources" aria-label="Search sources" bind:value={filter} />
        </div>
        <div class="filters">
          <div class="seg">
            {#each [['all', 'All'], ['anime', 'Anime'], ['manga', 'Manga']] as [v, l]}
              <button class:on={fKind === v} aria-pressed={fKind === v} onclick={() => { fKind = v as typeof fKind; fLang = ''; limit = 60 }}>{l}</button>
            {/each}
          </div>
          <div class="seg">
            {#each [['all', 'Any'], ['new', 'Not installed'], ['installed', 'Installed'], ['update', `Updates${updates ? ' ' + updates : ''}`]] as [v, l]}
              <button class:on={fState === v} aria-pressed={fState === v} onclick={() => { fState = v as typeof fState; limit = 60 }}>{l}</button>
            {/each}
          </div>
          <label class="chk"><input type="checkbox" bind:checked={showNsfw} /> Show 18+</label>
        </div>
        <div class="chips langs">
          <button class="chip" class:on={fLang === ''} aria-pressed={fLang === ''} onclick={() => { fLang = ''; limit = 60 }}>All languages</button>
          {#each langList as [l, n]}
            <button class="chip" class:on={fLang === l} aria-pressed={fLang === l} onclick={() => { fLang = fLang === l ? '' : l; limit = 60 }}>{l} <small>{n}</small></button>
          {/each}
        </div>
        {#if matches.some((e) => stateOf(e) !== 'installed') && matches.length <= 40}
          <div class="bulk">
            <button class="btn" disabled={installing !== null} onclick={() => installMany(matches.filter((e) => stateOf(e) !== 'installed'))}>
              Install all {matches.filter((e) => stateOf(e) !== 'installed').length} shown
            </button>
          </div>
        {/if}
        <ul class="ext rich">
          {#each shown as e (e.key)}
            {@const st = stateOf(e)}
            <li>
              <span class="ico">{#if e.icon}<img src={api.img(e.icon)} alt="" loading="lazy" />{:else}<b>{e.name.slice(0, 1)}</b>{/if}</span>
              <span class="grow">
                <strong>{e.name}</strong>
                <small class="dim">{e.kind === 'anime' ? 'Anime' : 'Manga'} · {e.lang} · v{e.version}{e.nsfw ? ' · 18+' : ''}</small>
              </span>
              {#if st === 'installed'}
                <span class="dim small"><Icon name="check" size={14} /> Installed</span>
              {:else}
                <button class="btn {st === 'update' ? 'primary' : ''}" disabled={installing !== null} onclick={() => install(e)}>
                  {installing === e.key ? 'Installing…' : st === 'update' ? 'Update' : 'Install'}
                </button>
              {/if}
            </li>
          {/each}
          {#if shown.length === 0}<li class="dim">Nothing matches those filters.</li>{/if}
        </ul>
        {#if matches.length > shown.length}
          <button class="btn" onclick={() => (limit += 120)}>Show 120 more ({matches.length - shown.length} left)</button>
        {/if}
        {#if listing.skipped}<p class="dim small">{listing.skipped} more entries use a format Koma can’t run (such as Android APKs).</p>{/if}
      {/if}

      <h3>Source preferences</h3>
      {#each ['anime', 'manga'] as k}
        <div class="row"><span>Preferred {k} source</span>
          <select class="field" bind:value={prefSrc[k]} onchange={() => put('pref_source_' + k, prefSrc[k])}>
            <option value="">No preference</option>
            {#each data.sources.filter((x) => x.kind === k) as x}<option value={x.id}>{x.name} ({x.lang})</option>{/each}
          </select>
        </div>
      {/each}
      <label class="row"><span>Link a title to a source automatically</span><input type="checkbox" checked={autoLink} onchange={(e) => { autoLink = e.currentTarget.checked; put('auto_link', autoLink ? '1' : '0') }} /></label>
      <label class="row"><span>Look in other sources when one has no streams</span><input type="checkbox" checked={fallback} onchange={(e) => { fallback = e.currentTarget.checked; put('source_fallback', fallback ? '1' : '0') }} /></label>
      <p class="dim small">Koma tries your preferred source first. If it doesn’t have the title or an episode, it searches your other installed sources in turn until one does.</p>

      <h3>Installed ({data.sources.length})</h3>
      {#if data.sources.length === 0}
        <p class="dim">Nothing installed yet.</p>
      {:else}
        <ul class="ext">
          {#each data.sources as s (s.id)}
            <li>
              <span class="grow"><strong>{s.name}</strong> <small class="dim legend">{s.kind} · {s.lang} · v{s.version} · {s.format}</small></span>
              <button class="btn ghost icon" onclick={() => (configuring = s)} aria-label="Settings for {s.name}" title="Settings"><Icon name="settings" size={16} /></button>
              <button class="btn ghost icon danger" onclick={() => uninstall(s)} aria-label="Remove {s.name}" title="Remove"><Icon name="trash" size={16} /></button>
            </li>
          {/each}
        </ul>
      {/if}
    </section>
  {:else if tab === 'content'}
    <section class="narrow">
      <h3>Home</h3>
      <label class="row"><span>Show recommendations on Home</span><input type="checkbox" checked={behavior.reco} onchange={(e) => setReco(e.currentTarget.checked)} /></label>
      <p class="dim small">Off, Home shows only what you’re watching and reading, plus trending. Your recommendations stay saved, so turning it back on brings them back.</p>
      {#if recoPrefs.shelves.length}
        <h3>Hidden shelves</h3>
        <ul class="ext">
          {#each recoPrefs.shelves as s (s.id)}
            <li><span class="grow"><strong>{s.title}</strong></span><button class="btn" onclick={() => showShelf(s.id)}>Show again</button></li>
          {/each}
        </ul>
      {/if}
      {#if recoPrefs.genres.length}
        <h3>Muted genres</h3>
        <p class="dim small">Recommendations skip titles with these genres. Your own lists are not changed.</p>
        <ul class="ext">
          {#each recoPrefs.genres as g (g)}
            <li><span class="grow"><strong>{g}</strong></span><button class="btn" onclick={() => unmuteGenre(g)}>Unmute</button></li>
          {/each}
        </ul>
      {/if}
      <h3>Hidden titles ({hidden.items.length})</h3>
      {#if hidden.items.length === 0}
        <p class="dim">Nothing hidden. Right-click a poster, or press its ⋯ button, and pick Hide from browsing to keep a title out of Browse, Discover and Home.</p>
      {:else}
        <p class="dim small">These stay out of Browse, Discover and recommendations. Your own lists still show them.</p>
        <ul class="ext">
          {#each hidden.items as h (h.kind + h.id)}
            <li>
              <span class="grow"><strong>{h.title}</strong> <small class="dim legend">{h.kind}</small></span>
              <button class="btn" onclick={() => unhideTitle(h.kind, h.id)}>Show again</button>
            </li>
          {/each}
        </ul>
      {/if}
    </section>
  {:else if tab === 'playback'}
    <section class="narrow">
      <h3>Player</h3>
      <div class="panel card">
        <div class="grow"><strong>Koma’s player</strong><small class="dim">Episodes play inside Koma, with subtitles, skip buttons and resume.</small></div>
      </div>
      <label class="row"><span>Open episodes in mpv instead</span><input type="checkbox" checked={external} disabled={!data.mpv} onchange={(e) => { external = e.currentTarget.checked; put('external_player', external ? '1' : '0') }} /></label>
      <div class="panel card">
        <div class="grow"><strong>mpv</strong><small class={data.mpv ? 'ok' : 'dim'}>{data.mpv ? 'Found. Optional: used when you pick it, or from the player when a stream won’t play.' : 'Not found. Optional. Install mpv, or set its path below.'}</small></div>
      </div>
      <div class="add">
        <input class="field grow" placeholder="Path to mpv (optional)" aria-label="Path to mpv" bind:value={mpvPath} />
        <button class="btn" onclick={saveMpv}>Save</button>
      </div>
      <h3>Subtitles</h3>
      <label class="row"><span>Turn on subtitles when a stream has them</span><input type="checkbox" checked={playerPrefs.subDefault} onchange={(e) => { playerPrefs.subDefault = e.currentTarget.checked; savePlayerPrefs() }} /></label>
      <div class="row"><span>Preferred language</span>
        <select class="field" value={playerPrefs.subLang} onchange={(e) => { playerPrefs.subLang = e.currentTarget.value; savePlayerPrefs() }}>
          {#each SUB_LANGS as [c, n]}<option value={c}>{n}</option>{/each}
        </select>
      </div>
      <div class="row col"><span>Subtitles to save with downloads <small class="dim">Only the languages you tick are saved. None ticked saves none.</small></span>
        <div class="chips">
          {#each SUB_LANGS as [c, n]}
            <button type="button" class="chip" class:on={dlSubs.includes(c)} aria-pressed={dlSubs.includes(c)} onclick={() => toggleDlSub(c)}>{n}</button>
          {/each}
        </div>
      </div>
      <div class="row"><span>Preferred quality</span>
        <select class="field" bind:value={quality} onchange={() => put('quality', quality)}>
          <option value="auto">Whatever the source lists first</option>
          <option value="1080">1080p</option><option value="720">720p</option><option value="480">480p</option>
        </select>
      </div>
      <div class="row"><span>Preferred version</span>
        <select class="field" bind:value={flavour} onchange={() => put('stream_flavour', flavour)}>
          <option value="any">Whatever the source lists first</option>
          <option value="sub">Subtitled</option><option value="dub">Dubbed</option>
        </select>
      </div>
      <label class="row"><span>Skip openings automatically</span><input type="checkbox" checked={autoSkip} onchange={(e) => { autoSkip = e.currentTarget.checked; put('auto_skip', autoSkip ? '1' : '0') }} /></label>
      <p class="dim small">Off: Koma shows “Press Tab to skip” when an opening starts. Times come from the source itself, AniSkip, or an estimate from earlier episodes; the +85 button always works.</p>
      <label class="row"><span>Never load openings and endings</span><input type="checkbox" checked={skipLoad} onchange={(e) => { skipLoad = e.currentTarget.checked; put('skip_load', skipLoad ? '1' : '0') }} /></label>
      <p class="dim small">Streamed episodes start after the opening and jump over the ending, so those parts are never downloaded. Only uses times that are actually known (from the source or AniSkip), never guesses. An ending that runs to the end of the episode goes straight to the next one.</p>
      <label class="row"><span>Play the next episode when one finishes</span><input type="checkbox" checked={autoNext} onchange={(e) => { autoNext = e.currentTarget.checked; put('autoplay_next', autoNext ? '1' : '0') }} /></label>
      <label class="row"><span>When to ask for a score</span>
        <select class="field" value={String(playerPrefs.askScoreAt)} onchange={(e) => { playerPrefs.askScoreAt = Number(e.currentTarget.value) as 85 | 90 | 95 | 100; savePlayerPrefs() }}>
          <option value="85">85% into the last episode</option><option value="90">90% into the last episode</option>
          <option value="95">95% into the last episode</option><option value="100">When the last episode ends</option>
        </select>
      </label>
      <h3>Navigation</h3>
      <label class="row"><span>Two-finger swipe on a touchpad goes back and forward</span><input type="checkbox" checked={behavior.swipeBack} onchange={(e) => setSwipeBack(e.currentTarget.checked)} /></label>
      <p class="dim small">Swipe to the right to go back, to the left to go forward. A swipe that starts over a row of posters scrolls the row instead. The mouse back and forward buttons and Esc always work.</p>
      <p class="dim small">Every keyboard shortcut can be changed under the Shortcuts tab.</p>
    </section>
  {:else if tab === 'cards'}
    <section class="narrow">
      <label class="row"><span>Clicking a poster</span>
        <select class="field" value={behavior.cardClick} onchange={(e) => setCardClick(e.currentTarget.value as 'open' | 'play')}>
          <option value="open">Opens the title page (play with the ▶ button)</option>
          <option value="play">Continues playing straight away</option>
        </select></label>
      <p class="dim small">Either way, the ▶ button that appears on a poster plays it. Titles without a linked source open their page first so one can be found.</p>
      <h3>What cards show</h3>
      <label class="row"><span>Status tag on posters (Airing, Finished, Upcoming)</span><input type="checkbox" bind:checked={cards.badge} onchange={saveCards} /></label>
      <label class="row"><span>Also tag finished shows</span><input type="checkbox" bind:checked={cards.badgeFinished} disabled={!cards.badge} onchange={saveCards} /></label>
      <label class="row"><span>Details card on hover</span><input type="checkbox" bind:checked={cards.hover} onchange={saveCards} /></label>
      <label class="row"><span>Hover delay</span>
        <select class="field" value={String(cards.hoverDelay)} disabled={!cards.hover} onchange={(e) => { cards.hoverDelay = Number(e.currentTarget.value); saveCards() }}>
          <option value="0">Instant</option><option value="250">Quick (0.25 s)</option><option value="450">Normal (0.45 s)</option><option value="800">Slow (0.8 s)</option><option value="1200">Very slow (1.2 s)</option>
        </select></label>
      <div class="facts" aria-label="Facts in the hover card">
        {#each Object.entries(FACTS) as [k, label]}
          <label class="chk"><input type="checkbox" bind:checked={cards.facts[k as Fact]} disabled={!cards.hover} onchange={saveCards} /> {label}</label>
        {/each}
      </div>
      <label class="row"><span>Add to list and copy link in the right-click menu</span><input type="checkbox" bind:checked={cards.listMenu} onchange={saveCards} /></label>
      <p class="dim small">These apply to every card in Koma. Tags and hover details are looked up from AniList as cards come into view.</p>
      <button class="btn ghost" onclick={resetCards}>Reset card options</button>
    </section>
  {:else if tab === 'storage'}
    <section class="narrow">
      <h3>Downloads folder</h3>
      <div class="add">
        <input class="field grow" placeholder="Default location" aria-label="Downloads folder" bind:value={dlDir} />
        <button class="btn" onclick={saveDir}>Save</button>
        <button class="btn" onclick={() => api.openFolder('downloads')}><Icon name="folder" size={16} /> Open</button>
      </div>
      <p class="dim small">Changing it only affects new downloads. Existing ones stay where they are.</p>
      <h3>App data</h3>
      <button class="btn" onclick={() => api.openFolder('data')}><Icon name="folder" size={16} /> Open app data folder</button>
      <h3>Backup</h3>
      <p class="dim small">One file with your settings, sources, watch list, diary, lists and resume points. Your AniList sign-in, saved passwords and cached data never go in. Add-on links do, and some carry a debrid key, so keep the file to yourself.</p>
      <div class="acts">
        <button class="btn" onclick={makeBackup} disabled={backupBusy}>Make a backup</button>
        <button class="btn" onclick={() => backupOpenFolder()}><Icon name="folder" size={16} /> Open backups folder</button>
      </div>
      {#if backups.length}
        <ul class="repos">
          {#each backups as b (b.name)}
            <li>
              <span class="grow">{b.safety ? 'Copy from before a restore' : 'Backup'}, {new Date(b.modified * 1000).toLocaleString()}, {bytesText(b.bytes)}</span>
              <button class="btn" onclick={() => pickBackup(b)} disabled={backupBusy}>Restore</button>
            </li>
          {/each}
        </ul>
      {:else}
        <p class="dim small">No backups yet.</p>
      {/if}
      {#if picked}
        <div class="card">
          <div class="grow">
            <strong>{picked.file.name}</strong>
            <small class="dim">Made {new Date(picked.preview.created * 1000).toLocaleString()} with Koma {picked.preview.app_version}. Holds {countsText(picked.preview.counts)}.</small>
            <small class="dim">Merge keeps what you have and adds what's missing. Replace swaps your data for the backup's.</small>
          </div>
          <div class="acts">
            <button class="btn" onclick={() => restoreBackup('merge')} disabled={backupBusy}>Merge</button>
            <button class="btn" onclick={() => restoreBackup('replace')} disabled={backupBusy}>Replace</button>
            <button class="btn" onclick={() => (picked = null)} disabled={backupBusy}>Cancel</button>
          </div>
        </div>
      {/if}
    </section>
  {:else}
    <section class="narrow">
      <h3>About</h3>
      <p>Koma is a player and reader with AniList tracking. It includes no content and links to none.</p>
      <h3>Updates</h3>
      <p class="dim small">You're on Koma {updateInfo?.current ?? ''}. Koma checks GitHub once a day and shows a quiet line when a newer release is out. It never downloads anything and sends nothing about you.</p>
      {#if updateInfo?.newer && updateInfo.latest}
        <p class="small">Koma {updateInfo.latest.version} is out. <button class="btn" onclick={() => openExternal(updateInfo?.latest?.url ?? '')}>See what's new</button></p>
      {/if}
      <label class="row"><span>Tell me when a new version is out</span><input type="checkbox" checked={updateOn} onchange={(e) => setUpdateCheck(e.currentTarget.checked)} /></label>
      <p class="dim small">You choose and install sources yourself and are responsible for what they show. Koma reads from AniList, AniSkip and the sources you add, and nothing else.</p>
    </section>
  {/if}
  {/if}
</div>

{#if configuring}
  <SourceSettings source={configuring} onclose={() => (configuring = null)} />
{/if}

<style>
  .search { max-width: 420px; margin-bottom: var(--s4); }
  .tabs { margin-bottom: var(--s5); flex-wrap: wrap; }
  .facts { display: grid; grid-template-columns: repeat(auto-fill, minmax(260px, 1fr)); gap: var(--s2) var(--s4); margin: var(--s2) 0 var(--s3); }
  .chk { display: flex; align-items: center; gap: var(--s2); font-size: 0.88rem; }
  h3 { font-size: 0.78rem; font-weight: 600; text-transform: uppercase; letter-spacing: 0.08em; color: var(--dim); margin: var(--s5) 0 var(--s3); font-family: var(--font-legend); }
  section :global(h3:first-child) { margin-top: 0; }
  .two { display: grid; grid-template-columns: minmax(0, 1fr) 280px; gap: var(--s6); align-items: start; }
  .col { display: grid; gap: var(--s2); max-width: 640px; }
  .narrow { max-width: 680px; }
  .row { display: flex; align-items: center; gap: var(--s4); margin: var(--s2) 0; min-height: 2.2rem; }
  .row > span:first-child { width: 11rem; flex: none; font-size: 0.92rem; }
  .row input[type='range'] { flex: 1; accent-color: var(--accent); }
  .row b { width: 2.4rem; text-align: right; font-size: 0.8rem; color: var(--dim); }
  input[type='checkbox'] { width: 18px; height: 18px; accent-color: var(--accent); margin-left: auto; }
  .row:has(input[type='checkbox']) > span:first-child { width: auto; flex: 1; }
  .sw { display: flex; gap: var(--s2); margin-bottom: var(--s2); }
  .swatch {
    width: 30px; height: 30px; border-radius: 50%; border: 2px solid transparent; cursor: pointer;
    background: oklch(0.72 0.15 var(--h)); box-shadow: inset 0 0 0 2px var(--bg);
  }
  .swatch:hover { transform: scale(1.08); }
  .swatch.on { border-color: var(--text); }
  .small { font-size: 0.82rem; line-height: 1.5; margin: var(--s2) 0; }
  .prev { padding: var(--s4); position: sticky; top: var(--s4); display: grid; gap: var(--s3); }
  .prev h3 { margin: 0; }
  .pv { width: var(--tile); max-width: 100%; }
  .pv:last-child { max-width: none; display: flex; gap: var(--s2); align-items: center; flex-wrap: wrap; }
  .card { display: flex; align-items: center; gap: var(--s4); padding: var(--s3) var(--s4); }
  .grow { flex: 1; display: grid; min-width: 0; }
  .card small { font-size: 0.82rem; }
  .av { width: 44px; height: 44px; border-radius: 50%; }
  .add { display: flex; gap: var(--s2); margin: var(--s3) 0; }
  .repos, .ext { list-style: none; margin: var(--s3) 0; padding: 0; display: grid; gap: var(--s2); }
  .repos li { display: flex; gap: var(--s3); align-items: center; padding: var(--s2) var(--s3); font-size: 0.85rem; }
  .repos li span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .ext li { display: flex; align-items: center; gap: var(--s3); padding: var(--s2) var(--s3); border-bottom: 1px solid var(--line); }
  .lhead { display: flex; align-items: center; justify-content: space-between; gap: var(--s3); margin-top: var(--s5); }
  .lhead h3 { margin: 0; }
  .filters { display: flex; flex-wrap: wrap; gap: var(--s3); align-items: center; margin: var(--s3) 0; }
  .chk { display: inline-flex; gap: var(--s2); align-items: center; font-size: 0.85rem; color: var(--dim); }
  .langs { display: flex; flex-wrap: wrap; gap: var(--s2); margin-bottom: var(--s3); }
  .bulk { margin-bottom: var(--s3); }
  .rich li { border-bottom: 0; border-radius: var(--card); background: color-mix(in oklch, var(--panel) 55%, transparent); padding: var(--s3); }
  .rich li:hover { background: var(--panel-2); }
  .rich strong { display: block; }
  .ico { width: 40px; height: 40px; border-radius: 8px; overflow: hidden; background: var(--panel-2); display: grid; place-items: center; flex: none; }
  .ico img { width: 100%; height: 100%; object-fit: cover; }
  .ico b { color: var(--accent); font-size: 1.1rem; }
  .ok { color: var(--st-completed); }
  .row.col { flex-direction: column; align-items: flex-start; gap: var(--s2); }
  .row.col small { display: block; }
  .chips { display: flex; flex-wrap: wrap; gap: var(--s2); }
  .acts { display: flex; gap: var(--s3); flex-wrap: wrap; }
  .paste { display: grid; gap: var(--s2); }
</style>
