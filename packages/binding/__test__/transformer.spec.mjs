import { promises as fs } from 'node:fs'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'

import test from 'ava'
import { decode } from 'blurhash'

import { BlendMode, FastResizeFilter, Gravity, JsColorType, ResizeFit, Transformer } from '../index.js'

const __DIRNAME = join(fileURLToPath(import.meta.url), '..')
const ROOT_DIR = join(__DIRNAME, '..', '..', '..')

const PNG = await fs.readFile(join(ROOT_DIR, 'un-optimized.png'))
const JPEG = await fs.readFile(join(ROOT_DIR, 'un-optimized.jpg'))
const WITH_EXIF_JPG = await fs.readFile(join(ROOT_DIR, 'with-exif.jpg'))
const SVG = await fs.readFile(join(ROOT_DIR, 'input-debian.svg'))

test('should be able to get metadata from png', async (t) => {
  const decoder = new Transformer(PNG)
  const metadata = await decoder.metadata()
  t.is(metadata.width, 1024)
  t.is(metadata.height, 681)
})

test('should be able to get metadata from jpg', async (t) => {
  const decoder = new Transformer(JPEG)
  const metadata = await decoder.metadata()
  t.is(metadata.width, 1024)
  t.is(metadata.height, 678)
})

test('should be able to get exif from jpg', async (t) => {
  const decoder = new Transformer(WITH_EXIF_JPG)
  const metadata = await decoder.metadata(true)
  t.snapshot(metadata)
  t.is(metadata.orientation, 5)
  t.is(metadata.format, 'jpeg')
})

test('should be able to get metadata from jpg - sync', (t) => {
  const decoder = new Transformer(JPEG)
  const metadata = decoder.metadataSync()
  t.is(metadata.width, 1024)
  t.is(metadata.height, 678)
})

test('should be able to encode into webp', async (t) => {
  const decoder = new Transformer(PNG)
  await t.notThrowsAsync(() => decoder.webp(75))
})

test('should be able to decode from avif', async (t) => {
  const decoder = new Transformer(PNG)
  const AVIF = await decoder.avif({
    speed: 10,
    threads: 1,
  })
  const avifDecoder = new Transformer(AVIF)
  await t.notThrowsAsync(() => avifDecoder.png())
})

test('should be able to decode from webp', async (t) => {
  const decoder = new Transformer(PNG)
  const WEBP = await decoder.webp()
  const webpDecoder = new Transformer(WEBP)
  await t.notThrowsAsync(() => webpDecoder.png())
})

test('should be able to create transformer from raw rgba pixels', async (t) => {
  const pixels = decode('LEHV6nWB2yk8pyo0adR*.7kCMdnj', 32, 32)
  await t.notThrowsAsync(() => Transformer.fromRgbaPixels(pixels, 32, 32).webp())
})

// Regression for https://github.com/Brooooooklyn/Image/issues/158 (part 2):
// raw RGBA pixel input keeps reporting format "png" even though SVG input now reports "svg".
test('raw rgba pixels still report format "png" (#158)', (t) => {
  const pixels = decode('LEHV6nWB2yk8pyo0adR*.7kCMdnj', 32, 32)
  const meta = Transformer.fromRgbaPixels(pixels, 32, 32).metadataSync()
  t.is(meta.format, 'png')
})

test('should be able to create transformer from SVG', (t) => {
  t.notThrows(() => Transformer.fromSvg(SVG).jpegSync())
})

// Regression test for https://github.com/Brooooooklyn/Image/issues/199
// Each fixture stores the inverse of a canonical upright scene tagged with its EXIF
// orientation, so a correct `.rotate()` must reproduce the same upright scene:
//   TL = red, TR = green, BL = blue, BR = white   (canonical 64x48)
const ORIENTATION_DIR = join(__DIRNAME, 'orientation')
const CANONICAL_WIDTH = 64
const CANONICAL_HEIGHT = 48

// Classify a pixel into the canonical corner colors via high/low channels,
// robust to JPEG decode rounding.
function classify(r, g, b) {
  const hi = (v) => v >= 160
  const lo = (v) => v <= 95
  if (hi(r) && lo(g) && lo(b)) return 'red'
  if (lo(r) && hi(g) && lo(b)) return 'green'
  if (lo(r) && lo(g) && hi(b)) return 'blue'
  if (hi(r) && hi(g) && hi(b)) return 'white'
  return `unknown(${r},${g},${b})`
}

for (let orientation = 1; orientation <= 8; orientation++) {
  test(`rotate() honors exif orientation ${orientation} (#199)`, async (t) => {
    const buffer = await fs.readFile(join(ORIENTATION_DIR, `orientation_${orientation}.jpg`))

    // The fixture must carry the orientation we expect to exercise.
    const metadata = await new Transformer(buffer).metadata(true)
    t.is(metadata.orientation, orientation)

    const raw = await new Transformer(buffer).rotate().rawPixels()
    const bpp = raw.length / (CANONICAL_WIDTH * CANONICAL_HEIGHT)
    t.is(bpp, 3, 'output must be the upright canonical size (64x48 RGB)')

    const pixel = (x, y) => {
      const offset = (y * CANONICAL_WIDTH + x) * bpp
      return classify(raw[offset], raw[offset + 1], raw[offset + 2])
    }
    // centers of each quadrant
    t.is(pixel(16, 12), 'red', 'top-left')
    t.is(pixel(48, 12), 'green', 'top-right')
    t.is(pixel(16, 36), 'blue', 'bottom-left')
    t.is(pixel(48, 36), 'white', 'bottom-right')
  })
}

// Calling `metadata()` (which does not parse EXIF) before `.rotate()` on the same
// Transformer must not poison the cache and turn `.rotate()` into a no-op (#199).
test('rotate() still applies exif orientation after metadata() (#199)', async (t) => {
  const buffer = await fs.readFile(join(ORIENTATION_DIR, 'orientation_6.jpg'))
  const transformer = new Transformer(buffer)
  await transformer.metadata() // no EXIF requested
  const raw = await transformer.rotate().rawPixels()
  const bpp = raw.length / (CANONICAL_WIDTH * CANONICAL_HEIGHT)
  t.is(bpp, 3, 'output must be the upright canonical size (64x48 RGB)')
  const pixel = (x, y) => {
    const offset = (y * CANONICAL_WIDTH + x) * bpp
    return classify(raw[offset], raw[offset + 1], raw[offset + 2])
  }
  t.is(pixel(16, 12), 'red', 'top-left')
  t.is(pixel(48, 12), 'green', 'top-right')
  t.is(pixel(16, 36), 'blue', 'bottom-left')
  t.is(pixel(48, 36), 'white', 'bottom-right')
})

// --- metadata() must reflect pending transforms (issue #158) ---

// Re-decode an encoded buffer to learn what the real output dims/colorType are.
const roundTripMeta = async (buffer) => new Transformer(buffer).metadata()

test('metadata() reflects pending resize (async + sync, #158)', async (t) => {
  const expected = await roundTripMeta(await new Transformer(PNG).resize(256).png())

  const meta = await new Transformer(PNG).resize(256).metadata()
  t.is(meta.width, 256)
  t.is(meta.width, expected.width)
  t.is(meta.height, expected.height)

  const metaSync = new Transformer(PNG).resize(256).metadataSync()
  t.is(metaSync.width, 256)
  t.is(metaSync.width, expected.width)
  t.is(metaSync.height, expected.height)
})

