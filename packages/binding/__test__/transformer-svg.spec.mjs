import { gzipSync } from 'node:zlib'

import { promises as fs } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'

import test from 'ava'

import { Transformer } from '../index.js'

const __DIRNAME = join(fileURLToPath(import.meta.url), '..')
const ROOT_DIR = join(__DIRNAME, '..', '..', '..')

const SVG = await fs.readFile(join(ROOT_DIR, 'input-debian.svg'))

const hasDejavuSans = await fs.access('/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf').then(
  () => true,
  () => false,
)
const fontTest = hasDejavuSans && !process.env.NAPI_RS_FORCE_WASI ? test : test.skip

fontTest('SVG text uses system fonts for string and buffer input', (t) => {
  const svg =
    '<svg xmlns="http://www.w3.org/2000/svg" width="1000" height="1000"><text x="20" y="200" font-family="DejaVu Sans" font-size="150">Hello</text></svg>'
  const fromString = Transformer.fromSvg(svg).rawPixelsSync()
  const fromBuffer = Transformer.fromSvg(Buffer.from(svg)).rawPixelsSync()
  t.true(fromString.some((byte, i) => i % 4 === 3 && byte !== 0))
  t.deepEqual(fromString, fromBuffer)
})

// The issue #159 SVG render-logic regressions live in their own spec file to keep the render-correctness
// assertions isolated from the codec tests. They run on every binding — native (x86_64 + arm64) and
// wasm32-wasip1-threads alike: the from_svg() fix is platform-independent and the freshly-built wasm
// renders them correctly (verified directly on the x86 wasi CI runner). The wasi CI lane must load the
// fresh local wasm (NAPI_RS_FORCE_WASI=error with the published @napi-rs/image-wasm32-wasi removed so the
// loader cannot shadow ./image.wasi.cjs and fails loudly rather than silently falling back to native);
// loading a pre-#159 published binding makes these fail.

// Regression test for https://github.com/Brooooooklyn/Image/issues/159
// from_svg() upscales the raster pixmap to >=1000px. The SVG content must be SCALED to fill that
// pixmap, not drawn at its native size in the top-left corner. Before the fix the Debian logo
// occupied only ~5% of the canvas (a corner speck); after the fix it spans most of the canvas.
test('SVG content fills the canvas, not just a corner (issue #159)', (t) => {
  // Native render dimensions (no resize) come from a PNG metadata round-trip.
  const png = Transformer.fromSvg(SVG).pngSync()
  const { width, height } = new Transformer(png).metadataSync()

  // Raw RGBA pixels of the same native render.
  const raw = Transformer.fromSvg(SVG).rawPixelsSync()

  // Bounding box of non-transparent (opaque-enough) pixels.
  let minX = width,
    minY = height,
    maxX = -1,
    maxY = -1
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const alpha = raw[(y * width + x) * 4 + 3]
      if (alpha > 10) {
        if (x < minX) minX = x
        if (x > maxX) maxX = x
        if (y < minY) minY = y
        if (y > maxY) maxY = y
      }
    }
  }

  // The content must extend into the far (lower-right) region of the canvas.
  // Buggy behavior: maxX/maxY ~ 5% of the canvas (top-left speck).
  // Fixed behavior: content spans to >60% of width and height.
  t.true(maxX > width * 0.6, `content right edge ${maxX} should reach past 60% of width ${width}`)
  t.true(maxY > height * 0.6, `content bottom edge ${maxY} should reach past 60% of height ${height}`)
})

