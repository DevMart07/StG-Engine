import type { BackendPresetId, PresetId, Theme, Values } from './types'

export interface ThemeTokenMeta {
  key: string
  label: string
  group: 'core' | 'detail'
}

export interface PalettePreset {
  id: PresetId
  backendPreset: BackendPresetId
  name: string
  tagline: string
  end?: string
  scheme: 'dark' | 'light'
  tokens: Record<string, string>
}

export const THEME_TOKENS: ThemeTokenMeta[] = [
  { key: 'bg', label: 'Base', group: 'core' },
  { key: 'surface', label: 'Surface', group: 'core' },
  { key: 'fg', label: 'Text', group: 'core' },
  { key: 'accent', label: 'Accent', group: 'core' },
  { key: 'bg-elevated', label: 'Panel', group: 'detail' },
  { key: 'surface-hover', label: 'Surface Hover', group: 'detail' },
  { key: 'border', label: 'Hairline', group: 'detail' },
  { key: 'border-strong', label: 'Strong Border', group: 'detail' },
  { key: 'fg-muted', label: 'Muted Text', group: 'detail' },
  { key: 'fg-subtle', label: 'Subtle Text', group: 'detail' },
  { key: 'accent-fg', label: 'Accent Text', group: 'detail' },
  { key: 'ok', label: 'Ready / OK', group: 'detail' },
  { key: 'warn', label: 'Caution', group: 'detail' },
  { key: 'danger', label: 'Error', group: 'detail' },
]

export const CORE_TOKEN_KEYS = ['bg', 'surface', 'fg', 'accent'] as const

export const PALETTE_PRESETS: PalettePreset[] = [
  {
    id: 'ember',
    backendPreset: 'ember',
    name: 'StG Engine',
    tagline: 'Midnight blue, violet and neon pink',
    scheme: 'dark',
    tokens: {
      bg: '#080b12',
      'bg-elevated': '#131925',
      surface: '#1a2233',
      'surface-hover': '#232f48',
      border: '#263149',
      'border-strong': '#465875',
      fg: '#f1f5ff',
      'fg-muted': '#b2bfd6',
      'fg-subtle': '#98a8c3',
      accent: '#4cd8ff',
      'accent-fg': '#060b19',
      ok: '#56dfbf',
      warn: '#fbbf24',
      danger: '#f87171',
    },
  },
  {
    id: 'obsidian',
    backendPreset: 'obsidian',
    name: 'Obsidian',
    tagline: 'Deep matte black',
    scheme: 'dark',
    tokens: {
      bg: '#0c0c0c',
      'bg-elevated': '#121212',
      surface: '#181818',
      'surface-hover': '#222222',
      border: '#262626',
      'border-strong': '#3e3e3e',
      fg: '#f2f2f2',
      'fg-muted': '#a3a3a3',
      'fg-subtle': '#6e6e6e',
      accent: '#f5f5f5',
      'accent-fg': '#0c0c0c',
      ok: '#7fa68a',
      warn: '#bfa06c',
      danger: '#bf7575',
    },
  },
  {
    id: 'paper',
    backendPreset: 'paper',
    name: 'Paper',
    tagline: 'Warm editorial white',
    scheme: 'light',
    tokens: {
      bg: '#f7f6f3',
      'bg-elevated': '#fdfdfc',
      surface: '#efede8',
      'surface-hover': '#e5e2db',
      border: '#dedbd4',
      'border-strong': '#b5b0a6',
      fg: '#141413',
      'fg-muted': '#52504c',
      'fg-subtle': '#827f78',
      accent: '#141413',
      'accent-fg': '#fdfdfc',
      ok: '#3f6b4b',
      warn: '#7e5b20',
      danger: '#943d3d',
    },
  },
  {
    id: 'vice',
    backendPreset: 'vice',
    name: 'Vice',
    tagline: 'Midnight plum & sunset pink',
    scheme: 'dark',
    tokens: {
      bg: '#0b0714',
      'bg-elevated': '#140d21',
      surface: '#1d132e',
      'surface-hover': '#291c40',
      border: '#32224c',
      'border-strong': '#5a3880',
      fg: '#fff6fb',
      'fg-muted': '#c4b1d8',
      'fg-subtle': '#8771a1',
      accent: '#ff4d8d',
      'accent-fg': '#160510',
      ok: '#2ee6c5',
      warn: '#ffb454',
      danger: '#ff5c6c',
    },
  },
  {
    id: 'ocean',
    backendPreset: 'ocean',
    name: 'Ocean',
    tagline: 'Deep navy & neon aqua',
    scheme: 'dark',
    tokens: {
      bg: '#06111a',
      'bg-elevated': '#0b1b29',
      surface: '#112638',
      'surface-hover': '#19354d',
      border: '#1f3f59',
      'border-strong': '#32688f',
      fg: '#eef9ff',
      'fg-muted': '#9dc3d8',
      'fg-subtle': '#6289a1',
      accent: '#18e0d0',
      'accent-fg': '#04151a',
      ok: '#3ef0a8',
      warn: '#ffc266',
      danger: '#ff667a',
    },
  },
  {
    id: 'leonida',
    backendPreset: 'leonida',
    name: 'Leonida',
    tagline: 'Tropical dusk & amber gold',
    scheme: 'dark',
    tokens: {
      bg: '#120a0d',
      'bg-elevated': '#1c1015',
      surface: '#28171e',
      'surface-hover': '#362029',
      border: '#472a36',
      'border-strong': '#754356',
      fg: '#fff5ee',
      'fg-muted': '#d1aeb9',
      'fg-subtle': '#966e7b',
      accent: '#ff9442',
      'accent-fg': '#1a0a04',
      ok: '#34e0b8',
      warn: '#ffd166',
      danger: '#ff4f79',
    },
  },
]

