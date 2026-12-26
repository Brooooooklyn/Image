import { promises as fs } from 'node:fs'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { deflateSync } from 'node:zlib'

import test from 'ava'

import { losslessCompressPng, losslessCompressPngSync, pngQuantize, compressJpeg, Transformer } from '../index.js'

const ROOT_DIR = join(fileURLToPath(import.meta.url), '..', '..', '..', '..')

const PNG = await fs.readFile(join(ROOT_DIR, 'un-optimized.png'))
const JPEG = await fs.readFile(join(ROOT_DIR, 'un-optimized.jpg'))
const GAMA = await fs.readFile(join(ROOT_DIR, 'image-with-gama.png'))

test('should be able to lossy optimize png image which has gama chunk', async (t) => {
  if (process.env.NAPI_RS_FORCE_WASI) {
    t.pass()
    return
  }
  const dest = await pngQuantize(GAMA, { speed: 5, maxQuality: 1, minQuality: 1 })
  // pngQuantize deliberately assumes sRGB and ignores the gAMA chunk (matches the
  // PNG spec's lowest-precedence treatment of gAMA, and browsers / libvips / sharp).
  // Assert it produces a real, SMALLER PNG of the SAME dimensions as the actual
  // gAMA-tagged input — not merely smaller than an unrelated 1.2 MB reference file.
  t.true(dest.length < GAMA.length, 'shrinks the actual gAMA input')
  // pngDimensions() also validates the PNG signature + IHDR, so this proves dest
  // is a decodable PNG whose width/height survived quantization unchanged.
  t.deepEqual(pngDimensions(dest), pngDimensions(GAMA), 'dimensions preserved')
})

// Read width/height straight from the PNG IHDR (big-endian u32 at byte 16/20).
// Deliberately avoids a native image dependency (e.g. sharp) so this spec always
// imports, even on a runtime where that optional native module cannot load.
function pngDimensions(buf) {
  const SIGNATURE = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]
  for (let i = 0; i < SIGNATURE.length; i++) {
    if (buf[i] !== SIGNATURE[i]) {
      throw new Error('not a PNG')
    }
  }
  return { width: buf.readUInt32BE(16), height: buf.readUInt32BE(20) }
}

// A PNG file from chunks of 32-bit numbers followed by bytes.
function pngFile(...chunks) {
  const parts = [Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a])]
  for (const [name, numbers = [], bytes = []] of chunks) {
    const content = Buffer.concat([Buffer.from(name), ...numbers.map(uint32), Buffer.from(bytes)])
    parts.push(uint32(content.length - 4), content, uint32(crc32(content)))
  }
  return Buffer.concat(parts)
}

function uint32(number) {
  const buffer = Buffer.alloc(4)
  buffer.writeUInt32BE(number)
  return buffer
}

function crc32(bytes) {
  let crc = 0xffffffff
  for (const byte of bytes) {
    crc ^= byte
    for (let bit = 0; bit < 8; bit++) {
      crc = (crc >>> 1) ^ (crc & 1 ? 0xedb88320 : 0)
    }
  }
  return ~crc >>> 0
}

test('should be able to lossless optimize png image', async (t) => {
  if (process.env.NAPI_RS_FORCE_WASI) {
    t.pass()
    return
  }
  const dest = await losslessCompressPng(PNG)
  t.true(dest.length < PNG.length)
})

test('should be able to lossy optimize png image', async (t) => {
  if (process.env.NAPI_RS_FORCE_WASI) {
    t.pass()
    return
  }
  const dest = await pngQuantize(PNG, { speed: 5, maxQuality: 1, minQuality: 1 })
  t.true(dest.length < PNG.length)
})

test('pngQuantize roundtrip preserves dimensions and shrinks file', async (t) => {
  if (process.env.NAPI_RS_FORCE_WASI) {
    t.pass()
    return
  }
  const { width, height } = pngDimensions(PNG)
  const dest = await pngQuantize(PNG, { maxQuality: 75 })
  const out = pngDimensions(dest)
  t.is(out.width, width)
  t.is(out.height, height)
  t.true(dest.length < PNG.length)
  // P2 size-lock: the quantized PNG is losslessly recompressed by the in-repo oxipng
  // pass. Recompression output on this fixture is ~262547 bytes; the bare lodepng
  // encode of the same index stream is ~278k+. Asserting < 270000 locks the oxipng
  // pass in: drop it and this fails (~278k > 270000). Loose enough to survive
  // quantizer drift (the Oklab remap emits a higher-fidelity — and slightly less
  // DEFLATE-friendly — index stream than the CIELAB pipeline this bound was first
  // calibrated on), tight enough to catch the recompression being skipped.
  t.true(dest.length < 270000, `expected recompressed < 270000, got ${dest.length}`)
})

