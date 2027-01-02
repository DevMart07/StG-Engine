import { invoke } from '@tauri-apps/api/core'
import { refreshPlaytime } from './pages/saves'
import { tx } from './render'
import { icons } from './controls'
import { state } from './state'
import { esc } from './ui'
import type { Page } from './views'

interface Entry {
  id: number
  name: string | null
  description: string
  percent: number
  points: number | null
}
interface Progress {
  source: string
  entries: Entry[]
  total: number | null
  unlocked: number
  earned: number | null
  available: number | null
}

function overview(data: Progress | null, home: boolean): string {
  const time = home ? '<div class="home-playtime"><strong id="home-playtime" aria-live="polite">—</strong><span>' +
    tx('Total playtime') + '</span></div>' : ''
  if (!data) return time + '<p>No achievement progress is available for the selected data folder yet. The achievements mod can import earlier Windows-account progress when it first runs.</p>'
  const total = data.total
  const progress = total ? Math.round(100 * data.unlocked / total) : null
  return '<div class="achievement-numbers"><div class="achievement-count"><strong>' + data.unlocked +
    (total ? ' / ' + total : '') + '</strong><span>Unlocked</span>' +
    (progress === null ? '' : '<strong>' + progress + '%</strong><span>Complete</span>') + '</div>' + time + '</div>' +
    (total ? '<progress value="' + data.unlocked + '" max="' + total + '" aria-label="Achievements unlocked"></progress>' :
      '<p>Overall completion and points need a matching achievement catalog.</p>') +
    (data.available === null ? (total ? '<p>Points are unavailable for this catalog.</p>' : '') : '<p><strong>' + data.earned + ' / ' + data.available + '</strong> points</p>')
}

function details(data: Progress): string {
  const unknown = data.entries.filter(entry => !entry.name)
  const filled = [...data.entries].sort((a, b) => b.percent - a.percent)
  const list = filled.length ? '<ul class="achievement-list">' + filled.map(entry =>
    '<li><span class="achievement-medal" aria-hidden="true">' + (entry.percent === 100 ? icons.check : icons.info) +
    '</span><div><strong>' + esc(entry.name ?? 'Achievement #' + entry.id) + '</strong>' +
    (entry.description ? '<p>' + esc(entry.description) + '</p>' : '') + '</div><span class="achievement-state">' +
    (entry.percent === 100 ? 'Unlocked' : entry.percent ? entry.percent + '%' : 'Locked') +
    (entry.points === null ? '' : ' · ' + entry.points + ' pts') + '</span></li>').join('') + '</ul>' : ''
  const partial = unknown.length ? '<section class="hub-card achievement-partial"><h2>Progress without a catalog</h2>' +
    '<p>' + unknown.filter(entry => entry.percent === 100).length + ' unlocked · ' +
      unknown.filter(entry => entry.percent > 0 && entry.percent < 100).length + ' in progress' +
    '</p><p>The local records report unlock and progress states. Some details are unavailable for these records.</p></section>' : ''
  return '<p class="achievement-source">Source · ' + esc(data.source) + '</p>' + list + partial
}

export function mountAchievements() {
  const panel = document.querySelector<HTMLElement>('[data-achievement-progress]')
  if (!panel) return
  const full = panel.hasAttribute('data-achievement-details')
  void invoke<Progress | null>('stg_achievements', { config: state.config }).then(data => {
    if (full && data) {
      panel.parentElement?.classList.add('hub-card', 'achievement-overview')
      panel.insertAdjacentHTML('beforebegin', '<h2>Game progress</h2>')
    }
    panel.innerHTML = overview(data, !full)
    if (full && data) panel.insertAdjacentHTML('afterend', details(data))
  }).catch(() => {
    panel.innerHTML = overview(null, !full)
    panel.querySelector('p')!.textContent = 'Achievement progress could not be read. The existing records are still on disk.'
  }).finally(() => {
    if (!full && panel.isConnected) void refreshPlaytime()
  })
}

export function homeAchievements() {
  return '<section class="hub-card achievement-overview"><header><span class="achievement-medal" aria-hidden="true">' +
    icons.check + '</span><h2>Achievements</h2></header>' +
    '<div data-achievement-progress aria-live="polite">Reading progress…</div>' +
    '<button type="button" class="btn" data-tab="Achievements">View achievements</button></section>'
}

export const achievementPage: Page = {
  render: () => '<div class="achievement-page"><section>' +
    '<div data-achievement-progress data-achievement-details aria-live="polite">Reading progress…</div></section></div>',
  mounted: mountAchievements,
}