// Preserve saved palettes and their overrides without offering them in either picker.
const LEGACY_PRESETS: PalettePreset[] = [
  {
    id: 'zinc',
    backendPreset: 'zinc',
    name: 'Zinc',
    tagline: 'Cool neutral dark',
    scheme: 'dark',
    tokens: {
      bg: '#18181b',
      'bg-elevated': '#1f1f23',
      surface: '#27272c',
      'surface-hover': '#313138',
      border: '#32323a',
      'border-strong': '#4d4d59',
      fg: '#f4f4f6',
      'fg-muted': '#a1a1aa',
      'fg-subtle': '#71717a',
      accent: '#f4f4f6',
      'accent-fg': '#18181b',
      ok: '#7ea68d',
      warn: '#c2a46e',
      danger: '#c67d81',
    },
  },
  {
    id: 'chalk',
    backendPreset: 'chalk',
    name: 'Chalk',
    tagline: 'Crisp studio gray',
    scheme: 'light',
    tokens: {
      bg: '#e6e6e4',
      'bg-elevated': '#f0f0ee',
      surface: '#dcdcd9',
      'surface-hover': '#d0d0cc',
      border: '#c4c4c0',
      'border-strong': '#92928d',
      fg: '#171717',
      'fg-muted': '#4a4a48',
      'fg-subtle': '#72726f',
      accent: '#1a1a1a',
      'accent-fg': '#f5f5f3',
      ok: '#386144',
      warn: '#755318',
      danger: '#8c3838',
    },
  },
  {
    id: 'ink',
    backendPreset: 'obsidian',
    name: 'Ink',
    tagline: 'Pure high-contrast B&W',
    scheme: 'dark',
    tokens: {
      bg: '#000000',
      'bg-elevated': '#080808',
      surface: '#111111',
      'surface-hover': '#1d1d1d',
      border: '#2c2c2c',
      'border-strong': '#686868',
      fg: '#ffffff',
      'fg-muted': '#c2c2c2',
      'fg-subtle': '#808080',
      accent: '#ffffff',
      'accent-fg': '#000000',
      ok: '#ffffff',
      warn: '#b8b8b8',
      danger: '#ffffff',
    },
  },
]


// Preserve the on-disk and overlay ABI. Named StG palettes travel as the existing
// preset + all fourteen colour overrides. Edited colours always win.
function studio(id: PresetId, backendPreset: BackendPresetId, hex: string, end: string): PalettePreset {
  const scheme = id === 'light' ? 'light' : 'dark'
  const base = scheme === 'light' ? PALETTE_PRESETS[2] : PALETTE_PRESETS[0]
  const tokens = { ...base.tokens }
  if (scheme === 'dark') tokens.danger = '#ffabb2'
  hex.split(' ').forEach((value,i) => {
    const key = ['bg','bg-elevated','surface','surface-hover','border','border-strong','fg','fg-muted','fg-subtle','accent','accent-fg'][i]
    tokens[key] = '#' + value
  })
  return { id, backendPreset, scheme, tokens, name: id[0].toUpperCase()+id.slice(1), tagline: tokens.accent.toUpperCase(), end: '#'+end }
}
export const STG_PRESETS: PalettePreset[] = [
  { ...PALETTE_PRESETS[0], name: 'StG Signature' },
  studio('midnight', 'obsidian', '070f22 0d1a32 142441 1d3354 293d60 54729c f2f6ff baccdf 9eafcd 72bcff 03162c', '487eff'),
  studio('crimson', 'vice', '110d12 1b151c 261c24 382632 4a2937 8e5561 fff5f5 e8bec8 c599a8 ff657c 280710', 'ff3455'),
  studio('emerald', 'ocean', '061511 0b201a 103026 183e34 205343 387b67 effff7 b7dcca 93bdab 47ecac 00271a', '24c6be'),
  studio('arctic', 'zinc', '111a26 1c2938 233344 304355 3f5265 668097 f3fbff c5dcef abc1d7 98e4ff 092030', 'e3efff'),
  studio('sunset', 'leonida', '1c0c24 28152f 391e3f 48234e 602f57 a36186 fff4fa ecc6df dba8c7 ffa565 290e26', 'ff5397'),
  studio('royal', 'obsidian', '110d22 1f1737 2d2149 3e3162 52407c 7863ad f9f4ff d7caf2 b49cd9 cdb0ff 1e103d', '9666ff'),
  studio('monochrome', 'obsidian', '030303 101010 1b1b1b 2c2c2c 383838 696969 ffffff d3d3d3 acacac ffffff 090909', 'afafaf'),
  studio('light', 'paper', 'eef3fa ffffff e6edf8 d9e5f6 c1d1e4 8197b3 101a29 354864 546786 184dbe ffffff', '7233b7'),
]
const ALL_PRESETS = [...STG_PRESETS, ...PALETTE_PRESETS.slice(1), ...LEGACY_PRESETS]

