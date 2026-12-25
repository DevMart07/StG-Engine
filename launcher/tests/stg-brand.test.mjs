import assert from 'node:assert/strict'
import { readdirSync, readFileSync } from 'node:fs'
import test from 'node:test'
import { displayBrand, t } from '../src/i18n.ts'

test('StG labels cover setup, core selection and translated UI copy', async () => {
  const dir = new URL('../src/locales/', import.meta.url)
  for (const file of readdirSync(dir).filter(name => name.endsWith('.ts'))) {
    const catalog = (await import(new URL(file, dir))).default
    for (const value of Object.values(catalog)) assert.doesNotMatch(displayBrand(value), /VODKA/, file)
  }
  assert.equal(t('Set up VODKA'), 'Set up StG Engine')
  assert.equal(t('VODKA core'), 'StG Engine core')
  assert.equal(displayBrand('VODKA: C:\\VODKA\\vodka.exe'), 'StG Engine: C:\\VODKA\\vodka.exe')
  assert.equal(displayBrand('vodka-launcher.exe vodka-win64.zip'), 'vodka-launcher.exe vodka-win64.zip')
})

test('Windows launcher identity is distinct from the runtime protocol version', () => {
  const config = JSON.parse(readFileSync(new URL('../src-tauri/tauri.conf.json', import.meta.url)))
  assert.equal(config.app.windows[0].title, 'StG Engine 0.1.0-dev.14.2')
  assert.equal(config.productName, 'StG Engine 0.1.0-dev.14.2')
  assert.equal(config.version, '0.1.0-dev.14.2')
  assert.notEqual(config.version, JSON.parse(readFileSync(new URL('../package.json', import.meta.url))).version)
  assert.ok(readFileSync(new URL('../../branding/StG-Windows.rc', import.meta.url), 'utf8').includes('"ProductVersion", "' + '0.1.0-dev.14.3' + '\\0"'))
})
