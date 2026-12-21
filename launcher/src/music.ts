// A launcher-side player. The guest radio, mixer and station metadata remain independent.
export function installMusic() {
  let player: HTMLDialogElement | undefined
  document.addEventListener('click', event => {
    if (!(event.target instanceof Element) || !event.target.closest('[data-music]')) return
    if (document.querySelector('dialog[open]')) return
    player ??= createPlayer()
    if (!player.isConnected) document.body.append(player)
    player.classList.add('stg-library')
    player.showModal()
  })
}

function createPlayer() {
  const panel = document.createElement('dialog')
  panel.className = 'stg-library stg-music'
  panel.setAttribute('aria-labelledby', 'music-title')
  panel.innerHTML = `
    <header>
      <img width="48" src="/stg-small.png" alt="StG">
      <h2 id="music-title">Local music</h2>
      <button type="button" class="btn" autofocus data-close>Close</button>
    </header>
    <p>Play your own tracks alongside the game. Switch off the in-game radio to avoid hearing both.</p>
    <input type="file" accept=".mp3,.wav,.flac,.ogg,.m4a,.opus" aria-label="Choose local tracks" multiple>
    <p role="status">Choose music for this launcher session.</p>
    <audio controls preload="none" style="width:100%" aria-label="Local playback"></audio>
    <div>
      <button class="btn sm" data-step="-1" disabled>Previous</button>
      <button class="btn sm" data-step="1" disabled>Next</button>
      <button class="btn sm" data-stop disabled>Stop and clear</button>
    </div>
    <small>Playback continues when this panel closes. Closing StG clears the playlist. Files stay on your device. Codec support depends on Windows and WebView2.</small>`
  const audio = panel.querySelector('audio')!
  const files = panel.querySelector('input')!
  const status = panel.querySelector('[role=status]')!
  const buttons = panel.querySelectorAll<HTMLButtonElement>('[data-step],[data-stop]')
  let queue: File[] = []
  let current = 0
  let url = ''
  audio.volume = 0.25
  const release = () => {
    audio.pause()
    audio.removeAttribute('src')
    audio.load()
    if (url) URL.revokeObjectURL(url)
    url = ''
  }
  function select(index: number, play: boolean) {
    if (!queue.length) return
    release()
    current = (index + queue.length) % queue.length
    const track = queue[current]
    url = URL.createObjectURL(track)
    audio.src = url
    status.textContent = `${current + 1} of ${queue.length} · ${track.name}`
    const selected = url
    if (play) void audio.play().catch(() => {
      if (url === selected && !audio.error) status.textContent = 'Press Play to continue.'
    })
  }
  files.onchange = () => {
    if (!files.files?.length) return
    queue = Array.from(files.files)
    files.value = ''
    buttons.forEach(button => { button.disabled = false })
    select(0, false)
  }
  audio.onended = () => {
    if (current + 1 < queue.length) select(current + 1, true)
  }
  audio.onerror = () => {
    if (url && audio.error) status.textContent = 'Cannot play this file. Choose another track or format.'
  }
  panel.querySelectorAll<HTMLButtonElement>('[data-step]').forEach(button => {
    button.onclick = () => select(current + Number(button.dataset.step), !audio.paused)
  })
  panel.querySelector<HTMLButtonElement>('[data-stop]')!.onclick = () => {
    release()
    queue = []
    buttons.forEach(button => { button.disabled = true })
    status.textContent = 'Playback off. Playlist cleared.'
  }
  panel.querySelector<HTMLButtonElement>('[data-close]')!.onclick = () => panel.close()
  // Keep the audio node connected while playing. Other modals ignore closed players.
  panel.onclose = () => { panel.classList.remove('stg-library') }
  return panel
}
