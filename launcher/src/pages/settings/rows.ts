import { stgCredits, stgVersion } from '../../release'
import { experimentalOverrides } from '../../graphics-presets'
import { renderPins } from '../../runner-settings'
import { advancedGroup, advancedGroups, controllerGroups, gameTabPathKeys, hdrSliderFields, icons, padActionOf, remapFieldsOf } from '../../controls'
import { renderSubviewLink } from './links'
import { groups } from './sections'
import { settingValue, unlockerRelevant } from '../../render'
import { LAUNCHER_LANGUAGES, t } from '../../i18n'
import {
  STG_PRESETS, detectActivePreset, getPreset, hasCustomTokenOverrides, resolveEffectiveTokens,
} from '../../palette'
import { isNvidiaGpu, renderFieldByKey, renderLaunchFieldRow, renderPathSettingRow, tx } from '../../render'
import { renderUiScaleControl } from '../../scale'
import { state } from '../../state'
import { esc } from '../../ui'
import { renderKeybindsTab } from '../keybinds'
import { renderRemapNote, renderRemapRow } from '../remap'
import { renderLauncherRows } from '../settings-launcher-rows'
import { renderPresetRow, consoleField, renderConsoleProfileControl } from './presets'
import type { Section } from './sections'

function renderAppearanceSection(): string {
  const active = detectActivePreset(state.config.theme)
  const custom = hasCustomTokenOverrides(state.config.theme)
  const preset = getPreset(active)
  const resolved = resolveEffectiveTokens(state.config.theme)
  const chips = STG_PRESETS.map(p => {
    const pressed = p.id === active && !custom
    return `<button type="button" class="theme-chip" data-preset="${p.id}" aria-pressed="${pressed}" title="${esc(p.name)} · ${p.end ? esc(p.tagline) : tx(p.tagline)}">
      <span class="theme-chip-dots" aria-hidden="true">
        <span style="background:${p.tokens.bg}"></span>
        <span style="background:${p.tokens.surface}"></span>
        <span style="background:${p.tokens.accent}"></span>
      </span>
      <span class="theme-chip-name">${esc(p.name)}</span>
    </button>`
  }).join('')

  const currentLang = state.config.language
  const langSelectHtml = `
    <div class="select-wrap">
      <select id="launcher-language" class="select-native" data-launcher-language="1">
        ${LAUNCHER_LANGUAGES.map(([code, label]) => `<option value="${esc(code)}"${currentLang === code ? ' selected' : ''}>${esc(code === 'auto' ? t(label) : label)}</option>`).join('')}
      </select>
      <span class="select-chevron">${icons.chevron}</span>
    </div>`

  return `
    <div class="adv-section">
      <h3 class="adv-section-title">${esc(t('Appearance'))}</h3>
      <div class="flat-rows">
        <div class="setting-row" data-row-key="language">
          <div class="setting-info">
            <div class="setting-label-row">
              <label class="setting-label" for="launcher-language">${esc(t('Launcher Language'))}</label>
            </div>
          </div>
          <div class="setting-control-cell wide">${langSelectHtml}</div>
        </div>
        <div class="setting-row" data-row-key="uiScale">
          <div class="setting-info">
            <div class="setting-label-row">
              <span class="setting-label">${esc(t('Interface size'))}</span>
            </div>
          </div>
          <div class="setting-control-cell">${renderUiScaleControl()}</div>
        </div>
        <div class="setting-row" data-row-key="theme">
          <div class="setting-info">
            <div class="setting-label-row">
              <span class="setting-label">${esc(t('Color Theme'))}</span>
            </div>
          </div>
          <div class="setting-control-cell">
            <div class="theme-presets-inline" role="group" aria-label="${tx('Color Theme')}">${chips}</div>
          </div>
        </div>
        <div class="setting-row" data-row-key="palette">
          <div class="setting-info">
            <div class="setting-label-row">
              <span class="setting-label">${esc(t('Palette Studio'))}</span>
            </div>
          </div>
          <div class="setting-control-cell">
            <button type="button" class="palette-trigger" id="palette-trigger"
              data-action="open-palette" aria-haspopup="dialog" aria-expanded="${state.paletteOpen}" aria-controls="palette-drawer">
              <span class="swatch-trio" id="palette-trigger-swatches" aria-hidden="true">
                ${[resolved.bg, resolved.surface, resolved.accent].map(c => `<span class="swatch-dot" style="background:${c}"></span>`).join('')}
              </span>
              <span id="palette-trigger-name">${esc(custom || !STG_PRESETS.includes(preset) ? 'Custom' : preset.name)}</span>
            </button>
          </div>
        </div>
      </div>
    </div>`
}