// Regression for https://github.com/Brooooooklyn/Image/issues/159 (adversarial-review finding 1):
// a fractional, non-square SVG must keep its aspect ratio. A circle drawn in square user units must
// rasterize with a (near-)square bounding box. Rounding each axis independently before scaling
// stretched it into an ellipse (bbox aspect ~1.66).
test('SVG with fractional non-square size keeps aspect ratio (issue #159)', (t) => {
  const svg = Buffer.from(
    `<svg width="0.6" height="1" viewBox="0 0 0.6 1" xmlns="http://www.w3.org/2000/svg"><circle cx="0.3" cy="0.5" r="0.3" fill="black"/></svg>`,
  )
  const png = Transformer.fromSvg(svg).pngSync()
  const { width, height } = new Transformer(png).metadataSync()
  const raw = Transformer.fromSvg(svg).rawPixelsSync()

  let minX = width,
    minY = height,
    maxX = -1,
    maxY = -1
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      if (raw[(y * width + x) * 4 + 3] > 10) {
        if (x < minX) minX = x
        if (x > maxX) maxX = x
        if (y < minY) minY = y
        if (y > maxY) maxY = y
      }
    }
  }
  const bw = maxX - minX + 1
  const bh = maxY - minY + 1
  const aspect = bw / bh
  t.true(
    aspect > 0.9 && aspect < 1.1,
    `circle bbox ${bw}x${bh} aspect ${aspect} should be ~1.0 (not a stretched ellipse)`,
  )
})

// Regression for https://github.com/Brooooooklyn/Image/issues/159 (adversarial-review finding 2):
// a degenerate sub-pixel SVG must not silently rasterize to a fully-transparent (blank) image.
// Acceptable outcomes: throw an error, or render real content — but never a silent blank.
test('degenerate sub-pixel SVG does not silently render blank (issue #159)', (t) => {
  const svg = Buffer.from(
    `<svg width="1e-39" height="1e-39" viewBox="0 0 1 1" xmlns="http://www.w3.org/2000/svg"><rect width="1" height="1" fill="black"/></svg>`,
  )
  try {
    const raw = Transformer.fromSvg(svg).rawPixelsSync()
    let hasContent = false
    for (let i = 3; i < raw.length; i += 4) {
      if (raw[i] > 10) {
        hasContent = true
        break
      }
    }
    t.true(hasContent, 'render must not be fully blank/transparent')
  } catch {
    t.pass('errored on degenerate size (acceptable)')
  }
})

// Regression for https://github.com/Brooooooklyn/Image/issues/159 (adversarial-review finding 3):
// a thin, high-aspect-ratio SVG must not explode the raster. Previously the >=1000px upscale scaled
// the larger axis by the factor needed to lift the smaller axis to 1000 (1x2000 -> ~8 GB raster).
// Now the upscale targets the larger axis, so the raster stays bounded and keeps its aspect ratio.
test('thin high-aspect-ratio SVG renders without exploding the raster (issue #159)', (t) => {
  const svg = Buffer.from(
    `<svg width="10" height="4000" viewBox="0 0 10 4000" xmlns="http://www.w3.org/2000/svg"><rect width="10" height="4000" fill="black"/></svg>`,
  )
  const png = Transformer.fromSvg(svg).pngSync()
  const { width, height } = new Transformer(png).metadataSync()
  t.true(width * height < 5_000_000, `raster ${width}x${height} should stay bounded, not exploded`)
  t.true(height > width * 100, `aspect ratio ${width}x${height} should be preserved as tall/thin`)
})

// Regression for https://github.com/Brooooooklyn/Image/issues/159 (adversarial-review finding 3):
// an oversized SVG must fail with a clean error rather than aborting the process inside
// tiny_skia::Pixmap::new. 20000x20000 = 4e8 px is comfortably over the ~2.68e8 px (1 GiB RGBA) budget,
// so the guard rejects it. We deliberately do NOT use an astronomically large size (e.g. 100000x100000
// -> a 40 GB allocation): if the guard ever regressed, that would abort the whole worker with SIGABRT
// and cascade into phantom failures of the other tests; a merely-over-budget size fails as one clean
// assertion instead.
test('oversized SVG errors cleanly instead of OOM (issue #159)', (t) => {
  const svg = Buffer.from(
    `<svg width="20000" height="20000" viewBox="0 0 20000 20000" xmlns="http://www.w3.org/2000/svg"><rect width="20000" height="20000" fill="black"/></svg>`,
  )
  const err = t.throws(() => Transformer.fromSvg(svg))
  t.truthy(err)
})

