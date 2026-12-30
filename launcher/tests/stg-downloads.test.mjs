import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { stripTypeScriptTypes } from 'node:module'
import vm from 'node:vm'

const source = stripTypeScriptTypes(readFileSync(new URL('../src/downloads.ts', import.meta.url), 'utf8')
  .replace(/^import .*$/gm, '').replace(/^export /gm, ''))
const vise = { id: 'vise', latest: '0.9.8', installed: '0.7.1', update_version: '0.9.7',
  channel: 'stable', status: '0.9.8 is check-only.', actions: ['update'], manual: false }
const kerosene = { id: 'kerosene', latest: '0.14.5-alpha', installed: '0.14.2-alpha',
  update_version: '0.14.5-alpha', channel: 'alpha', status: '', actions: ['update'], manual: false }

function fixture(providers, failure) {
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
    window: { addEventListener() {}, confirm() { return true } },
    localStorage: { getItem() { return null }, setItem() {} }, state: { tab: 'Mods' },
    startup: { busy: false, providers, channel: '' }, eventName: 'updates', stgVersion: 'test',
    modTitle: id => ({ vise: 'VISE', kerosene: 'Kerosene' }[id] ?? id),
    Channel: class {}, esc: String, preferences: () => ({}), blocked: () => false,
    refreshMods: async () => {},
    async invoke(name, args) {
      if (name === 'catalog_inventory') return []
      if (name === 'provider_check') return providers
      if (name === 'provider_apply') {
        seen.push([args.id, args.action, args.version])
        if (args.id === failure) throw Error('Package failed SHA-256 verification')
        return 'Verified'
      }
      throw Error(name)
    },
  })
  vm.runInContext(source + '\ndownloads(true)', context)
  const click = dataset => dialog.onclick({ target: { closest() { return { dataset } } } })
  return { dialog, seen, click }
}

test('Mods shows check-only reason and sends the reviewed tag for an individual update', async () => {
  const { dialog, seen, click } = fixture([vise])
  const html = dialog.querySelector('#official').innerHTML
  assert.match(html, /0\.9\.8 is check-only/)
  assert.match(html, /Update to 0\.9\.7/)
  assert.equal(dialog.querySelector('[data-do="all"]').disabled, false)
  await click({ do: 'provider', index: '0', action: 'update' })
  assert.deepEqual(seen, [['vise', 'update', '0.9.7']])
})

test('Update All checks the next transaction after an unrelated failure', async () => {
  const { dialog, seen, click } = fixture([vise, kerosene], 'vise')
  await click({ do: 'all' })
  assert.deepEqual(seen, [['vise', 'update', '0.9.7'], ['kerosene', 'update', '0.14.5-alpha']])
  assert.match(dialog.querySelector('output').textContent, /VISE 0\.9\.7 · Failed.*SHA-256/)
  assert.match(dialog.querySelector('output').textContent, /Kerosene 0\.14\.5-alpha · Verified/)
  assert.equal(dialog.querySelector('[data-do="all"]').disabled, false)
})

test('Update All is disabled when the release is available to check only', () => {
  const { dialog } = fixture([{ ...vise, update_version: '', actions: [] }])
  assert.equal(dialog.querySelector('[data-do="all"]').disabled, true)
  assert.doesNotMatch(dialog.querySelector('#official').innerHTML, /Update to/)
})
