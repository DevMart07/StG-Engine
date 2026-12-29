import { version } from '../src-tauri/tauri.conf.json'
export const stgVersion = version
export const bannerVersion = version.replace('-', ' / ').toUpperCase()

export const stgCredits = {
  creator: 'Mart',
  maintenance: 'StG Engine / StG Community',
} as const