test('metadata() reflects resize Cover (exact dims, #158)', async (t) => {
  const meta = await new Transformer(PNG).resize({ width: 200, height: 100, fit: ResizeFit.Cover }).metadata()
  t.is(meta.width, 200)
  t.is(meta.height, 100)
})

test('metadata() reflects resize Inside (aspect-clamped, #158)', async (t) => {
  // 1024x681 clamped Inside a 200x100 box keeps aspect -> NOT 200x100.
  const expected = await roundTripMeta(
    await new Transformer(PNG).resize({ width: 200, height: 100, fit: ResizeFit.Inside }).png(),
  )
  const meta = await new Transformer(PNG).resize({ width: 200, height: 100, fit: ResizeFit.Inside }).metadata()
  // Aspect-clamped: 1024x681 is wider than 200x100, so width is the limiting
  // dimension and shrinks below 200 (NOT a forced 200x100).
  t.not(meta.width, 200)
  t.is(meta.width, expected.width)
  t.is(meta.height, expected.height)
})

test('metadata() reflects crop (#158)', async (t) => {
  const meta = await new Transformer(PNG).crop(0, 0, 100, 50).metadata()
  t.is(meta.width, 100)
  t.is(meta.height, 50)
})

test('metadata() reflects out-of-bounds crop, clamped (#158)', async (t) => {
  // crop_imm clamps the rect to the image bounds.
  const expected = await roundTripMeta(await new Transformer(PNG).crop(1000, 600, 500, 500).png())
  const meta = await new Transformer(PNG).crop(1000, 600, 500, 500).metadata()
  t.is(meta.width, expected.width)
  t.is(meta.height, expected.height)
})

test('metadata() reflects rotate() exif orientation swap (#158)', async (t) => {
  const buffer = await fs.readFile(join(ORIENTATION_DIR, 'orientation_6.jpg'))
  const expected = await roundTripMeta(await new Transformer(buffer).rotate().png())
  const meta = await new Transformer(buffer).rotate().metadata(true)
  t.is(meta.width, expected.width)
  t.is(meta.height, expected.height)
  // A staged rotate bakes orientation into the previewed (upright) dims, so the
  // reported orientation is normalized to undefined to match the encoded output
  // (sharp autoOrient / ImageMagick -auto-orient / Pillow exif_transpose).
  t.is(meta.orientation, undefined)
  t.is(expected.orientation, undefined, 'encoded round-trip carries no orientation')
})

// A staged rotate normalizes orientation/EXIF in the metadata() preview: the
// orientation field is dropped (undefined) AND the now-stale `Orientation` EXIF
// key is removed, while the rest of the source EXIF is retained (#158).
test('metadata(true) drops Orientation EXIF key after rotate(), keeps other tags (#158)', async (t) => {
  // Source EXIF (no rotate) carries Orientation + other tags.
  const source = await new Transformer(WITH_EXIF_JPG).metadata(true)
  t.true('Orientation' in source.exif, 'source has an Orientation EXIF key')
  const otherKeys = Object.keys(source.exif).filter((k) => k !== 'Orientation')
  t.true(otherKeys.length > 0, 'source has at least one non-Orientation EXIF key')

  const meta = await new Transformer(WITH_EXIF_JPG).rotate().metadata(true)
  // Orientation normalized away.
  t.is(meta.orientation, undefined)
  // EXIF is still present but the stale Orientation key is gone...
  t.truthy(meta.exif)
  t.false('Orientation' in meta.exif, 'stale Orientation EXIF key dropped')
  // ...and at least one other source EXIF tag is retained.
  for (const k of otherKeys) {
    t.is(meta.exif[k], source.exif[k], `retained source EXIF tag ${k}`)
  }

  // Cross-check: the encoded .rotate().png() round-trip carries no orientation.
  const roundTrip = await roundTripMeta(await new Transformer(WITH_EXIF_JPG).rotate().png())
  t.is(roundTrip.orientation, undefined, 'encoded output has no orientation')
})

test('metadata() reflects grayscale colorType (#158)', async (t) => {
  const expected = await roundTripMeta(await new Transformer(PNG).grayscale().png())
  const meta = await new Transformer(PNG).grayscale().metadata()
  t.is(meta.colorType, expected.colorType)
  t.not(meta.colorType, JsColorType.Rgb8)
})

test('once matches a reusable pipeline for translucent pixels and EXIF orientation', async (t) => {
  const pixels = Buffer.from(Array.from({ length: 17 * 13 * 4 }, (_, i) => (i * 71) ^ (i >> 3)))
  const png = await Transformer.fromRgbaPixels(pixels, 17, 13).png()
  const options = { width: 9, height: 7, fit: ResizeFit.Inside }
  for (const input of [png, WITH_EXIF_JPG]) {
    const original = Buffer.from(input)
    const reusable = new Transformer(input).rotate().fastResize(options)
    for (const format of ['png', 'webp']) {
      const expected = await reusable[format]()
      t.deepEqual(await Transformer.once(input).rotate().fastResize(options)[format](), expected)
      t.deepEqual(await reusable[format](), expected)
    }
    t.deepEqual(input, original)
  }
})

const consumed = { code: 'InvalidArg', message: 'Transformer already consumed' }

test('once supports explicit rotation, encoder options and metadata before encoding', async (t) => {
  const once = Transformer.once(WITH_EXIF_JPG)
  const reusable = new Transformer(WITH_EXIF_JPG)
  t.deepEqual(once.metadataSync(), reusable.metadataSync())
  t.deepEqual(await once.metadata(true), await reusable.metadata(true))
  t.deepEqual(await once.webp(63), await reusable.webp(63))
  t.deepEqual(Transformer.once(JPEG).jpegSync(78), new Transformer(JPEG).jpegSync(78))
})

test('once consumes on submission while pending metadata still sees the original', async (t) => {
  const once = Transformer.once(WITH_EXIF_JPG).rotate().fastResize({ width: 16 })
  const pending = once.metadata(true)
  const output = once.png()
  t.throws(() => once.rawPixels(), consumed)
  t.throws(() => once.metadataSync(), consumed)
  const reusable = new Transformer(WITH_EXIF_JPG).rotate().fastResize({ width: 16 })
  t.deepEqual(await pending, reusable.metadataSync(true))
  t.deepEqual(await output, reusable.pngSync())
  t.throws(() => once.metadata(), consumed)
})

test('raw output consumes once across sync and async encoders', async (t) => {
  const once = Transformer.once(PNG)
  t.deepEqual(once.rawPixelsSync(), new Transformer(PNG).rawPixelsSync())
  for (const method of [
    'rawPixels',
    'webp',
    'webpLossless',
    'avif',
    'heic',
    'png',
    'jpeg',
    'bmp',
    'ico',
    'tiff',
    'pnm',
    'tga',
    'farbfeld',
  ]) {
    t.throws(() => once[method](), consumed)
    t.throws(() => once[method + 'Sync'](), consumed)
  }
  const asyncOnce = Transformer.once(PNG)
  t.deepEqual(await asyncOnce.rawPixels(), new Transformer(PNG).rawPixelsSync())
  t.throws(() => asyncOnce.pngSync(), consumed)
})

test('once stays consumed after decode failure or pre-abort', async (t) => {
  const invalid = Transformer.once(Buffer.from('invalid'))
  await t.throwsAsync(invalid.png())
  t.throws(() => invalid.png(), consumed)
  const once = Transformer.once(PNG)
  const controller = new AbortController()
  controller.abort()
  await t.throwsAsync(once.png(undefined, controller.signal), { name: 'AbortError', code: 'Cancelled' })
  t.throws(() => once.pngSync(), consumed)
})

