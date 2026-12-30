import { stgCredits, stgVersion } from './release'
import { state } from './state'
import { esc } from './ui'

const upstream = [
  ['continued', 'VODKA Continued', 'ClemEsBot1 and contributors'],
  ['vise', 'VISE', 'letilav0 and contributors'],
  ['kerosene', 'Kerosene', 'ACDevkit and contributors · Uses ViceHook'],
  ['vicehook', 'ViceHook', 'Ethan Aldrich and contributors'],
  ['achievements', 'SumoNoir Achievements', 'SumoNoir and contributors · MIT code'],
  ['shadder', 'SHADDER', 'shadder6 and contributors'],
  ['lmb', 'Larp More Better', 'Research reference'],
]

export function renderCredits(): string {
  return '<div class="hub-credits">' +
    '<article class="hub-card credit-identity"><div class="about-brand"><img src="/stg-small.png" alt="StG"><strong>Engine</strong></div>' +
    '<p>StG Engine ' + stgVersion + ' · Build ' + esc(state.boot.stgBuild ?? 'development') + '</p></article>' +
    '<div class="credit-column"><section class="hub-card"><h2>StG Engine team</h2><dl class="credit-people">' +
    '<div><dt>Project Lead</dt><dd>' + esc(stgCredits.creator) + '</dd></div>' +
    '<div><dt>Development and maintenance</dt><dd>' + esc(stgCredits.maintenance) + '</dd></div></dl></section>' +
    '<section class="hub-card credit-legal"><h2>Licenses</h2>' +
    '<p>GNU GPL version 3 or later, without warranty. See LICENSE for the terms and request corresponding source from the distributor.</p>' +
    '<p>Third-party notices include SDL (zlib), libdeflate (MIT), Opus (BSD-style) and overlay fonts (SIL Open Font License). Mods retain their individual licenses.</p></section></div>' +
    '<section class="hub-card"><h2>Upstream projects</h2><ul class="credit-projects">' +
    '<li><strong>Original VODKA</strong><small>AMER, SKUZA and contributors</small></li>' +
    upstream.map(([id, name, authors]) => '<li><button type="button" class="link-btn" data-action="open-link" data-link="credit-' + id + '">' +
      name + '</button><small>' + authors + '</small></li>').join('') +
    '<li><strong>VISE RPC and VISE Performance</strong><small>Mart · StG Engine integrations</small></li></ul></section></div>'
}