// Regression for https://github.com/Brooooooklyn/Image/issues/159 (adversarial-review finding 4):
// a legitimately thin SVG with a sub-pixel axis must render (clamped to >=1px), not be rejected by
// the size guard. Previously `0.5` failed the `< 1.0` float check and threw.
test('SVG with a sub-pixel axis renders instead of being rejected (issue #159)', (t) => {
  const svg = Buffer.from(
    `<svg width="0.5" height="2000" viewBox="0 0 0.5 2000" xmlns="http://www.w3.org/2000/svg"><rect width="0.5" height="2000" fill="black"/></svg>`,
  )
  const png = Transformer.fromSvg(svg).pngSync()
  const { width, height } = new Transformer(png).metadataSync()
  t.true(width >= 1, `sub-pixel width should clamp to >=1px, got ${width}`)
  t.is(height, 2000)
})

// Regression for https://github.com/Brooooooklyn/Image/issues/159 (adversarial-review finding 4):
// the pixel budget must be enforced on the ROUNDED integer dimensions, not the pre-rounded floats.
// 1.5 x 178955968 slips under the float-area cap but rounds to 2 x 178955968 (~1.33 GiB), which the
// guard must reject before allocating.
test('SVG size guard cannot be bypassed by rounding (issue #159)', (t) => {
  const svg = Buffer.from(
    `<svg width="1.5" height="178955968" viewBox="0 0 1.5 178955968" xmlns="http://www.w3.org/2000/svg"><rect width="1.5" height="178955968" fill="black"/></svg>`,
  )
  const err = t.throws(() => Transformer.fromSvg(svg))
  t.truthy(err)
})

// Regression for https://github.com/Brooooooklyn/Image/issues/159 (adversarial-review finding 5a):
// an SVG with a sub-pixel SHORT axis (rounds to 0) must error, not silently render a blank raster.
// Previously `2000x0.1` clamped the short axis to 1px and rendered a fully-transparent 2000x1 image.
test('SVG with a sub-pixel short axis errors instead of rendering blank (issue #159)', (t) => {
  const svg = Buffer.from(
    `<svg width="2000" height="0.1" viewBox="0 0 2000 0.1" xmlns="http://www.w3.org/2000/svg"><rect width="2000" height="0.1" fill="black"/></svg>`,
  )
  const err = t.throws(() => Transformer.fromSvg(svg))
  t.truthy(err)
})

// Regression for https://github.com/Brooooooklyn/Image/issues/159 (adversarial-review finding 5b):
// a fractional size that rounds to >= the 1000px quality floor must not be needlessly upscaled.
// Previously `999.6x999.6` was doubled to 1999x1999 (~4x the pixels) because the loop thresholded on
// the raw float instead of the rounded dimension.
test('near-1000 fractional SVG is not needlessly upscaled (issue #159)', (t) => {
  const svg = Buffer.from(
    `<svg width="999.6" height="999.6" viewBox="0 0 999.6 999.6" xmlns="http://www.w3.org/2000/svg"><rect width="999.6" height="999.6" fill="black"/></svg>`,
  )
  const png = Transformer.fromSvg(svg).pngSync()
  const { width, height } = new Transformer(png).metadataSync()
  t.is(width, 1000)
  t.is(height, 1000)
})

// Regression for https://github.com/Brooooooklyn/Image/issues/159 (adversarial-review finding 6):
// tiny_skia renders into a PREMULTIPLIED buffer; it must be demultiplied to straight RGBA before
// being treated as an RgbaImage, otherwise a semi-transparent rgba() background (and antialiased
// edges) come out darkened. rgba(10,20,30,.8) must round-trip as ~[10,20,30,204], not [8,16,24,204].
test('semi-transparent SVG background is straight (demultiplied) RGBA (issue #159)', (t) => {
  const svg = Buffer.from('<svg width="2" height="2" xmlns="http://www.w3.org/2000/svg"></svg>')
  const px = Transformer.fromSvg(svg, 'rgba(10, 20, 30, .8)').rawPixelsSync().slice(0, 4)
  t.is(px[3], 204) // alpha 0.8 * 255
  t.true(Math.abs(px[0] - 10) <= 1, `R should be straight ~10, got ${px[0]} (8 = premultiplied bug)`)
  t.true(Math.abs(px[1] - 20) <= 1, `G should be straight ~20, got ${px[1]}`)
  t.true(Math.abs(px[2] - 30) <= 1, `B should be straight ~30, got ${px[2]}`)
})