test('a reusable pipeline can encode while another task reads metadata', async (t) => {
  const image = new Transformer(WITH_EXIF_JPG).rotate().fastResize({ width: 27 })
  const [meta, png, raw] = await Promise.all([image.metadata(true), image.png(), image.rawPixels()])
  t.deepEqual(meta, image.metadataSync(true))
  t.deepEqual(png, image.pngSync())
  t.deepEqual(raw, image.rawPixelsSync())
})

test('metadata() reflects fastResize dims + Rgba8 colorType (#158)', async (t) => {
  const expected = await roundTripMeta(await new Transformer(PNG).fastResize({ width: 256 }).png())
  const meta = await new Transformer(PNG).fastResize({ width: 256 }).metadata()
  t.is(meta.width, 256)
  t.is(meta.width, expected.width)
  t.is(meta.height, expected.height)
  t.is(meta.colorType, JsColorType.Rgba8)
})

// Colors must be weighted by alpha exactly once around the convolution, either by
// `fast_image_resize` or by the binding, never by both. CI runs the Rust tests in `fast_resize.rs` on macOS only;
// these two check the built addon on every target CI tests.
test('fastResize() weights colors by alpha exactly once (#307)', async (t) => {
  // 25% red + 75% blue by alpha: red = 255 * 64 / 256, blue = 255 * 192 / 256.
  const pixels = Uint8Array.from([255, 0, 0, 64, 0, 0, 255, 192])
  const raw = await Transformer.fromRgbaPixels(pixels, 2, 1)
    .fastResize({ width: 1, height: 1, filter: FastResizeFilter.Box, fit: ResizeFit.Fill })
    .rawPixels()
  t.deepEqual([...raw], [64, 0, 191, 128])
})

test('fastResize() to the same size keeps translucent pixels untouched (#307)', async (t) => {
  const pixels = Uint8Array.from([200, 100, 50, 0, 200, 100, 50, 7, 200, 100, 50, 128, 200, 100, 50, 255])
  const raw = await Transformer.fromRgbaPixels(pixels, 2, 2).fastResize({ width: 2, height: 2 }).rawPixels()
  t.deepEqual([...raw], [...pixels])
})

test('fastResize() Cover crops around the center on both axes (#308)', async (t) => {
  // Each pixel stores its own column and row, so the output shows which ones were kept.
  const ramp = (width, height) =>
    Uint8Array.from(Array.from({ length: width * height }, (_, i) => [i % width, Math.floor(i / width), 0, 255]).flat())
  const wide = await Transformer.fromRgbaPixels(ramp(6, 2), 6, 2).fastResize({ width: 2, height: 2 }).rawPixels()
  t.deepEqual([wide[0], wide[1], wide[4], wide[5]], [2, 0, 3, 0], 'columns 2 and 3 of 6')
  const tall = await Transformer.fromRgbaPixels(ramp(2, 6), 2, 6).fastResize({ width: 2, height: 2 }).rawPixels()
  t.deepEqual([tall[0], tall[1], tall[8], tall[9]], [0, 2, 0, 3], 'rows 2 and 3 of 6')
})

for (const method of ['resize', 'fastResize']) {
  const size = async (t, [width, height], options) => {
    const image = Transformer.fromRgbaPixels(new Uint8Array(width * height * 4), width, height)[method](options)
    const meta = await image.metadata()
    const encoded = await roundTripMeta(await image.png())
    t.deepEqual([encoded.width, encoded.height], [meta.width, meta.height], 'metadata() matches the encoded size')
    return [meta.width, meta.height]
  }

  test(`${method}() without a height keeps the requested width and the aspect ratio`, async (t) => {
    // Inside used to give 99x33 and 199x133.
    t.deepEqual(await size(t, [1000, 333], { width: 100, fit: ResizeFit.Inside }), [100, 33])
    t.deepEqual(await size(t, [640, 427], { width: 200, fit: ResizeFit.Inside }), [200, 133])
    for (const fit of [ResizeFit.Cover, ResizeFit.Fill, ResizeFit.Inside]) {
      // Cover and Fill used to give 13x12, and 5x0, which most encoders reject.
      t.deepEqual(await size(t, [22, 22], { width: 13, fit }), [13, 13])
      t.deepEqual(await size(t, [100, 1], { width: 5, fit }), [5, 1])
    }
  })

  test(`${method}() without a height scales a very wide image instead of cropping it`, async (t) => {
    // The one-row minimum is taller than the aspect ratio, so Cover would keep only the middle 10 columns.
    const pixels = Uint8Array.from(Array.from({ length: 200 }, (_, x) => [x, x, x, 255]).flat())
    const row = async (options) => {
      const raw = await Transformer.fromRgbaPixels(pixels, 200, 1)
        [method]({ width: 10, ...options })
        .rawPixels()
      return Array.from(raw).filter((_, i) => i % 4 === 0)
    }
    const scaled = await row({ fit: ResizeFit.Fill })
    t.true(scaled[0] < 20 && scaled[9] > 180, 'both ends are still there')
    t.deepEqual(await row({}), scaled)
    t.deepEqual(await row({ fit: ResizeFit.Cover }), scaled)
    // An explicit height still asks Cover to crop.
    const cropped = await row({ height: 1 })
    t.true(cropped[0] > 80 && cropped[9] < 120)
  })

  test(`${method}() without a height rejects an empty image instead of aborting`, async (t) => {
    for (const fit of [ResizeFit.Cover, ResizeFit.Fill, ResizeFit.Inside]) {
      const image = Transformer.fromRgbaPixels(new Uint8Array(0), 0, 1)[method]({ width: 1, fit })
      await t.throwsAsync(image.rawPixels(), { message: /requires an explicit height/ })
    }
  })

  test(`${method}() with a height fills the target from an empty image instead of aborting`, async (t) => {
    for (const [width, height] of [
      [0, 1],
      [1, 0],
    ]) {
      const image = Transformer.fromRgbaPixels(new Uint8Array(0), width, height)[method]({ width: 3, height: 2 })
      const meta = await image.metadata()
      t.deepEqual([meta.width, meta.height], [3, 2])
      t.is((await image.rawPixels()).length, 3 * 2 * 4)
    }
  })

  test(`${method}() without a height rejects a huge result instead of aborting`, async (t) => {
    const strip = Transformer.fromRgbaPixels(new Uint8Array(16000 * 4), 1, 16000)
    for (const fit of [ResizeFit.Cover, ResizeFit.Fill, ResizeFit.Inside]) {
      strip[method]({ width: 1024, fit })
      await t.throwsAsync(strip.rawPixels(), { message: /16384000 pixels high/ })
      t.throws(() => strip.metadataSync(), { message: /Pass a height/ })
    }
  })

  // The intermediate image was thousands of times larger than the source and the result.
  test(`${method}() handles very long and thin images`, async (t) => {
    for (const [width, height] of [
      [1, 500_000],
      [500_000, 1],
    ]) {
      const pixels = new Uint8Array(500_000 * 4).fill(200)
      for (const fit of [ResizeFit.Cover, ResizeFit.Fill]) {
        const image = Transformer.fromRgbaPixels(pixels, width, height)[method]({ width: 300, height: 5000, fit })
        const resized = await image.rawPixels()
        t.is(resized.length, 300 * 5000 * 4)
        t.true(resized.every((value) => Math.abs(value - 200) <= 1))
      }
    }
  })
}

