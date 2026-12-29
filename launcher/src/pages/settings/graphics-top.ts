import type { ConfigFit } from '../../budget'
import { customPreset, graphicsPresets, matchesPreset } from '../../graphics-presets'
import { t } from '../../i18n'
import { compactGpuName, displayChoice, el, formatChoiceLabel, formatSliderReadout, replaceContent, settingValue, tx } from '../../render'
import { state } from '../../state'
import { esc } from '../../ui'
import { renderFitHint } from '../../vram-fit'
import { settingCopy } from './copy'
import { presetControls } from './presets'

const customHint = 'Your own mix of the settings below.'

function verdict(fit: ConfigFit, preset?: string): string {
  if (!fit.budget_gb) return t('Quality preset')
  const gpu = compactGpuName(state.hardware?.gpu)
  if (fit.verdict === 'over') {
    return preset ? t('{0} needs more VRAM than your {1} has', preset, gpu) : t('Your mix needs more VRAM than your {0} has', gpu)
  }
  // Compute advice also makes the verdict tight, without any shortage of memory.
  if (fit.reasons.some(reason => !reason.params.length)) {
    return preset ? t('{0} only just fits your {1}', preset, gpu) : t('Your mix only just fits your {0}', gpu)
  }
  return preset ? t('{0} fits your {1}', preset, gpu) : t('Your mix fits your {0}', gpu)
}

export function renderGraphicsTop(fit: ConfigFit): string {
  const { current, group, undo } = presetControls(false)
  const label = fit.budget_gb ? `<div class="preset-label">${tx('Quality preset')}</div>` : ''
  return `<div class="verdict"><h1>${esc(verdict(fit, current && t(current.label)))}</h1>${renderFitHint(fit)}${undo}<small>The recommendation considers your graphics memory and CPU. Choose a preset, then adjust the settings below to make it your own.</small></div>
    ${label}${group}`
}

/** Describe a preset, or the player's own mix, in the side panel. */
export function showPreset(id?: string): void {
  const info = el('row-info')
  if (!info) return
  const presets = graphicsPresets()
  const preset = id === 'custom' ? undefined : presets.find(item => item.id === id) ?? presets.find(matchesPreset)
  const saved = id === 'custom' && presets.some(matchesPreset) ? customPreset() : undefined
  const value = (key: string) => preset?.settings[key] ?? saved?.settings[key] ?? settingValue(key)
  const textures = value('texture_detail')
  const facts: [string, string][] = [
    ['upscaler_mode', formatChoiceLabel(preset || saved ? value('upscaler_mode') : displayChoice('upscaler_mode'))],
    ['texture_detail', formatChoiceLabel(textures === 'default' ? 'full' : textures)],
    ...['draw_scale', 'crowd_density', 'traffic_density'].map(key => [key, formatSliderReadout(key, value(key)).text] as [string, string]),
  ]
  document.querySelector('.setting-row.focused')?.classList.remove('focused')
  info.dataset.preset = preset?.id ?? 'custom'
  const hint = saved ? 'Restore custom settings' : preset?.hint ?? customHint
  info.innerHTML = `<h2>${tx(preset?.label ?? 'Custom')}</h2><p>${tx(hint)}</p>
    <dl class="costs">${facts.map(([key, text]) => `<div><dt>${tx(settingCopy[key].label)}</dt><dd>${esc(text)}</dd></div>`).join('')}</dl>`
}

// Pixelated lettering gradually resolves into the full StG wordmark.
function drawArt(): void {
  const scale: Record<string, number> = { 'max-fps': 8, performance: 4, balanced: 2, quality: 1, 'max-quality': 1 }
  for (const canvas of document.querySelectorAll<HTMLCanvasElement>('.look canvas')) {
    const context = canvas.getContext('2d')
    const id = canvas.dataset.art!
    const pixel = scale[id] ?? 1
    const source = document.createElement('canvas')
    source.width = canvas.width / pixel
    source.height = canvas.height / pixel
    const draw = source.getContext('2d')
    if (!context || !draw) continue
    const style = getComputedStyle(canvas)
    const edge = style.getPropertyValue('--beam-end').trim() || '#ff087c'
    const accent = style.getPropertyValue('--accent').trim() || '#00bfff'
    draw.scale(1 / pixel, 1 / pixel)
    const gradient = draw.createLinearGradient(64, 0, canvas.width - 64, 80)
    gradient.addColorStop(0, accent)
    gradient.addColorStop(1, edge)
    draw.fillStyle = gradient
    draw.textAlign = 'center'
    draw.font = '900 84px Arial, sans-serif'
    if (id === 'max-quality') {
      draw.shadowColor = accent
      draw.shadowBlur = 12
      draw.lineWidth = 2
      draw.strokeStyle = style.color
      draw.strokeText('StG', 160, 76)
    }
    draw.fillText('StG', 160, 76)
    context.clearRect(0, 0, canvas.width, canvas.height)
    context.imageSmoothingEnabled = false
    context.drawImage(source, 0, 0, canvas.width, canvas.height)
  }
}

export function drawGraphicsTop(fit: ConfigFit, show: boolean): void {
  const host = el('graphics-top')
  if (!host) return
  host.hidden = !show
  replaceContent(host, show ? renderGraphicsTop(fit) : '')
  if (show) drawArt()
}