test('pngQuantize shrinks the file at both low and high quality', async (t) => {
  if (process.env.NAPI_RS_FORCE_WASI) {
    t.pass()
    return
  }
  // Both a small and a large palette must produce a smaller PNG than the input.
  // Final byte size is an emergent property of DEFLATE over the index stream, so
  // we do NOT assert an ordering between the two — only that both shrink.
  const low = await pngQuantize(PNG, { maxQuality: 20, minQuality: 0 })
  const high = await pngQuantize(PNG, { maxQuality: 99, minQuality: 0 })
  t.true(low.length < PNG.length)
  t.true(high.length < PNG.length)
})

test('pngQuantize with default options does not throw on a real photo', async (t) => {
  if (process.env.NAPI_RS_FORCE_WASI) {
    t.pass()
    return
  }
  // Regression guard: the default min_quality=70 gate must NOT reject an ordinary
  // photographic image. The quality metric is calibrated so a default 256-color
  // reduction clears 70 with margin.
  await t.notThrowsAsync(() => pngQuantize(PNG))
  const dest = await pngQuantize(PNG)
  t.true(dest.length < PNG.length)
})

test('pngQuantize honors posterization without throwing at default quality', async (t) => {
  if (process.env.NAPI_RS_FORCE_WASI) {
    t.pass()
    return
  }
  // posterization is an explicit lossy pre-step; it must not count against the
  // min_quality gate, so this must not throw at the default min_quality=70.
  await t.notThrowsAsync(() => pngQuantize(PNG, { posterization: 4 }))
})

test('pngQuantize throws when min quality is unreachable', async (t) => {
  if (process.env.NAPI_RS_FORCE_WASI) {
    t.pass()
    return
  }
  // A true-color photo cannot reach quality 100 in a 256-color palette, so the
  // min_quality gate must throw.
  await t.throwsAsync(() => pngQuantize(PNG, { minQuality: 100, maxQuality: 100 }))
})

test('pngQuantize rejects out-of-range options', async (t) => {
  if (process.env.NAPI_RS_FORCE_WASI) {
    t.pass()
    return
  }
  // Parity with the previous imagequant-backed API: invalid speed/quality bounds
  // must throw rather than being silently clamped.
  await t.throwsAsync(() => pngQuantize(PNG, { speed: 0 }))
  await t.throwsAsync(() => pngQuantize(PNG, { speed: 11 }))
  await t.throwsAsync(() => pngQuantize(PNG, { maxQuality: 101 }))
  await t.throwsAsync(() => pngQuantize(PNG, { minQuality: 200 }))
  await t.throwsAsync(() => pngQuantize(PNG, { minQuality: 80, maxQuality: 50 }))

  // `colors` overrides the maxQuality ramp entirely, so an inverted min>max
  // pair is not a validation error in that case — maxQuality is dead. If the
  // quality gate rejects anyway it must be a GenericFailure, never InvalidArg.
  const err = await pngQuantize(PNG, { colors: 16, minQuality: 80, maxQuality: 50 }).then(
    () => null,
    (e) => e,
  )
  t.not(err?.code, 'InvalidArg')
})

