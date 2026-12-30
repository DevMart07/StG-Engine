import assert from 'node:assert/strict'
import test from 'node:test'
import { runInNewContext } from 'node:vm'
import { launcherScript, statements } from './launcher-source.mjs'

test('Controls previews physical button equivalents without selecting a device for Auto', () => {
  const render = statements.find(s => s.name?.text === 'renderKeybindsTab')
  const helpers = render.body.statements.filter(s => ['padGlyph', 'padPreview'].includes(s.name?.text))
  const context = { tx: String }
  runInNewContext(launcherScript(helpers.map(s => s.getText()).join('\n')), context)
  const ps = context.padPreview('playstation')
  for (const name of ['Cross', 'Circle', 'Square', 'Triangle']) assert.ok(ps.includes(`aria-label="${name}"`))
  for (const key of ['L1','L2','R1','R2','L3','R3']) assert.ok(ps.includes(`>${key}<`))
  const xbox = context.padPreview('xbox')
  for (const key of ['A','B','X','Y','LB','LT','RB','RT','LS','RS']) assert.ok(xbox.includes(`>${key}<`))
  assert.equal(context.padPreview('auto'), ps + xbox)
  assert.equal(context.padPreview('keys'), '')
  assert.equal(context.padGlyph('LS Left', 'playstation'), 'LS Left')
  assert.equal(context.padGlyph('A', 'auto'), 'A')
})