// Regression for https://github.com/Brooooooklyn/Image/issues/158 (part 2):
// SVG input must report `format: "svg"`, not the previous hardcoded "png" that leaked from the
// shared `transformer_from_rgba8` helper.
test('SVG input reports format "svg" (#158)', (t) => {
  const meta = Transformer.fromSvg(SVG).metadataSync()
  t.is(meta.format, 'svg')
})

// Regression for https://github.com/Brooooooklyn/Image/issues/158 (part 1, format-agnostic):
// metadata() must apply pending transforms for SVG input too. Resizing to width 300 must report
// width 300 with a proportional height, matching what a real `.pngSync()` round-trip produces.
test('SVG metadata() reflects pending resize (#158)', (t) => {
  const expected = new Transformer(Transformer.fromSvg(SVG).resize(300).pngSync()).metadataSync()
  const meta = Transformer.fromSvg(SVG).resize(300).metadataSync()
  t.is(meta.width, 300)
  t.true(meta.height > 0)
  t.is(meta.width, expected.width)
  t.is(meta.height, expected.height)
})

const svg = (content, size = 100) =>
  `<svg xmlns="http://www.w3.org/2000/svg" width="${size}" height="${size}">${content}</svg>`
const embed = (file, size = 100) =>
  `<image width="${size}" height="${size}" href="data:image/svg+xml;base64,${Buffer.from(file).toString('base64')}"/>`
const RECT = '<rect width="100" height="100"/>'
const hasContent = (file, options) =>
  Transformer.fromSvg(file, options)
    .rawPixelsSync()
    .some((byte) => byte !== 0)

test('fromSvg() rejects a pattern in the wrong units instead of crashing', (t) => {
  // Without `patternUnits`, this is 4000 times as large as the shape.
  const pattern = `<pattern id="p" width="4000" height="4000"><rect width="1e6" height="1e6"/></pattern>`
  const file = svg(`${pattern}<rect width="100" height="100" fill="url(#p)"/>`)
  t.throws(() => Transformer.fromSvg(file), { message: /too much memory/ })
  t.throws(() => Transformer.fromSvg(file.replace('height="4000"', 'height="9e6"')), { message: /too much memory/ })
})

test('fromSvg() renders a pattern that is much larger than its content', (t) => {
  const pattern = `<pattern id="p" width="6" height="6"><rect width="9" height="9"/></pattern>`
  t.true(hasContent(svg(`${pattern}<rect width="100" height="100" fill="url(#p)"/>`)))
})

test('fromSvg() rejects nested transparent groups instead of crashing', (t) => {
  const groups = `${'<g opacity=".9">'.repeat(300)}<rect width="3000" height="3000"/>${'</g>'.repeat(300)}`
  t.throws(() => Transformer.fromSvg(svg(groups, 3000)), { message: /too much memory/ })
  t.throws(() => Transformer.fromSvg(svg(embed(svg(groups, 3000), 3000), 3000)), { message: /too much memory/ })
})

test('fromSvg() limits the size of compressed files', (t) => {
  const svgz = (length) => gzipSync(svg(`<rect width="100" height="100"/>${' '.repeat(length)}`))
  const [small, large] = [svgz(1000), svgz(130 * 1024 * 1024)]
  t.true(hasContent(small))
  t.true(hasContent(svg(embed(small))))
  t.throws(() => Transformer.fromSvg(large), { message: /too large/ })
  t.throws(() => Transformer.fromSvg(svg(embed(large))), { message: /too large/ })
})

// WASM has to use the small stack of the JS engine, and cannot recover from a panic.
const nativeTest = process.env.NAPI_RS_FORCE_WASI ? test.skip : test