function fields(keys: string[], filtering = false): string {
  return `<div class="flat-rows">${keys.map(key => {
    if (key === 'rain_fix' && settingValue(key) === 'default') return ''
    // The launcher never sets the light details for a Linux runner.
    if (key === 'gpuCrashAuto' && state.boot?.platform?.profile === false) return ''
    if (!filtering) {
      if (hdrSliderFields.includes(key) && settingValue('hdr') !== 'on') return ''
      if (key === 'panel_scale' && ['default', 'off'].includes(settingValue('perf_overlay'))) return ''
      if (key === 'useMfgUnlocker' && !unlockerRelevant()) return ''
    }
    if (key.startsWith('pad:')) {
      const action = padActionOf(key)
      return action && state.definitions.has(remapFieldsOf(action.set ?? 'foot')[0]) ? renderRemapRow(key) : ''
    }
    switch (key) {
      case 'preset': return renderPresetRow()
      case 'console': return renderLaunchFieldRow(consoleField, renderConsoleProfileControl())
      case 'experimental': return renderSubviewLink('experimental')
      case 'buttons': return renderSubviewLink('buttons')
      case 'shaderReplace': return renderPathSettingRow('shaderReplace')
      case 'driverProfile': return state.boot?.platform?.profile !== false && isNvidiaGpu() ? `<div class="setting-row" data-row-key="driverProfile">
        <div class="setting-info">
          <div class="setting-label-row">
            <span class="setting-label">${tx('NVIDIA Driver Shader Profile')}</span>
          </div>
          <p class="setting-desc">${tx('Changes NVIDIA driver settings. May ask for administrator approval.')}</p>
        </div>
        <div class="setting-control-cell">
          <button type="button" class="btn sm" data-process="profile">${icons.spark}<span>${tx('Apply NV Profile')}</span></button>
        </div>
      </div>` : ''
      default: return renderFieldByKey(key)
    }
  }).join('')}</div>`
}

function group(label: string, contents: string): string {
  return `<div class="adv-section"><h3 class="adv-section-title">${tx(label)}</h3>${contents}</div>`
}

export function renderSection(section: Section, filtering: boolean): string {
  switch (section.id) {
    case 'controls':
      return renderKeybindsTab(false) + groups.controls!.slice(3).map(([label, keys]) => group(label, fields(keys, filtering))).join('')
    case 'keybinds':
      return renderKeybindsTab()
    case 'buttons':
      return controllerGroups.map(({ label, keys, note }, at) =>
        group(label, (at === 0 && !filtering ? renderRemapNote() : '') +
          (note && !filtering ? `<div class="remap-note"><p class="setting-desc">${tx(note)}</p></div>` : '') +
          fields(keys, filtering))).join('')
    case 'launcher':
      return renderAppearanceSection() +
        group('Behavior', fields(['autoMinimize', 'autoRuntimes']) + renderLauncherRows() + renderSubviewLink('version')) +
        group('Folders', gameTabPathKeys.map(renderPathSettingRow).join('')) +
        (state.boot?.platform?.runnerChoices.length ? renderPins() : '')
    case 'version':
      return filtering ? '' : `<div class="version-view">
        <div class="about-brand"><img src="/stg-small.png" alt="StG"><strong>Engine</strong></div><h2>About &amp; Credits</h2>
        <p><strong>StG Engine ${stgVersion}</strong> · Build ${esc(state.boot.stgBuild ?? 'development')}<br>
        Independently maintained by the StG community.</p>
        <h3>StG Engine development</h3>
        <dl class="stg-project-credits">
          <div><dt>Project Lead</dt><dd>${esc(stgCredits.creator)}</dd></div>
          <div><dt>Development &amp; Maintenance</dt><dd>${esc(stgCredits.maintenance)}</dd></div>
        </dl>
        <h3>Upstream acknowledgements</h3>
        <div class="stg-credits">
          <span>Original VODKA · SKUZA &amp; contributors</span>
          <button type="button" class="btn sm" data-action="open-link" data-link="credit-continued">VODKA Continued · ClemEsBot1 &amp; contributors</button>
          <button type="button" class="btn sm" data-action="open-link" data-link="credit-vise">VISE · letilav0 &amp; contributors</button>
          <button type="button" class="btn sm" data-action="open-link" data-link="credit-kerosene">Kerosene · ACDevkit &amp; contributors</button>
          <button type="button" class="btn sm" data-action="open-link" data-link="credit-shadder">SHADDER · shadder6 &amp; contributors</button>
          <button type="button" class="btn sm" data-action="open-link" data-link="credit-lmb">Larp More Better · Research reference only</button>
        </div>
        <p>Built on VODKA, with launcher inspiration from SHADDER. Thanks to the ViceHook, RPC and Achievements developers.</p>
        <p>GNU GPL version 3 or later, without warranty. See LICENSE. Corresponding source includes the matching StG revision and build scripts. Request it from the distributor of your copy.</p>
        <p>Third-party notices include libdeflate (MIT), Opus (BSD-style) and overlay fonts (SIL Open Font License). See third-party and crates/larp-overlay/assets/OFL.txt in the source. Mods retain their own licences.</p>
      </div>`
    case 'experimental': {
      const count = experimentalOverrides().length
      return `<div class="experimental-warning" role="note">
          <strong>${tx('Untested engine settings')}</strong>
          ${tx('Untested on PC. May cause rendering errors.')}
          ${count ? `<span>${tx('{0} experimental overrides active', count)}</span>
            <button type="button" class="btn sm" data-action="reset-experimental">${tx('Reset')}</button>` : ''}
        </div>` + advancedGroups.map(label => {
          const keys = section.keys.filter(key => advancedGroup(state.definitions.get(key)!) === label)
          return keys.length ? group(label, fields(keys)) : ''
        }).join('')
    }
    case 'graphics':
      // Presets sit above the list. Search still finds them as a row.
      if (!filtering) return fields(['console']) +
        groups.graphics!.slice(1).map(([label, keys]) => group(label, fields(keys))).join('')
    // falls through
    default:
      return groups[section.id]!.map(([label, keys]) => group(label, fields(keys, filtering))).join('')
  }
}