test('pngQuantize honors an explicit colors contract even when the file grows', async (t) => {
  if (process.env.NAPI_RS_FORCE_WASI) {
    t.pass()
    return
  }
  // A 4x4 truecolor PNG is tiny; the indexed re-encode carries PLTE chunk
  // overhead, so the quantized output can exceed the input. The never-grow
  // fallback would then return the ORIGINAL verbatim — silently dropping the
  // explicit `colors: 1` contract. With `colors` set the quantized result is
  // kept instead. Assert on DECODED pixels, not the container colortype:
  // oxipng's lossless reductions may collapse a 1-entry palette to truecolor.
  const px = new Uint8Array(4 * 4 * 4)
  for (let i = 0; i < 16; i++) {
    px[i * 4 + 0] = (i * 16) & 0xff
    px[i * 4 + 1] = (i * 37) & 0xff
    px[i * 4 + 2] = (i * 73) & 0xff
    px[i * 4 + 3] = 255
  }
  const tiny = Transformer.fromRgbaPixels(px, 4, 4).pngSync()
  const out = await pngQuantize(tiny, { colors: 1, minQuality: 0 })
  const tf = new Transformer(out)
  const { width, height } = tf.metadataSync()
  const raw = tf.rawPixelsSync()
  // raw is the decoded channel layout — RGB or RGBA depending on the
  // (losslessly-reduced) container type; stride derives from the byte count.
  const ch = raw.length / (width * height)
  const distinct = new Set()
  for (let i = 0; i < raw.length; i += ch) {
    let key = 0
    for (let c = 0; c < ch; c++) key = (key * 257 + raw[i + c]) >>> 0
    distinct.add(key)
  }
  t.is(distinct.size, 1, 'output decodes to exactly one color — not the 16-color original')
})

test('pngQuantize rejects a non-PNG (JPEG) input', async (t) => {
  if (process.env.NAPI_RS_FORCE_WASI) {
    t.pass()
    return
  }
  // pngQuantize is a PNG optimizer: a non-PNG buffer (here a JPEG) must be
  // rejected at decode rather than silently transcoded to a quantized PNG,
  // which would break the same-format contract callers rely on (MIME/extension
  // stay PNG). Guards against the decoder regressing to format-sniffing.
  //
  // Assert the error IDENTITY, not merely that it throws: code `InvalidArg`
  // plus the PNG-only decode message. This makes the test a canary — it fails
  // if the suite ever loads a stale prebuilt addon (whose decode path throws a
  // different "Read png info failed" message) instead of this freshly built one.
  await t.throwsAsync(() => pngQuantize(JPEG), {
    code: 'InvalidArg',
    message: /Decode png failed/,
  })
})

test('should be able to lossless optimize jpeg image', async (t) => {
  const dest = await compressJpeg(JPEG, { quality: 100 })
  t.true(dest.length < PNG.length)
})

test('should be able to lossy encode webp from png', (t) => {
  t.true(new Transformer(PNG).webpSync(90).length < PNG.length)
})

test('should be able to lossy encode webp from jpeg', (t) => {
  t.true(new Transformer(JPEG).webpSync(90).length < JPEG.length)
})

test('should be able to lossless encode webp from png', (t) => {
  t.true(new Transformer(PNG).webpLosslessSync().length < PNG.length)
})

test('should be able to lossless encode webp from jpeg', (t) => {
  t.notThrows(() => {
    new Transformer(JPEG).webpLosslessSync()
  })
})

test('should be able to encode avif from png', (t) => {
  t.true(
    new Transformer(PNG).avifSync({
      speed: 10,
      threads: 1,
    }).length < PNG.length,
  )
})

test('should be able to encode avif from jpeg', (t) => {
  t.true(
    new Transformer(JPEG).avifSync({
      speed: 10,
      threads: 1,
    }).length < JPEG.length,
  )
})

// Both files used to abort the process, because the size in a header was allocated without a limit.
const HUGE_HEADERS = {
  image: [pngFile(['IHDR', [0x7fffffff, 1000], [8, 6, 0, 0, 0]], ['IDAT', [0]], ['IEND']), /too much memory/],
  'animation frame': [
    pngFile(
      ['IHDR', [1, 1], [8, 6, 0, 0, 0]],
      ['acTL', [1, 0]],
      ['IDAT', [], deflateSync(new Uint8Array(5))],
      ['fcTL', [0, 2_000_000_000, 1000, 0, 0], [0, 1, 0, 1, 0, 0]],
      ['fdAT', [1], deflateSync(new Uint8Array(5))],
      ['IEND'],
    ),
    /animation frame is larger/,
  ],
}

for (const [name, [png, message]] of Object.entries(HUGE_HEADERS)) {
  test(`losslessCompressPng() rejects a huge ${name} instead of aborting`, async (t) => {
    if (process.env.NAPI_RS_FORCE_WASI) {
      t.pass()
      return
    }
    // Animation frames are only optimized with `force`, because the image itself cannot shrink.
    const options = { force: true, strip: false }
    t.throws(() => losslessCompressPngSync(png, options), { message })
    await t.throwsAsync(() => losslessCompressPng(png, options), { message })
  })
}