test('fromRgbaPixels() rejects a short buffer and ignores the rest of a long one', (t) => {
  for (const type of [Uint8Array, Uint8ClampedArray]) {
    for (const length of [0, 15]) {
      t.throws(() => Transformer.fromRgbaPixels(new type(length), 2, 2), {
        message: /not matched the width and height/,
      })
    }
    const pixels = new type(16).fill(100)
    const expected = Transformer.fromRgbaPixels(pixels, 2, 2).blur(1).pngSync()
    for (const length of [17, 32]) {
      const input = new type(length)
      input.set(pixels)
      // This used to abort the process, even without `blur()`.
      t.deepEqual(Transformer.fromRgbaPixels(input, 2, 2).blur(1).pngSync(), expected)
      t.notThrows(() => Transformer.fromRgbaPixels(input, 2, 2).pngSync())
    }
  }
  // The sizes overflow 64 bits.
  for (const size of [2 ** 31, 2 ** 32 - 1]) {
    t.throws(() => Transformer.fromRgbaPixels(new Uint8Array(0), size, size), { message: /not matched/ })
  }
})

// Each of these used to panic inside the encode task, which aborts the whole process.
const FILTERS = {
  grayscale: (t) => t.grayscale(),
  blur: (t) => t.blur(1),
  unsharpen: (t) => t.unsharpen(1, 0),
  filter3x3: (t) => t.filter3x3([0, 1, 0, 1, 4, 1, 0, 1, 0]),
  brighten: (t) => t.brighten(10),
}

for (const [name, filter] of Object.entries(FILTERS)) {
  test(`${name}() accepts an empty image`, async (t) => {
    for (const [width, height] of [
      [0, 3],
      [3, 0],
      [0, 0],
    ]) {
      const image = () =>
        filter(Transformer.fromRgbaPixels(new Uint8Array(16), 2, 2).resize({ width, height, fit: ResizeFit.Fill }))
      t.is((await image().rawPixels()).length, 0)
      await t.throwsAsync(image().png(), { message: /Zero (width|height) not allowed/ })
    }
  })
}

test('blur() and unsharpen() reject an invalid sigma', async (t) => {
  const image = () =>
    Transformer.fromRgbaPixels(
      Uint8Array.from({ length: 64 }, (_, i) => i * 4),
      4,
      4,
    )
  for (const sigma of [-1, NaN, Infinity, -Infinity, 1001, 1e10, 1e300]) {
    t.throws(() => image().blur(sigma), { code: 'InvalidArg', message: /sigma must be between 0 and 1000/ })
    t.throws(() => image().unsharpen(sigma, 0), { code: 'InvalidArg', message: /sigma must be between 0 and 1000/ })
  }
  t.deepEqual(await image().blur(0).rawPixels(), await image().blur(0.8).rawPixels())
  t.deepEqual(await image().unsharpen(0, 0).rawPixels(), await image().unsharpen(0.8, 0).rawPixels())
  // Too small to reach the next pixel. This used to blank the first row and shift the others.
  const source = await image().rawPixels()
  for (const sigma of [1e-40, 0.01, 0.1, 0.2]) {
    t.deepEqual(await image().blur(sigma).rawPixels(), source)
    t.deepEqual(await image().unsharpen(sigma, 0).rawPixels(), source)
  }
})

test('filter3x3() rejects a kernel that cannot be normalized', (t) => {
  const image = Transformer.fromRgbaPixels(new Uint8Array(36).fill(200), 3, 3)
  for (const value of [NaN, Infinity, 1e38, 1e-45]) {
    t.throws(() => image.filter3x3(Array(9).fill(value)), {
      code: 'InvalidArg',
      message: /filter values must be finite/,
    })
  }
  t.notThrows(() => image.filter3x3(Array(9).fill(0)).rawPixelsSync())
})

test('brighten() saturates instead of wrapping around', async (t) => {
  const image = () => Transformer.fromRgbaPixels(new Uint8Array([1, 100, 200, 77]), 1, 1)
  t.deepEqual([...(await image().brighten(2147483647).rawPixels())], [255, 255, 255, 77])
  t.deepEqual([...(await image().brighten(-2147483648).rawPixels())], [0, 0, 0, 77])
})

test('brighten() and unsharpen() keep the detail of float images', async (t) => {
  // Radiance HDR stores mantissa * 2^(exponent - 136).
  const hdr = (...pixels) =>
    new Transformer(
      Buffer.concat([
        Buffer.from(`#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X ${pixels.length}\n`),
        Buffer.from(pixels.flat()),
      ]),
    )
  const floats = async (image) => {
    const raw = await image.rawPixels()
    return [...new Float32Array(raw.buffer.slice(raw.byteOffset, raw.byteOffset + raw.length))]
  }
  const gray = (mantissa, exponent) => [mantissa, mantissa, mantissa, exponent]
  // The last pixel does not fit in an i32.
  const image = () => hdr([128, 64, 32, 128], [192, 128, 64, 129], gray(128, 255))
  const source = await floats(image())
  t.deepEqual(source.slice(0, 6), [0.5, 0.25, 0.125, 1.5, 1, 0.5])
  t.true(source[6] > 1e37)
  t.deepEqual(await floats(image().brighten(0)), source)
  t.deepEqual((await floats(image().brighten(1))).slice(0, 6), [1.5, 1.25, 1.125, 2.5, 2, 1.5])
  t.deepEqual((await floats(image().brighten(-1))).slice(0, 6), [0, 0, 0, 0.5, 0, 0])
  t.is((await floats(image().unsharpen(1, 0))).length, 9)

  const step = () => hdr(gray(128, 128), gray(128, 128), gray(128, 131), gray(128, 131))
  const before = await floats(step())
  t.deepEqual(
    before,
    [0.5, 0.5, 4, 4].flatMap((v) => [v, v, v]),
  )
  const after = await floats(step().unsharpen(0.8, 0))
  t.true(after[3] < 0.5 && after[6] > 4, 'the edge is steeper')
  t.deepEqual(await floats(step().unsharpen(0.8, 4)), before, 'no difference is above the threshold')
})

test('grayscale().avif() keeps transparency', async (t) => {
  // Large flat halves, so lossy AVIF cannot blur the alpha at the sampled pixels.
  const size = 64
  const pixels = Uint8Array.from(
    Array.from({ length: size * size }, (_, i) => [200, 100, 50, i % size < size / 2 ? 0 : 255]).flat(),
  )
  const avif = await Transformer.fromRgbaPixels(pixels, size, size).grayscale().avif({ speed: 10, threads: 1 })
  const decoded = new Transformer(avif)
  t.is((await decoded.metadata()).colorType, JsColorType.Rgba8)
  const raw = await decoded.rawPixels()
  const alphaAt = (x, y) => raw[(y * size + x) * 4 + 3]
  t.is(alphaAt(8, 32), 0)
  t.is(alphaAt(56, 32), 255)
})

test('metadata() reflects chained rotate().resize().crop() in order (#158)', async (t) => {
  const buffer = await fs.readFile(join(ORIENTATION_DIR, 'orientation_6.jpg'))
  const expected = await roundTripMeta(await new Transformer(buffer).rotate().resize(300).crop(10, 10, 100, 80).png())
  const meta = await new Transformer(buffer).rotate().resize(300).crop(10, 10, 100, 80).metadata(true)
  t.is(meta.width, expected.width)
  t.is(meta.height, expected.height)
})