nativeTest('fromSvg() renders deep nesting instead of crashing', (t) => {
  const text = `<text y="50">${'<tspan>'.repeat(10_000)}a${'</tspan>'.repeat(10_000)}</text>`
  t.notThrows(() => Transformer.fromSvg(svg(text)))
  t.notThrows(() => Transformer.fromSvg(svg(embed(svg(text)))))
  const masks = Array.from({ length: 50_000 }, (_, i) => `<mask id="m${i}" mask="url(#m${i + 1})"/>`)
  t.notThrows(() => Transformer.fromSvg(svg(`${masks.join('')}<rect width="9" height="9" mask="url(#m0)"/>`)))
})

nativeTest('fromSvg() throws if the renderer panics', (t) => {
  t.throws(() => Transformer.fromSvg(svg('<circle r="1e9"/>')), { message: /panicked/ })
})

test('fromSvg() only loads local images if that is allowed', async (t) => {
  const directory = await fs.mkdtemp(join(tmpdir(), 'svg-images-'))
  t.teardown(() => fs.rm(directory, { recursive: true }))
  const png = join(directory, 'image.png')
  await fs.writeFile(png, Transformer.fromRgbaPixels(new Uint8Array(4 * 4 * 4).fill(255), 4, 4).pngSync())
  const linkedSvg = join(directory, 'image.svg')
  await fs.writeFile(linkedSvg, svg(RECT))

  const image = (href) => `<image width="10" height="10" href="${href}"/>`
  const filter = `<filter id="f"><feImage href="${png}"/></filter><rect width="10" height="10" filter="url(#f)"/>`
  for (const content of [image(png), image(linkedSvg), filter]) {
    t.false(hasContent(svg(content)))
    t.true(hasContent(svg(content), { loadLocalImages: true }))
  }
  for (const options of [null, 'transparent', {}, { loadLocalImages: false }]) {
    t.false(hasContent(svg(image(png)), options))
  }
  // An embedded SVG can never load files.
  t.false(hasContent(svg(embed(svg(image(png)))), { loadLocalImages: true }))
})

test('fromSvg() accepts the background as an option', (t) => {
  const firstPixel = (options) => [...Transformer.fromSvg(svg(''), options).rawPixelsSync().subarray(0, 4)]
  t.deepEqual(firstPixel('red'), [255, 0, 0, 255])
  t.deepEqual(firstPixel({ background: 'red' }), [255, 0, 0, 255])
  t.deepEqual(firstPixel({}), [0, 0, 0, 0])
  t.throws(() => firstPixel({ background: 'no color' }))
})

// Compiler and LTO settings have broken the SVG renderer on single platforms, so this uses each part of
// it once. The first value is the color in the center of the image, which is flat to need few pixels.
const rect = (attributes) => `<rect width="1000" height="40" ${attributes}/>`
const filtered = (filter, attributes = 'fill="green"') =>
  `<filter id="f" x="0" y="0" width="1" height="1">${filter}</filter>${rect(`${attributes} filter="url(#f)"`)}`