const HEX_RE = /^#[\da-f]{6}$/i

export function isValidHex(value: string): boolean {
  return HEX_RE.test(value.trim())
}

export function normalizeHex(value: string): string {
  return value.trim().toLowerCase()
}

export function getPreset(id: PresetId): PalettePreset {
  return ALL_PRESETS.find(preset => preset.id === id) ?? PALETTE_PRESETS[0]
}

const INK_PRESET = getPreset('ink')

function matchesPresetColors(colors: Values, preset: PalettePreset): boolean {
  return THEME_TOKENS.every(({ key }) => {
    const actual = colors[key]
    return typeof actual === 'string' && actual.toLowerCase() === preset.tokens[key].toLowerCase()
  })
}

export function detectActivePreset(theme: Theme): PresetId {
  const match = STG_PRESETS.find(p => p.end && p.backendPreset === theme.preset && matchesPresetColors(theme.colors,p))
  if (match) return match.id
  if (theme.preset === 'obsidian' && matchesPresetColors(theme.colors, INK_PRESET)) {
    return 'ink'
  }
  const found = ALL_PRESETS.find(
    preset => !preset.end && preset.id !== 'ink' && preset.backendPreset === theme.preset,
  )
  return found ? found.id : 'ember'
}

export function hasCustomTokenOverrides(theme: Theme): boolean {
  const active = detectActivePreset(theme)
  if (active === 'ink' || getPreset(active).end) return false
  return Object.keys(theme.colors).length > 0
}

export function buildThemeForPreset(id: PresetId): Theme {
  const preset = getPreset(id)
  if (id === 'ink' || preset.end) {
    return {
      preset: preset.backendPreset,
      colors: { ...preset.tokens },
    }
  }
  return {
    preset: preset.backendPreset,
    colors: {},
  }
}

export function resolveEffectiveTokens(theme: Theme): Record<string, string> {
  const active = detectActivePreset(theme)
  const base = getPreset(active).tokens
  const resolved: Record<string, string> = { ...base }
  for (const { key } of THEME_TOKENS) {
    const override = theme.colors[key]
    if (override && isValidHex(override)) {
      resolved[key] = normalizeHex(override)
    }
  }
  return resolved
}

export function contrastInkForHex(hex: string): string {
  const clean = hex.replace('#', '')
  const r = Number.parseInt(clean.slice(0, 2), 16)
  const g = Number.parseInt(clean.slice(2, 4), 16)
  const b = Number.parseInt(clean.slice(4, 6), 16)
  const luminance = (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255
  return luminance > 0.54 ? '#0c0c0c' : '#ffffff'
}

export function applyThemeToDocument(theme: Theme): void {
  const root = document.documentElement
  const active = detectActivePreset(theme)
  root.dataset.theme = active
  const preset = getPreset(active)
  root.style.colorScheme = preset.scheme
  root.dataset.signature = String(active === 'ember' && !hasCustomTokenOverrides(theme))
  root.style.setProperty('--beam-end', preset.end ?? 'var(--accent)')
  const resolved = resolveEffectiveTokens(theme)
  for (const { key } of THEME_TOKENS) {
    const custom = theme.colors[key]
    if (custom && isValidHex(custom)) {
      root.style.setProperty('--' + key, normalizeHex(custom))
    } else if (active === 'ink') {
      root.style.setProperty('--' + key, resolved[key])
    } else {
      root.style.removeProperty('--' + key)
    }
  }
}

export function formatCssTokensSnippet(theme: Theme): string {
  const active = getPreset(detectActivePreset(theme))
  const resolved = resolveEffectiveTokens(theme)
  const lines = THEME_TOKENS.map(({ key }) => `  --${key}: ${resolved[key]};`)
  return `/* StG Engine Launcher — ${active.id === 'ember' ? 'StG Engine' : active.name} Palette */\n:root {\n  color-scheme: ${active.scheme};\n${lines.join('\n')}\n}\n`
}