test('metadata and metadataSync agree with PNG after chained transforms', async (t) => {
  const buffer = await fs.readFile(join(ORIENTATION_DIR, 'orientation_6.jpg'))
  const image = new Transformer(buffer)
    .rotate()
    .resize({ width: 31, height: 17, fit: ResizeFit.Inside })
    .fastResize({ width: 13, fit: ResizeFit.Fill })
    .grayscale()
    .opacity(0.5)
    .crop(1, 1, 50, 50)
  const meta = await image.metadata(true)
  t.deepEqual(image.metadataSync(true), meta)
  const encoded = await roundTripMeta(await image.png())
  for (const key of ['width', 'height', 'colorType']) {
    t.is(meta[key], encoded[key])
  }
})

// Guard: metadata() must never mutate the shared cache,
// so a subsequent encode applies the transform exactly once (#158).
test('metadata() does not mutate cache; encode applies transform once (#158)', async (t) => {
  const transformer = new Transformer(PNG)
  transformer.resize(256)
  const meta = await transformer.metadata()
  t.is(meta.width, 256)
  const encoded = await transformer.png()
  const after = await roundTripMeta(encoded)
  t.is(after.width, 256, 'resize applied exactly once, not re-resized')
})

// --- metadata(false) must NOT leak EXIF/orientation a pending rotate forced us
// to parse (adversarial-review finding F1, HIGH, #158) ---
// A pending `.rotate()` makes compute() parse EXIF (to swap dims), but with
// `with_exif=false` the caller never asked for EXIF/orientation, so they must
// stay suppressed. The dim-swap fix must remain.
test('metadata() (withExif=false) suppresses EXIF/orientation when rotate pending (#158, F1)', async (t) => {
  const buffer = await fs.readFile(join(ORIENTATION_DIR, 'orientation_6.jpg'))
  // Dims still swapped: cross-check against the same value with EXIF requested.
  const withExif = await new Transformer(buffer).rotate().metadata(true)
  const meta = await new Transformer(buffer).rotate().metadata()
  t.is(meta.width, withExif.width)
  t.is(meta.height, withExif.height)
  t.not(meta.width, meta.height, 'dimensions are swapped (portrait -> landscape)')
  // The leak: must NOT surface EXIF/orientation the caller never requested.
  t.is(meta.exif, undefined)
  t.is(meta.orientation, undefined)
})

test('metadata() (withExif=false) suppresses rich EXIF on with-exif.jpg when rotate pending (#158, F1)', async (t) => {
  const meta = await new Transformer(WITH_EXIF_JPG).rotate().metadata()
  t.is(meta.exif, undefined)
  t.is(meta.orientation, undefined)
  // dims still rotated (orientation 5 swaps width/height)
  const withExif = await new Transformer(WITH_EXIF_JPG).rotate().metadata(true)
  t.is(meta.width, withExif.width)
  t.is(meta.height, withExif.height)
})

// Regression guard: metadata(true) is UNCHANGED — EXIF + orientation still present.
test('metadata(true) still returns EXIF + orientation on with-exif.jpg (#158, F1 guard)', async (t) => {
  const meta = await new Transformer(WITH_EXIF_JPG).metadata(true)
  t.is(meta.orientation, 5)
  t.truthy(meta.exif)
  t.true(Object.keys(meta.exif).length > 0)
})

// --- raw_pixels_sync() must apply staged transforms like every other *_sync
// encoder (adversarial-review finding F2, MEDIUM, #158) ---
test('rawPixelsSync() reflects resize, matching async rawPixels() (#158, F2)', async (t) => {
  const sm = new Transformer(PNG).resize(256).metadataSync()
  const channels = 4 // PNG fixture decodes to RGBA8
  const expected = sm.width * sm.height * channels
  const syncLen = new Transformer(PNG).resize(256).rawPixelsSync().length
  const asyncLen = (await new Transformer(PNG).resize(256).rawPixels()).length
  t.is(syncLen, asyncLen, 'sync raw pixels match async raw pixels')
  t.is(syncLen, expected, 'sync raw pixels length == width*height*channels of resized dims')
})

test('rawPixelsSync() reflects crop (#158, F2)', async (t) => {
  const sm = new Transformer(PNG).crop(0, 0, 100, 50).metadataSync()
  const channels = 4
  const expected = sm.width * sm.height * channels
  const syncLen = new Transformer(PNG).crop(0, 0, 100, 50).rawPixelsSync().length
  const asyncLen = (await new Transformer(PNG).crop(0, 0, 100, 50).rawPixels()).length
  t.is(syncLen, asyncLen)
  t.is(syncLen, expected)
})

// Sanity: a no-transform rawPixelsSync() is unchanged (matches the decoded dims).
test('rawPixelsSync() with no transform == decoded width*height*channels (#158, F2)', (t) => {
  const sm = new Transformer(PNG).metadataSync()
  const expected = sm.width * sm.height * 4
  t.is(new Transformer(PNG).rawPixelsSync().length, expected)
})

// --- Transformer reuse must be idempotent: encode must NOT mutate the shared
// cached decode, so the staged transforms apply exactly once on every call
// (adversarial-review round 2; encode on a clone / no cache mutation, #158) ---

// crop: metadata before an encode == metadata after the encode (no double-crop).
test('reuse: crop metadata is stable across an encode (no cache mutation, #158)', (t) => {
  const transformer = new Transformer(PNG).crop(10, 10, 100, 80)
  const before = transformer.metadataSync()
  t.is(before.width, 100)
  t.is(before.height, 80)
  // Encoding must not re-crop the cached decode in place.
  transformer.pngSync()
  const after = transformer.metadataSync()
  t.is(after.width, 100, 'crop applied once, not re-cropped by the prior encode')
  t.is(after.height, 80)
  // rawPixels length stays consistent with 100x80 across calls.
  const channels = 4 // PNG fixture decodes to RGBA8
  t.is(transformer.rawPixelsSync().length, 100 * 80 * channels)
  t.is(transformer.rawPixelsSync().length, 100 * 80 * channels)
})

// two encodes on one instance must produce the same dimensions.
test('reuse: two encodes on one instance produce identical dims (#158)', (t) => {
  const transformer = new Transformer(PNG).crop(10, 10, 100, 80)
  const d1 = new Transformer(transformer.pngSync()).metadataSync()
  const d2 = new Transformer(transformer.pngSync()).metadataSync()
  t.is(d1.width, 100)
  t.is(d1.height, 80)
  t.is(d2.width, d1.width, 'second encode is not double-cropped')
  t.is(d2.height, d1.height)
})

// no-transform encode borrows the cached decode read-only; encoding twice on the
// same instance must yield byte-identical output (borrow path leaves cache intact, PR #218).
test('reuse: no-transform encode borrows cache, two encodes are byte-identical (#158)', (t) => {
  const transformer = new Transformer(PNG)
  const first = transformer.pngSync()
  const second = transformer.pngSync()
  t.true(Buffer.from(first).equals(Buffer.from(second)), 'borrow path leaves the cached decode untouched')
})