const stops = '<stop stop-color="red"/><stop offset="1" stop-color="blue"/>'
const light = '<fePointLight x="500" y="20" z="20"/>'
const SVG_FEATURES = {
  linearGradient: [[127, 0, 128, 255], `<linearGradient id="g">${stops}</linearGradient>${rect('fill="url(#g)"')}`],
  radialGradient: [
    [182, 0, 73, 255],
    `<radialGradient id="g" fx="0.3">${stops}</radialGradient>${rect('fill="url(#g)"')}`,
  ],
  pattern: [
    [255, 0, 0, 255],
    `<pattern id="p" width="0.2" height="0.2" patternTransform="rotate(30)">${rect('fill="red"')}</pattern>${rect('fill="url(#p)"')}`,
  ],
  mask: [[255, 0, 0, 255], `<mask id="m">${rect('fill="white"')}</mask>${rect('fill="red" mask="url(#m)"')}`],
  clipPath: [
    [255, 0, 0, 255],
    `<clipPath id="c"><circle cx="500" cy="20" r="600"/></clipPath>${rect('fill="red" clip-path="url(#c)"')}`,
  ],
  blend: [
    [227, 180, 61, 255],
    ['multiply', 'color-dodge', 'soft-light', 'hue', 'luminosity']
      .map((mode) => rect(`fill="orange" opacity="0.8" style="mix-blend-mode:${mode}"`))
      .join(''),
  ],
  stroke: [
    [255, 0, 0, 255],
    '<path d="M0 20C250 0 750 40 1000 20" stroke="red" stroke-width="80" stroke-dasharray="9 1" stroke-linecap="round"/>',
  ],
  marker: [
    [0, 0, 0, 255],
    `<marker id="k" markerWidth="99" markerHeight="99" overflow="visible"><circle r="60"/></marker><path d="M500 20h1" stroke="red" marker-end="url(#k)"/>`,
  ],
  use: [
    [255, 0, 0, 255],
    `<symbol id="s" viewBox="0 0 4 4">${rect('fill="red"')}</symbol><use href="#s" width="1000" height="40"/>`,
  ],
  feGaussianBlur: [
    [255, 0, 0, 255],
    filtered('<feFlood flood-color="red"/><feGaussianBlur stdDeviation="1 3" edgeMode="none"/>'),
  ],
  feDropShadow: [[0, 128, 0, 255], filtered('<feDropShadow dx="1" dy="1" stdDeviation="2"/>')],
  feTurbulence: [
    [0, 128, 0, 255],
    filtered('<feTurbulence baseFrequency="0.05" numOctaves="3"/><feBlend in2="SourceGraphic"/>'),
  ],
  feDiffuseLighting: [
    [255, 255, 255, 255],
    filtered(`<feDiffuseLighting surfaceScale="2">${light}</feDiffuseLighting>`),
  ],
  feSpecularLighting: [
    [255, 255, 255, 255],
    filtered(
      `<feSpecularLighting specularExponent="5">${light}</feSpecularLighting><feMerge><feMergeNode in="SourceGraphic"/><feMergeNode/></feMerge>`,
    ),
  ],
  feMorphology: [[0, 128, 0, 255], filtered('<feMorphology operator="dilate" radius="3"/>')],
  feConvolveMatrix: [
    [0, 128, 0, 255],
    filtered('<feConvolveMatrix order="3" kernelMatrix="1 1 1 1 1 1 1 1 1" preserveAlpha="true"/>'),
  ],
  feDisplacementMap: [
    [0, 128, 0, 255],
    filtered(
      '<feTurbulence/><feDisplacementMap in="SourceGraphic" scale="0.1"/><feMorphology operator="dilate" radius="2"/>',
    ),
  ],
  feColorMatrix: [
    [79, 114, 132, 255],
    filtered('<feColorMatrix type="hueRotate" values="90"/><feColorMatrix type="saturate" values="0.5"/>'),
  ],
  feComponentTransfer: [
    [0, 61, 0, 255],
    filtered(
      '<feComponentTransfer><feFuncR type="table" tableValues="0 1"/><feFuncG type="gamma" exponent="2"/><feFuncB type="linear" slope="2"/></feComponentTransfer>',
    ),
  ],
  feComposite: [
    [153, 104, 0, 204],
    filtered(
      '<feFlood flood-color="red" flood-opacity="0.5"/><feComposite in="SourceGraphic" operator="arithmetic" k1="0.1" k2="0.5" k3="0.5"/>',
    ),
  ],
  feTile: [[255, 0, 0, 255], filtered('<feFlood x="0" y="0" width="9" height="9" flood-color="red"/><feTile/>')],
}

for (const [name, [color, content]] of Object.entries(SVG_FEATURES)) {
  test(`fromSvg() renders ${name}`, (t) => {
    const source = `<svg xmlns="http://www.w3.org/2000/svg" width="1000" height="40">${content}</svg>`
    const pixels = Transformer.fromSvg(source).rawPixelsSync()
    t.is(pixels.length, 1000 * 40 * 4)
    const center = (20 * 1000 + 500) * 4
    const actual = [...pixels.subarray(center, center + 4)]
    t.true(
      actual.every((value, i) => Math.abs(value - color[i]) <= 2),
      `${actual} instead of ${color}`,
    )
  })
}
