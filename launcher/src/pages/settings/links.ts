import { stgVersion } from '../../release'
import { icons } from '../../controls'
import { tx } from '../../render'

import { settingCopy } from './copy'

export function renderSubviewLink(key: 'keybinds' | 'buttons' | 'experimental' | 'version'): string {
  return `<div class="setting-row" data-row-key="${key}">
    <div class="setting-info"><span class="setting-label">${key === 'version' ? 'About &amp; Credits' : tx(settingCopy[key].label)}</span></div>
    <div class="setting-control-cell">
      <button class="sub-link" data-settings-tab="${key}" aria-label="${key === 'version' ? 'About &amp; Credits' : tx(settingCopy[key].label)}">
        <span id="summary-${key}">${key === 'version' ? stgVersion : ''}</span>${icons.chevron}
      </button>
    </div></div>`
}