// https://github.com/Brooooooklyn/Image/issues/42 — set an image's alpha (opacity).
// `opacity(factor)` multiplies the existing alpha by `factor` (0..1), like CSS opacity.
test('opacity(factor) multiplies the alpha channel (#42)', async (t) => {
  // Fully-opaque 2x2 RGBA (every alpha = 255).
  const opaque = Uint8Array.from([255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255])
  const raw = await Transformer.fromRgbaPixels(opaque, 2, 2).opacity(0.5).rawPixels()
  // Alpha halved (round(255 * 0.5) = 128); RGB untouched.
  t.deepEqual([raw[3], raw[7], raw[11], raw[15]], [128, 128, 128, 128])
  t.is(raw[0], 255)
  t.is(raw[1], 0)
  t.is(raw[2], 0)
})

test('opacity(0) is fully transparent, opacity(1) leaves alpha unchanged (#42)', async (t) => {
  const opaque = Uint8Array.from([10, 20, 30, 255])
  const zero = await Transformer.fromRgbaPixels(opaque, 1, 1).opacity(0).rawPixels()
  t.is(zero[3], 0)
  const one = await Transformer.fromRgbaPixels(opaque, 1, 1).opacity(1).rawPixels()
  t.is(one[3], 255)
})

test('opacity clamps factor above 1 (#42)', async (t) => {
  const opaque = Uint8Array.from([10, 20, 30, 200])
  const raw = await Transformer.fromRgbaPixels(opaque, 1, 1).opacity(2).rawPixels()
  // Clamped to 1.0, so the source alpha is preserved, never overflowing past 255.
  t.is(raw[3], 200)
})

test('opacity scales existing partial alpha (#42)', async (t) => {
  // Source alpha already 100; opacity(0.5) -> round(100 * 0.5) = 50.
  const semi = Uint8Array.from([10, 20, 30, 100])
  const raw = await Transformer.fromRgbaPixels(semi, 1, 1).opacity(0.5).rawPixels()
  t.is(raw[3], 50)
})

test('opacity converts an RGB source to RGBA in metadata (#42)', async (t) => {
  // JPEG decodes to Rgb8 (no alpha); opacity must promote it to Rgba8.
  const meta = await new Transformer(JPEG).opacity(0.5).metadata()
  t.is(meta.colorType, JsColorType.Rgba8)
})

// `adjustContrast` (and other value filters) map every channel including alpha, so
// opacity scales the SOURCE alpha captured before them — otherwise contrast mangles
// the alpha and the `new = old * factor` contract breaks. Regression for the Codex
// review on #42. Both positive and (the harder) negative contrast must hold.
test('opacity scales the source alpha regardless of a staged contrast filter (#42)', async (t) => {
  const opaque = Uint8Array.from([100, 120, 140, 255])
  const hi = await Transformer.fromRgbaPixels(opaque, 1, 1).opacity(0.25).adjustContrast(100).rawPixels()
  t.is(hi[3], 64, 'round(255 * 0.25) survives positive contrast')
  t.not(hi[0], 100, 'contrast still affects the RGB channels')
  // Negative contrast pulls 255 toward 128; opacity must still scale the original 255.
  const lo = await Transformer.fromRgbaPixels(opaque, 1, 1).opacity(0.5).adjustContrast(-50).rawPixels()
  t.is(lo[3], 128, 'round(255 * 0.5) survives negative contrast')
})

// A spatial filter (blur) feathers the alpha channel on purpose, so opacity must
// scale that FEATHERED alpha — not restore the pre-blur hard mask. adjustContrast's
// alpha change is undone right after it runs, so spatial filters always feather the
// true alpha. Regression for the Codex review on #42.
test('opacity keeps a spatial filter (blur) alpha feathering (#42)', async (t) => {
  // 4x1 with a hard alpha edge: [0, 0, 255, 255]. blur softens the boundary.
  const edge = Uint8Array.from([10, 10, 10, 0, 10, 10, 10, 0, 10, 10, 10, 255, 10, 10, 10, 255])
  const raw = await Transformer.fromRgbaPixels(edge, 4, 1).blur(1.2).opacity(0.5).rawPixels()
  const alpha = [raw[3], raw[7], raw[11], raw[15]]
  t.true(alpha[1] > 0, 'blur feathering reaches the transparent side (not a hard 0)')
  t.true(alpha[2] < 128, 'blur feathering softens the opaque side (not a hard 128)')
  t.true(alpha[0] <= alpha[1] && alpha[1] <= alpha[2] && alpha[2] <= alpha[3], 'monotonic gradient')
})

// The hardest case: adjustContrast AND a spatial filter staged together. Contrast
// mangles alpha, but its change is reverted right after it runs, so the LATER blur
// still feathers the true alpha and opacity scales that feathered result. The earlier
// fix (snapshot whenever contrast is present, restore at opacity time) collapsed this
// back to the hard mask. Regression for the Cursor/Codex review on #42 (commit 917d261).
test('opacity keeps blur feathering even when adjustContrast is also staged (#42)', async (t) => {
  const edge = Uint8Array.from([10, 10, 10, 0, 10, 10, 10, 0, 10, 10, 10, 255, 10, 10, 10, 255])
  const raw = await Transformer.fromRgbaPixels(edge, 4, 1).adjustContrast(100).blur(1.2).opacity(0.5).rawPixels()
  const alpha = [raw[3], raw[7], raw[11], raw[15]]
  t.true(alpha[1] > 0, 'blur feathering reaches the transparent side despite contrast')
  t.true(alpha[2] < 128, 'blur feathering softens the opaque side despite contrast')
  t.true(alpha[0] <= alpha[1] && alpha[1] <= alpha[2] && alpha[2] <= alpha[3], 'monotonic gradient despite contrast')
})

// Grayscale (LumaA) path: grayscale() yields a LumaA image, so these exercise the
// alpha-preserving contrast/huerotate helpers on a non-RGB color model in the CI test
// path. adjustContrast must not touch the alpha that opacity scales.
test('opacity on a grayscale (LumaA) source preserves alpha through contrast (#42)', async (t) => {
  const gray = Uint8Array.from([120, 120, 120, 200])
  const raw = await Transformer.fromRgbaPixels(gray, 1, 1).grayscale().adjustContrast(80).opacity(0.5).rawPixels()
  // alpha = round(200 * 0.5) = 100, independent of the staged contrast.
  t.is(raw[3], 100, 'contrast must not change the alpha opacity scales on the LumaA path')
})

// Hue rotation of grayscale has no hue to rotate: the luma must survive (the crate
// emitted garbage by treating luma/alpha as RGB). opacity(1) promotes LumaA -> RGBA so
// rawPixels gives R=G=B=luma.
test('huerotate leaves a grayscale (LumaA) luma unchanged (#42)', async (t) => {
  const gray = Uint8Array.from([120, 120, 120, 255])
  const raw = await Transformer.fromRgbaPixels(gray, 1, 1).grayscale().huerotate(90).opacity(1).rawPixels()
  t.true(Math.abs(raw[0] - 120) <= 1, `grayscale R preserved through huerotate; got ${raw[0]}`)
  t.true(Math.abs(raw[2] - 120) <= 1, `grayscale B preserved through huerotate; got ${raw[2]}`)
  t.is(raw[3], 255, 'alpha preserved')
})

