import { stgCredits, stgVersion } from './release'
import { state } from './state'
import { esc } from './ui'

const upstream = [
  ['continued', 'VODKA Continued', 'ClemEsBot1 and contributors'],
  ['vise', 'VISE', 'letilav0 and contributors'],
  ['kerosene', 'Kerosene', 'ACDevkit and contributors'],
  ['shadder', 'SHADDER', 'shadder6 and contributors'],
  ['lmb', 'Larp More Better', 'Research reference'],
]

export function renderCredits(): string {
  return '<div class="hub-credits">' +
    '<article class="hub-card credit-identity"><div class="about-brand"><img src="/stg-small.png" alt="StG"><strong>Engine</strong></div>' +
    '<p>StG Engine ' + stgVersion + ' · Build ' + esc(state.boot.stgBuild ?? 'development') + '</p></article>' +
    '<section class="hub-card"><h2>StG Engine team</h2><dl class="credit-people">' +
    '<div><dt>Project Lead</dt><dd>' + esc(stgCredits.creator) + '</dd></div>' +
    '<div><dt>Development and maintenance</dt><dd>' + esc(stgCredits.maintenance) + '</dd></div></dl></section>' +
    '<section class="hub-card"><h2>Upstream projects</h2><ul class="credit-projects">' +
    '<li><strong>Original VODKA</strong><small>SKUZA and contributors</small></li>' +
    upstream.map(([id, name, authors]) => '<li><button type="button" class="link-btn" data-action="open-link" data-link="credit-' + id + '">' +
      name + '</button><small>' + authors + '</small></li>').join('') + '</ul>' +
    '<p>Thanks to the ViceHook, RPC and Achievements developers.</p></section>' +
    '<section class="hub-card credit-legal"><h2>Licenses</h2>' +
    '<p>GNU GPL version 3 or later, without warranty. See LICENSE. Corresponding source includes the matching StG revision and build scripts. Request it from the distributor of your copy.</p>' +
    '<p>Third-party notices include libdeflate (MIT), Opus (BSD-style) and overlay fonts (SIL Open Font License). See third-party and crates/larp-overlay/assets/OFL.txt in the source. Mods retain their own licenses.</p></section></div>'
}
