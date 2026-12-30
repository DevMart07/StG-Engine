import assert from 'node:assert/strict'
import test from 'node:test'
import { runInNewContext } from 'node:vm'
import { readFileSync } from 'node:fs'
import { launcherScript } from './launcher-source.mjs'

const source = readFileSync(new URL('../src/stg.ts', import.meta.url), 'utf8')
const script = launcherScript(source.slice(source.indexOf('export const session')).replaceAll('export ', ''))

test('recording is opt-in, independent and only offers markers during a recorded play session', async () => {
  const calls = []
  let finishResult = 'Route ended. Recovery still needs verification.'
  const marker = { dataset: { stgRoute: 'RouteStart' } }
  const toggle = { dataset: { stgTool: 'Recording' }, setAttribute() {} }
  const s = {
    config: { launch: { console: 'series-s', performanceRecording: false } },
    esc: String, el: () => null,
    document: {
      querySelector: () => toggle,
      querySelectorAll: selector => selector === '[data-stg-route]' ? [marker] : [],
    },
    saveConfig: async () => calls.push('save'),
    invoke: async (_, { action }) => { calls.push(action); return action === 'Finish' ? finishResult : 'confirmed' },
  }
  runInNewContext(script, s)
  s.syncSession()
  assert.equal(marker.disabled, true)
  assert.match(s.tools(), /Performance Recording/)
  await s.sessionClick(toggle)
  assert.equal(s.config.launch.performanceRecording, true)
  assert.equal(marker.disabled, true)
  assert.equal(runInNewContext('session.engine || session.second || session.observe || session.audit || session.card', s), false)
  s.process = { active: true, kind: 'play' }
  s.syncSession()
  assert.equal(toggle.disabled, true)
  assert.equal(marker.disabled, false)
  await s.sessionClick(marker)
  await s.sessionClick({ dataset: { stgRoute: 'Finish' } })
  assert.equal(marker.disabled, false)
  finishResult = 'Recording saved and verified. PresentMon stopped.'
  await s.sessionClick({ dataset: { stgRoute: 'Finish' } })
  assert.equal(marker.disabled, true)
  assert.deepEqual(calls, ['save','RouteStart','Finish','Finish'])
  s.process.active = false
  s.saveConfig = async () => { throw Error('disk full') }
  await assert.rejects(s.sessionClick(toggle), /disk full/)
  assert.equal(s.config.launch.performanceRecording, true)
})