// The #42 "overlap two images without hiding the bottom" use case: fade the TOP
// image with opacity, then composite it over the bottom with overlay. The bottom
// must remain visible through the now semi-transparent top.
test('opacity on the overlay source blends, keeping the bottom visible (#42)', async (t) => {
  const blueOpaque = Uint8Array.from([0, 0, 255, 255])
  const redOpaque = Uint8Array.from([255, 0, 0, 255])
  // Fade the red top to ~50% and encode it for use as an overlay layer.
  const fadedTop = await Transformer.fromRgbaPixels(redOpaque, 1, 1).opacity(0.5).png()
  const raw = await Transformer.fromRgbaPixels(blueOpaque, 1, 1).overlay(fadedTop, 0, 0).rawPixels()
  // Result is a red/blue blend: the top contributes red AND the bottom blue still
  // shows through (neither pure red nor pure blue).
  t.true(raw[0] > 100, 'top red contributes')
  t.true(raw[2] > 100, 'bottom blue is not hidden')
  // Compositing over an opaque bottom stays (essentially) opaque; the image crate's
  // integer "over" blend can round 255 down by 1.
  t.true(raw[3] >= 254, 'composite over an opaque bottom stays opaque')
})

// rotate: metadata before == metadata after a rawPixels()/encode (no double-rotate).
test('reuse: rotate metadata is stable across raw pixels + encode (#158)', async (t) => {
  const buffer = await fs.readFile(join(ORIENTATION_DIR, 'orientation_6.jpg'))
  const transformer = new Transformer(buffer).rotate()
  // Cross-check the upright dims against this instance's own first encode round-trip.
  const upright = new Transformer(transformer.pngSync()).metadataSync()
  t.is(upright.width, CANONICAL_WIDTH)
  t.is(upright.height, CANONICAL_HEIGHT)

  const before = transformer.metadataSync()
  t.is(before.width, upright.width)
  t.is(before.height, upright.height)
  // A raw-pixel read (an encode) must not rotate the cached decode in place.
  transformer.rawPixelsSync()
  const after = transformer.metadataSync()
  t.is(after.width, upright.width, 'rotate applied once, not re-rotated by the prior encode')
  t.is(after.height, upright.height)
})

// composite() with a Multiply blend: two mid-grays multiply to ~quarter brightness.
// 0.502^2 * 255 ≈ 64. Alpha stays fully opaque.
test('composite Multiply halves two mid-grays (#138)', async (t) => {
  const gray = Uint8Array.from([128, 128, 128, 255])
  const topPng = await Transformer.fromRgbaPixels(gray, 1, 1).png()
  const raw = await Transformer.fromRgbaPixels(gray, 1, 1).composite(topPng, { blend: BlendMode.Multiply }).rawPixels()
  t.true(raw[0] >= 63 && raw[0] <= 65, `Multiply of two mid-grays ~= 64; got ${raw[0]}`)
  t.is(raw[3], 255, 'opaque base stays opaque')
})

// composite() with Gravity.SouthEast anchors a small overlay at the bottom-right corner,
// leaving the rest of the base untouched.
test('composite Gravity.SouthEast places the overlay bottom-right (#138)', async (t) => {
  const base = Uint8Array.from(Array.from({ length: 4 * 4 }, () => [0, 0, 0, 255]).flat())
  const top = Uint8Array.from(Array.from({ length: 2 * 2 }, () => [10, 20, 30, 255]).flat())
  const topPng = await Transformer.fromRgbaPixels(top, 2, 2).png()
  const raw = await Transformer.fromRgbaPixels(base, 4, 4).composite(topPng, { gravity: Gravity.SouthEast }).rawPixels()
  // bottom-right pixel (3,3) -> offset (3*4+3)*4 = 60 carries the overlay color.
  t.is(raw[60], 10)
  t.is(raw[61], 20)
  t.is(raw[62], 30)
  t.is(raw[63], 255)
  // top-left pixel (0,0) -> offset 0 is untouched base color.
  t.is(raw[0], 0)
  t.is(raw[1], 0)
  t.is(raw[2], 0)
  t.is(raw[3], 255)
})

test('composite clearing modes clear pixels outside a sub-base overlay (sharp parity #138)', async (t) => {
  // sharp places the overlay on a full transparent canvas; DestIn keeps dest only where the overlay
  // covers, clearing the rest to transparent. RGBA base so the output keeps alpha.
  const W = 4,
    H = 4
  const base = new Uint8Array(W * H * 4)
  for (let i = 0; i < W * H; i++) {
    base.set([20 + i * 10, 200 - i * 8, 50 + i * 5, 255], i * 4)
  }
  const overlay = await Transformer.fromRgbaPixels(Uint8Array.from([255, 255, 255, 255]), 1, 1).png()
  const raw = await Transformer.fromRgbaPixels(base.slice(), W, H)
    .composite(overlay, { left: 0, top: 0, blend: BlendMode.DestIn })
    .rawPixels()
  const at = (x, y) => Array.from(raw.slice((y * W + x) * 4, (y * W + x) * 4 + 4))
  t.deepEqual(at(0, 0), [20, 200, 50, 255], 'covered pixel keeps the destination (DestIn)')
  t.deepEqual(at(3, 3), [0, 0, 0, 0], 'uncovered pixel is cleared to transparent (matches sharp)')
})

// composite() with tile: true repeats the overlay across the whole base.
test('composite tile covers the whole base (#138)', async (t) => {
  const base = Uint8Array.from(Array.from({ length: 4 * 4 }, () => [50, 60, 70, 255]).flat())
  const top = Uint8Array.from(Array.from({ length: 2 * 2 }, () => [10, 20, 30, 255]).flat())
  const topPng = await Transformer.fromRgbaPixels(top, 2, 2).png()
  const raw = await Transformer.fromRgbaPixels(base, 4, 4).composite(topPng, { tile: true }).rawPixels()
  for (let i = 0; i < 16; i++) {
    const o = i * 4
    t.is(raw[o], 10, `pixel ${i} R`)
    t.is(raw[o + 1], 20, `pixel ${i} G`)
    t.is(raw[o + 2], 30, `pixel ${i} B`)
    t.is(raw[o + 3], 255, `pixel ${i} A`)
  }
})

// composite() with BlendMode.DestOver keeps the (opaque) backdrop: Fa = 1 - ab = 0,
// so the base shows through unchanged.
test('composite DestOver keeps the opaque backdrop (#138)', async (t) => {
  const red = Uint8Array.from([255, 0, 0, 255])
  const blue = Uint8Array.from([0, 0, 255, 255])
  const topPng = await Transformer.fromRgbaPixels(blue, 1, 1).png()
  const raw = await Transformer.fromRgbaPixels(red, 1, 1).composite(topPng, { blend: BlendMode.DestOver }).rawPixels()
  t.is(raw[0], 255)
  t.is(raw[1], 0)
  t.is(raw[2], 0)
  t.is(raw[3], 255)
})

test('composite chains preserve intermediate alpha on an opaque base (#138)', async (t) => {
  // RGB8 (no-alpha) base from a JPEG decode
  const baseJpeg = await fs.readFile(join(ROOT_DIR, 'un-optimized.jpg'))
  const px = (n, c) => Uint8Array.from(Array.from({ length: n * n }, () => c).flat())
  const red = await Transformer.fromRgbaPixels(px(40, [255, 0, 0, 255]), 40, 40).png()
  const green = await Transformer.fromRgbaPixels(px(40, [0, 255, 0, 255]), 40, 40).png()
  const raw = await new Transformer(baseJpeg)
    .composite(red, { left: 0, top: 0, blend: BlendMode.DestOut })
    .composite(green, { left: 0, top: 0, blend: BlendMode.DestOver })
    .rawPixels()
  // The DestOver fills the hole DestOut punched -> green, not flattened black.
  t.true(raw[1] > 200 && raw[0] < 60 && raw[2] < 60, `expected green at (0,0), got [${raw[0]},${raw[1]},${raw[2]}]`)
})

