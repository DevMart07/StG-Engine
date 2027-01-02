import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { stripTypeScriptTypes } from 'node:module'
import vm from 'node:vm'

const source = stripTypeScriptTypes(readFileSync(new URL('../src/downloads.ts', import.meta.url), 'utf8')
  .replace(/^import .*$/gm, '').replace(/^export /gm, ''))
const statusSource = readFileSync(new URL('../src/startup-updates.ts', import.meta.url), 'utf8')
  .split('const retryTag')[1].split('export function blocked')[0]
const statusHelpers = stripTypeScriptTypes('const retryTag' + statusSource.replaceAll('export ', ''))
const vise = { id: 'vise', latest: '0.9.8', installed: '0.7.1', update_version: '0.9.8',
  channel: 'stable', status: 'Official release.', actions: ['update'], manual: false }
const kerosene = { id: 'kerosene', latest: '0.14.5-alpha', installed: '0.14.2-alpha',
  update_version: '0.14.5-alpha', channel: 'alpha', status: '', actions: ['update'], manual: false }

function fixture(providers, failure, options = {}) {
  const seen = []
  const child = () => ({
    disabled: false, hidden: false, dataset: {}, addEventListener() {}, setAttribute() {},
    removeAttribute() {}, contains() { return false }, showModal() {}, remove() {},
    querySelector(selector) {
      if (!this.children) this.children = new Map()
      if (!this.children.has(selector)) this.children.set(selector, child())
      return this.children.get(selector)
    },
    querySelectorAll() { return [] },
  })
  const dialog = child()
  dialog.isConnected = true
  const context = vm.createContext({
    document: { querySelector() { return null }, createElement() { return dialog }, body: { append() {} } },
    window: { addEventListener() {}, clearTimeout() {}, setTimeout() {}, confirm() { return true } },
    localStorage: { getItem() { return null }, setItem() {} }, state: { tab: 'Mods' },
    startup: { busy: false, providers, channel: '', message: '', ...options.startup }, eventName: 'updates', stgVersion: 'test',
    updateError: String, modTitle: id => ({ vise: 'VISE', kerosene: 'Kerosene' }[id] ?? id),
    Channel: class {}, esc: String, preferences: () => ({}), blocked: () => false,
    refreshMods: async () => {},
    async invoke(name, args) {
      if (name === 'catalog_inventory') return []
      if (name === 'catalog_check') return { items: [] }
      if (name === 'provider_check') return options.checked ?? providers
      if (name === 'provider_apply') {
        seen.push([args.id, args.action, args.version])
        if (args.id === failure) throw Error('Package failed SHA-256 verification')
        return 'Verified'
      }
      throw Error(name)
    },
  })
  vm.runInContext(statusHelpers + source + '\ndownloads(true)', context)
  const click = dataset => dialog.onclick({ target: { closest() { return { dataset } } } })
  return { dialog, seen, click, state: context.startup }
}

test('Mods sends the official latest tag for an individual update', async () => {
  const { dialog, seen, click } = fixture([vise])
  const html = dialog.querySelector('#official').innerHTML
  assert.match(html, /Official release/)
  assert.match(html, /Update to 0\.9\.8/)
  assert.equal(dialog.querySelector('[data-do="all"]').disabled, false)
  await click({ do: 'provider', index: '0', action: 'update' })
  assert.deepEqual(seen, [['vise', 'update', '0.9.8']])
})

test('Update All checks the next transaction after an unrelated failure', async () => {
  const { dialog, seen, click } = fixture([vise, kerosene], 'vise')
  await click({ do: 'all' })
  assert.deepEqual(seen, [['vise', 'update', '0.9.8'], ['kerosene', 'update', '0.14.5-alpha']])
  assert.match(dialog.querySelector('output').textContent, /VISE 0\.9\.8 · Failed.*SHA-256/)
  assert.match(dialog.querySelector('output').textContent, /Kerosene 0\.14\.5-alpha · Verified/)
  assert.equal(dialog.querySelector('[data-do="all"]').disabled, false)
})

test('Update All is disabled when the release is available to check only', () => {
  const { dialog } = fixture([{ ...vise, update_version: '', actions: [] }])
  assert.equal(dialog.querySelector('[data-do="all"]').disabled, true)
  assert.doesNotMatch(dialog.querySelector('#official').innerHTML, /Update to/)
})

test('successful component retry clears the previous component message and keeps an active engine limit', async () => {
  const future = Math.floor(Date.now() / 1000) + 600
  const limit = 'GitHub rate limit reached. [retry-until=' + future + ']'
  const { dialog, click, state } = fixture([{ ...vise, status: 'Check failed: ' + limit }], null, {
    startup: { channel: 'development', items: [], feed: limit, message: limit, messageSource: 'components' },
    checked: [vise],
  })
  await click({ do: 'mod-check' })
  assert.doesNotMatch(dialog.querySelector('#official').innerHTML, /rate limit/)
  assert.match(dialog.querySelector('#feed-status').textContent, /rate limit/)
  assert.equal(state.message, '')
  await click({ do: 'check' })
  assert.doesNotMatch(dialog.querySelector('#feed-status').textContent, /rate limit/)
  assert.equal(dialog.querySelector('#feed-status').textContent,'No packages for this channel.')
})