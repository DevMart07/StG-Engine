const city = new URL('../../artwork/boulevard.png', import.meta.url).href
const mark = new URL('../../../../branding/StG Logo NOBG.png', import.meta.url).href

const tiers = {
  'max-fps': { width: 40, levels: 4, saturation: 43, vignette: false, logo: false },
  performance: { width: 64, levels: 8, saturation: 68, vignette: false, logo: false },
  balanced: { width: 112, levels: 16, saturation: 83, vignette: true, logo: false },
  quality: { width: 220, levels: 12, saturation: 86, vignette: true, logo: true },
  'max-quality': { width: 320, levels: 0, saturation: 115, vignette: true, logo: true },
} as const

const load = (url: string) => new Promise<HTMLImageElement>((resolve, reject) => {
  const img = new Image()
  img.onload = () => resolve(img)
  img.onerror = reject
  img.src = url
})

let artwork: Promise<HTMLImageElement[]> | undefined
let panel: HTMLElement | undefined
let resize: ResizeObserver | undefined

function drawBanner(target: HTMLCanvasElement, scene: HTMLImageElement, logo: HTMLImageElement): void {
  const tier = tiers[target.dataset.art as keyof typeof tiers]
  const output = target.getContext('2d')
  if (!tier || !output) return

  const source = document.createElement('canvas')
  const height = 128
  const width = Math.max(160, Math.round(height * target.clientWidth / Math.max(1, target.clientHeight)))
  if (target.width !== width) target.width = width
  const factor = Math.min(1, tier.width / width)
  source.width = Math.round(width * factor)
  source.height = Math.round(height * factor)
  const draw = source.getContext('2d', { willReadFrequently: tier.levels > 0 })
  if (!draw) return
  draw.scale(factor, source.height / height)
  const cropWidth = Math.min(scene.width, scene.height * width / height)
  const cropHeight = cropWidth * height / width
  draw.filter = 'saturate(' + tier.saturation + '%)'
  draw.drawImage(scene, (scene.width - cropWidth) / 2, (scene.height - cropHeight) * .66, cropWidth, cropHeight, 0, 0, width, height)
  draw.filter = 'none'

  const shade = draw.createLinearGradient(0, 0, width, height)
  shade.addColorStop(0, 'rgba(5, 14, 33, .38)')
  shade.addColorStop(.52, tier.vignette ? 'rgba(5, 14, 33, .08)' : 'rgba(5, 14, 33, .30)')
  shade.addColorStop(1, 'rgba(17, 7, 29, .45)')
  draw.fillStyle = shade
  draw.fillRect(0, 0, width, height)

  if (tier.logo) {
    draw.shadowColor = '#040b20'
    draw.shadowBlur = 12
    // Crop only the transparent padding outside the original letter artwork.
    const logoHeight = height - 23
    const logoWidth = logoHeight * 1144 / 750
    const left = (width - logoWidth) / 2
    const top = (height - logoHeight) / 2
    if (target.dataset.art === 'quality') {
      // Soften the mark itself at card scale, independently of the backdrop.
      const preview = document.createElement('canvas')
      preview.width = 42
      preview.height = 28
      preview.getContext('2d')?.drawImage(logo, 55, 255, 1144, 750, 0, 0, 42, 28)
      draw.filter = 'blur(1.3px) contrast(.86) saturate(.78)'
      draw.drawImage(preview, left, top, logoWidth, logoHeight)
      draw.filter = 'none'
    } else {
      draw.drawImage(logo, 55, 255, 1144, 750, left, top, logoWidth, logoHeight)
    }
  } else {
    draw.font = '900 76px Arial, sans-serif'
    draw.textAlign = 'center'
    draw.textBaseline = 'middle'
    draw.lineJoin = 'round'
    draw.lineWidth = 9
    draw.strokeStyle = '#0a1427'
    draw.strokeText('StG', width / 2, height * .54)
    const type = draw.createLinearGradient(103, 27, 222, 96)
    type.addColorStop(0, '#acdcff')
    type.addColorStop(.47, '#f4f4ff')
    type.addColorStop(1, '#f196cf')
    draw.fillStyle = type
    draw.fillText('StG', width / 2, height * .54)
  }

  if (tier.levels) {
    const pixels = draw.getImageData(0, 0, source.width, source.height)
    const step = 255 / (tier.levels - 1)
    for (let i = 0; i < pixels.data.length; i++) {
      if (i % 4 !== 3) pixels.data[i] = Math.round(pixels.data[i] / step) * step
    }
    draw.putImageData(pixels, 0, 0)
  }

  output.imageSmoothingEnabled = false
  output.drawImage(source, 0, 0, width, height)
}

export function drawPresetBanners(host: HTMLElement): void {
  artwork ??= Promise.all([load(city), load(mark)])
  void artwork.then(([scene, logo]) => {
    const paint = () => {
      for (const canvas of host.querySelectorAll<HTMLCanvasElement>('.look canvas')) {
        drawBanner(canvas, scene, logo)
      }
    }
    paint()
    if (panel !== host) {
      resize?.disconnect()
      resize = new ResizeObserver(paint)
      resize.observe(host)
      panel = host
    }
  }).catch(() => { artwork = undefined })
}