test('composite Dest preserves destination color stored under alpha 0 (#138)', async (t) => {
  // Base carries non-black color under a fully-transparent alpha; Dest ignores the overlay, so
  // those covered pixels must be preserved exactly (integer path parity with the f32 path).
  const n = 8
  const base = Uint8Array.from(Array.from({ length: n * n }, () => [200, 100, 50, 0]).flat())
  const top = await Transformer.fromRgbaPixels(
    Uint8Array.from(Array.from({ length: n * n }, () => [255, 255, 255, 255]).flat()),
    n,
    n,
  ).png()
  const raw = await Transformer.fromRgbaPixels(base, n, n)
    .composite(top, { left: 0, top: 0, blend: BlendMode.Dest })
    .rawPixels()
  t.deepEqual(
    Array.from(raw.slice(0, 4)),
    [200, 100, 50, 0],
    `Dest must preserve color under alpha 0, got [${raw.slice(0, 4)}]`,
  )
})

test('composite alpha persists across an interleaved legacy overlay() on a no-alpha base (#138)', async (t) => {
  // Persistent-RGBA-across-the-whole-chain semantics (matches sharp's flatten-at-end model):
  // a DestOut hole survives a legacy overlay() and is still fillable by a later DestOver, instead
  // of being flattened to opaque black between items. RGB8 (no-alpha) base from a JPEG decode.
  const baseJpeg = await fs.readFile(join(ROOT_DIR, 'un-optimized.jpg'))
  const fill = (n, c) => Uint8Array.from(Array.from({ length: n * n }, () => c).flat())
  const opaque = await Transformer.fromRgbaPixels(fill(40, [10, 20, 30, 255]), 40, 40).png()
  const red50 = await Transformer.fromRgbaPixels(fill(40, [255, 0, 0, 128]), 40, 40).png()
  const green = await Transformer.fromRgbaPixels(fill(40, [0, 255, 0, 255]), 40, 40).png()
  const raw = await new Transformer(baseJpeg)
    .composite(opaque, { left: 0, top: 0, blend: BlendMode.DestOut }) // punch a transparent hole
    .overlay(red50, 0, 0) // legacy overlay sees the hole
    .composite(green, { left: 0, top: 0, blend: BlendMode.DestOver }) // fills behind -> green shows
    .rawPixels()
  // Green must show through (DestOver filled the still-translucent area). The old per-item-flatten
  // bug gave [128,0,0] (green lost). sharp gives ~[128,126,0]; allow tolerance.
  t.true(raw[1] > 100, `expected green to persist through the chain, got [${raw[0]},${raw[1]},${raw[2]}]`)
  t.true(raw[2] < 30, `blue should be ~0, got [${raw[0]},${raw[1]},${raw[2]}]`)
})

// composite() opacity fades the OVERLAY, so a 50%-faded red over blue blends to ~purple.
test('composite opacity fades the overlay (#138)', async (t) => {
  const blue = Uint8Array.from([0, 0, 255, 255])
  const red = Uint8Array.from([255, 0, 0, 255])
  const topPng = await Transformer.fromRgbaPixels(red, 1, 1).png()
  const raw = await Transformer.fromRgbaPixels(blue, 1, 1).composite(topPng, { opacity: 0.5 }).rawPixels()
  t.true(raw[0] >= 127 && raw[0] <= 129, `faded red ~= 128; got ${raw[0]}`)
  t.true(raw[2] >= 127 && raw[2] <= 129, `remaining blue ~= 128; got ${raw[2]}`)
  t.is(raw[3], 255, 'opaque base stays opaque')
})

// sharp parity: with NO options the overlay anchors at the CENTRE of the base. A 2x2 top on a
// 4x4 base lands at (1,1)..(2,2), so the centre pixel is painted and the corner is untouched.
test('composite default placement is the centre of the base (#138)', async (t) => {
  const base = Uint8Array.from(Array.from({ length: 4 * 4 }, () => [0, 0, 0, 255]).flat())
  const top = Uint8Array.from(Array.from({ length: 2 * 2 }, () => [10, 20, 30, 255]).flat())
  const topPng = await Transformer.fromRgbaPixels(top, 2, 2).png()
  const raw = await Transformer.fromRgbaPixels(base, 4, 4).composite(topPng).rawPixels()
  // centre pixel (2,2) -> offset (2*4+2)*4 = 40 carries the overlay color.
  t.is(raw[40], 10)
  t.is(raw[41], 20)
  t.is(raw[42], 30)
  t.is(raw[43], 255)
  // corner (0,0) -> offset 0 stays the untouched base color.
  t.is(raw[0], 0)
  t.is(raw[1], 0)
  t.is(raw[2], 0)
  t.is(raw[3], 255)
})

// sharp parity: `left` and `top` must be provided together — supplying exactly one throws.
test('composite throws when only one of left/top is set (#138)', async (t) => {
  const top = Uint8Array.from([10, 20, 30, 255])
  const topPng = await Transformer.fromRgbaPixels(top, 1, 1).png()
  const base = Uint8Array.from([0, 0, 0, 255])
  t.throws(() => Transformer.fromRgbaPixels(base, 1, 1).composite(topPng, { left: 1 }))
  t.throws(() => Transformer.fromRgbaPixels(base, 1, 1).composite(topPng, { top: 1 }))
})

// A non-finite opacity is sanitized to 1.0 (identity), matching opacity()/apply_opacity — the
// overlay applies in full instead of corrupting the result to black/NaN.
test('composite sanitizes NaN opacity to a full overlay (#138)', async (t) => {
  const blue = Uint8Array.from([0, 0, 255, 255])
  const red = Uint8Array.from([255, 0, 0, 255])
  const topPng = await Transformer.fromRgbaPixels(red, 1, 1).png()
  const raw = await Transformer.fromRgbaPixels(blue, 1, 1).composite(topPng, { opacity: NaN }).rawPixels()
  t.true(raw[0] >= 254, `NaN opacity -> full red overlay; got ${raw[0]}`)
  t.true(raw[2] <= 1, `blue fully covered; got ${raw[2]}`)
  t.is(raw[3], 255, 'opaque base stays opaque')
})

// sharp parity: composite() rejects an overlay larger than the base in either dimension, throwing
// "Image to composite must have same dimensions or smaller". Legacy overlay() keeps its historical
// silent clipping and must NOT throw on the same oversized top.
test('composite rejects an oversized overlay while overlay() clips (#138)', async (t) => {
  const base = Uint8Array.from(Array.from({ length: 2 * 2 }, () => [0, 0, 0, 255]).flat())
  const top = Uint8Array.from(Array.from({ length: 4 * 4 }, () => [10, 20, 30, 255]).flat())
  const topPng = await Transformer.fromRgbaPixels(top, 4, 4).png()
  const err = await t.throwsAsync(() => Transformer.fromRgbaPixels(base, 2, 2).composite(topPng).png())
  t.true(
    /same dimensions or smaller/.test(err.message),
    `oversized composite must report the sharp error; got ${err && err.message}`,
  )
  // Legacy overlay() with the same oversized top clips instead of throwing.
  await t.notThrowsAsync(() => Transformer.fromRgbaPixels(base, 2, 2).overlay(topPng, 0, 0).png())
})
