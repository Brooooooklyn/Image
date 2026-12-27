---
title: 'API Reference'
description: 'Core methods and options for @napi-rs/image, with complete TypeScript declarations.'
---

# API Reference

This guide covers the main API in 1.17.0. If you use an older version, see [what is different in 1.16.1](#changes-in-1.17.0). The package ships complete [TypeScript declarations](https://github.com/Brooooooklyn/Image/blob/main/packages/binding/index.d.ts), including advanced quantization and compositing options. Everything is exported from the package root:

```ts
import {
  Transformer,
  losslessCompressPng,
  pngQuantize,
  compressJpeg,
  ChromaSubsampling,
  ResizeFilterType,
  ResizeFit,
  // …enums and option types
} from '@napi-rs/image'
```

Every async method also accepts a trailing `AbortSignal` to cancel in-flight work (omitted from signatures below for brevity).

## `Transformer`

Decode an image, optionally transform it, then encode to any supported format.

### Construction

```ts
new Transformer(input: Uint8Array)

// Single-use pipeline: lower peak memory when you need exactly one output, see below
Transformer.once(input: Uint8Array): Transformer

// CSS3 colors are accepted for the SVG background, e.g. 'rgba(255,255,255,.8)'
Transformer.fromSvg(input: string | Uint8Array, backgroundOrOptions?: string | SvgOptions | null): Transformer

Transformer.fromRgbaPixels(input: Uint8Array | Uint8ClampedArray, width: number, height: number): Transformer
```

`new Transformer(input)` keeps the decoded pixels, so it can produce several outputs from one decode, also in parallel. `Transformer.once(input)` hands them to its first output instead, which saves one full-size copy when transforms are applied:

```ts
const preview = await Transformer.once(input).rotate().fastResize({ width: 512 }).webp(80)
```

It supports the same transforms, metadata and encoders. The first encode or `rawPixels()` call consumes the pipeline, even if it fails or is aborted. Any later metadata or output call throws `Transformer already consumed`; create a new pipeline to retry.

> **Keep input buffers unchanged while they are in use.** To avoid a copy, `Transformer`, `overlay()`, `composite()` and the async [optimizers](#standalone-optimizers) read directly from the memory of the `Uint8Array` you pass. Do not write to it, transfer its `ArrayBuffer` (with the transfer list of `postMessage()` or `structuredClone()`, or `ArrayBuffer.prototype.transfer()`) or resize it before the last output is done. The process can crash if you do. Pass a copy (`new Uint8Array(input)`) if you need the buffer for something else. `Buffer.prototype.slice()` does not copy.

`fromRgbaPixels()` needs at least `width * height * 4` bytes and ignores the rest.

`fromSvg()` renders right away. It throws if that would take more than 8 GiB of memory (2 GiB on 32-bit systems and WASM), or if a compressed file expands to more than 128 MiB and 20 times its own size.

Images inside the SVG must be embedded as `data:` URLs. Files on the local disk, like `<image href="images/logo.png"/>`, are left out unless you set [`loadLocalImages`](#svgoptions). Images on the web are never loaded. **Versions before 1.17.0 always load local files**, so do not render untrusted SVGs with those.

> **`fromSvg()` is no sandbox.** A small malicious file can still use up memory and processor time. Render untrusted SVGs in a separate process with a time and memory limit, and do not enable `loadLocalImages` for them.

### Metadata

```ts
metadata(withExif?: boolean | null): Promise<Metadata>
metadataSync(withExif?: boolean | null): Metadata
```

`Metadata`:

| Field         | Type                     | Notes                                               |
| ------------- | ------------------------ | --------------------------------------------------- |
| `width`       | `number`                 |                                                     |
| `height`      | `number`                 |                                                     |
| `format`      | `string`                 | e.g. `'jpeg'`, `'png'`, `'webp'`, `'avif'`, `'jxl'` |
| `colorType`   | `JsColorType`            | see enum below                                      |
| `orientation` | `number?`                | EXIF orientation tag (1–8), if present              |
| `exif`        | `Record<string,string>?` | only when `withExif` is `true`                      |

### Encoders

All encoders return a `Promise<Buffer>` (async) or `Buffer` (sync). The async variants run on a background thread pool.

A browser page's main thread is not allowed to wait. While another call on the same `Transformer` is still decoding, a `*Sync` call there throws `Image cache is busy`. Await the pending call first, or use the async methods.

```ts
webp(qualityFactor?: number | null): Promise<Buffer>   // 0–100; lower = smaller
webpSync(qualityFactor?: number | null): Buffer
webpLossless(): Promise<Buffer>
webpLosslessSync(): Buffer

avif(options?: AvifConfig | null): Promise<Buffer>
avifSync(options?: AvifConfig | null): Buffer

heic(options?: HeicConfig | null): Promise<Buffer>     // macOS / Windows with an OS codec
heicSync(options?: HeicConfig | null): Buffer

png(options?: PngEncodeOptions | null): Promise<Buffer>
pngSync(options?: PngEncodeOptions | null): Buffer

jpeg(quality?: number | null): Promise<Buffer>         // default 90
jpegSync(quality?: number | null): Buffer

// also: bmp, ico, tiff, pnm, tga — each with a *Sync variant, no options
```

```ts
// raw pixels, native-endian byte slice
rawPixels(): Promise<Buffer>
rawPixelsSync(): Buffer
```

The declared `farbfeld()` / `farbfeldSync()` methods reject in the published build because that codec is not enabled. See [format support](/docs#supported-formats) and [HEIC restrictions](/docs/formats#heic-and-heif).

### Transforms

Transforms configure the pipeline and return `this`. Work is applied when reading pixels or encoded output. `metadata()` reports the resulting size and color type without running it. The pipeline has a defined transform order; chaining is not a general-purpose sequence of arbitrary operations. Use a fresh `Transformer` for independent outputs.

| Method                                                     | Effect                                                                                        |
| ---------------------------------------------------------- | --------------------------------------------------------------------------------------------- |
| `rotate(orientation?: Orientation \| null)`                | Apply EXIF orientation. Passing an `Orientation` overrides the embedded EXIF value.           |
| `resize(widthOrOptions, height?, filter?, fit?)`           | High-quality resize. See [`ResizeFilterType`](#resizefiltertype) / [`ResizeFit`](#resizefit). |
| `fastResize(options: FastResizeOptions)`                   | Faster SIMD resize with a different filter set ([`FastResizeFilter`](#fastresizefilter)).     |
| `crop(x, y, width, height)`                                | Cut out the bounding rectangle.                                                               |
| `overlay(onTop: Uint8Array, x, y)`                         | Composite another encoded image at `(x, y)`.                                                  |
| `composite(onTop: Uint8Array, options?: CompositeOptions)` | Place one overlay with blend, gravity, tiling and opacity options.                            |
| `blur(sigma)`                                              | Gaussian blur; `sigma` controls the amount (0–1000).                                          |
| `unsharpen(sigma, threshold)`                              | Unsharp mask sharpening; `sigma` as in `blur`.                                                |
| `filter3x3(kernel: number[])`                              | Convolve with a 3×3 kernel (9 values).                                                        |
| `grayscale()`                                              | Convert to grayscale.                                                                         |
| `invert()`                                                 | Invert all colors.                                                                            |
| `adjustContrast(contrast)`                                 | + increases contrast, − decreases.                                                            |
| `brighten(brightness)`                                     | + brightens, − darkens. A whole number: white is 255 (8-bit), 65535 (16-bit) or 1 (float).    |
| `huerotate(hue)`                                           | Rotate hue by degrees (0/360 are no-ops), like CSS `hue-rotate()`.                            |
| `opacity(factor)`                                          | Multiply the alpha channel by `factor` (0–1), like CSS `opacity`. Keeps the bit depth.        |

`resize` signature:

```ts
resize(
  widthOrOptions: number | ResizeOptions,
  height?: number | null,
  filter?: ResizeFilterType | null,
  fit?: ResizeFit | null,
): this
```

## Standalone optimizers

Optimize encoded bytes and return new bytes of the **same** format. Output size depends on the image and options. Async variants take any `Uint8Array`; some sync variants are typed for `Buffer`.

```ts
losslessCompressPng(input: Uint8Array, options?: PNGLosslessOptions | null): Promise<Buffer>
losslessCompressPngSync(input: Buffer, options?: PNGLosslessOptions | null): Buffer

pngQuantize(input: Uint8Array, options?: PngQuantOptions | null): Promise<Buffer>
pngQuantizeSync(input: Uint8Array, options?: PngQuantOptions | null): Buffer

compressJpeg(input: Uint8Array, options?: JpegCompressOptions | null): Promise<Buffer>
compressJpegSync(input: Uint8Array, options?: JpegCompressOptions | null): Buffer
```

`losslessCompressPng()` rejects images that take more than 1 GiB uncompressed (512 MiB on 32-bit systems and WASM), like 16384×16385 RGBA pixels, unless the file has at least 1% of that size. 1-, 2- and 4-bit images that would exceed this at 8 bits keep their bit depth and interlacing.

## Option types

### `AvifConfig`

| Field               | Type                | Default   | Notes                                                                      |
| ------------------- | ------------------- | --------- | -------------------------------------------------------------------------- |
| `quality`           | `number`            | `80`      | 0–100; see the [color-conversion and precision limits](/docs/formats#avif) |
| `alphaQuality`      | `number`            | `90`      | 0–100, independent of color quality                                        |
| `speed`             | `number`            | `5`       | 1–10; higher favors speed over compression efficiency                      |
| `threads`           | `number`            | CPU count | `0` asks the codec to select automatically                                 |
| `chromaSubsampling` | `ChromaSubsampling` | `Yuv444`  | `Yuv420` reduces chroma resolution; compare output quality                 |

### `HeicConfig`

| Field      | Type     | Default                               | Notes                                          |
| ---------- | -------- | ------------------------------------- | ---------------------------------------------- |
| `quality`  | `number` | `80`                                  | 0–100; macOS clamps 90–100 to the same ceiling |
| `bitDepth` | `number` | Follows source on macOS; 8 on Windows | 8 or 10; Windows rejects 10                    |

Requires macOS or Windows with the OS codec. See the [HEIC guide](/docs/formats#heic-and-heif) for alpha, color and precision restrictions.

### `JpegCompressOptions`

| Field           | Type      | Default | Notes                                                                                    |
| --------------- | --------- | ------- | ---------------------------------------------------------------------------------------- |
| `quality`       | `number`  | `100`   | 100 = lossless re-compress (note: differs from `Transformer.jpeg`, which defaults to 90) |
| `optimizeScans` | `boolean` | `true`  | MozJPEG scan optimization on the quality-100 path                                        |

### `PngEncodeOptions`

| Field             | Type              | Default    |
| ----------------- | ----------------- | ---------- |
| `compressionType` | `CompressionType` | `Default`  |
| `filterType`      | `FilterType`      | `NoFilter` |

### `PNGLosslessOptions`

| Field                | Type             | Default | Notes                                               |
| -------------------- | ---------------- | ------- | --------------------------------------------------- |
| `fixErrors`          | `boolean`        | `false` | Try to repair a malformed input instead of erroring |
| `force`              | `boolean`        | `false` | Write output even with no size improvement          |
| `filter`             | `PngRowFilter[]` | —       | Which row filters to try                            |
| `bitDepthReduction`  | `boolean`        | `true`  |                                                     |
| `colorTypeReduction` | `boolean`        | `true`  |                                                     |
| `paletteReduction`   | `boolean`        | `true`  |                                                     |
| `grayscaleReduction` | `boolean`        | `true`  |                                                     |
| `idatRecoding`       | `boolean`        | `true`  | Forced on if any reduction runs                     |
| `strip`              | `boolean`        | `false` | Remove all non-critical chunks                      |

### `PngQuantOptions`

| Field           | Type     | Default | Notes                                           |
| --------------- | -------- | ------- | ----------------------------------------------- |
| `minQuality`    | `number` | `70`    | 0–100                                           |
| `maxQuality`    | `number` | `99`    | 0–100                                           |
| `speed`         | `number` | `5`     | 1–10, higher = faster but lower quality         |
| `posterization` | `number` | —       | Least-significant bits to drop (retro palettes) |

### `SvgOptions`

| Option            | Type      | Default | Description                                                                                                                                                                                         |
| ----------------- | --------- | ------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `background`      | `string`  | —       | CSS3 color, e.g. `'rgba(255,255,255,.8)'`. Transparent by default.                                                                                                                                  |
| `loadLocalImages` | `boolean` | `false` | Load image files from the local disk that the SVG links to. Relative paths start at the current working directory (WASM: at the root of the file system). Only enable this for SVGs that you trust. |

```ts
Transformer.fromSvg(svg, { background: 'white', loadLocalImages: true })
```

### `ResizeOptions` / `FastResizeOptions`

```ts
interface ResizeOptions {
  width: number
  height?: number
  filter?: ResizeFilterType
  fit?: ResizeFit
}
interface FastResizeOptions {
  width: number
  height?: number
  filter?: FastResizeFilter
  fit?: ResizeFit
}
```

Leave out `height` to keep the source aspect ratio at the given `width`. This throws if the result would be larger than both the source and 2<sup>28</sup> pixels (16384×16384), so a 1×16000 image cannot turn into 1024×16384000 by accident. Pass a `height` to allow such a size. `fastResize()` also throws if a side of the source is longer than 2<sup>26</sup> pixels (2<sup>24</sup> on 32-bit systems and WASM), unless `fit` is `Cover`.

## Enums

### `ChromaSubsampling`

`Yuv444` (0, no subsampling) · `Yuv422` (1) · `Yuv420` (2, common for the web) · `Yuv400` (3, grayscale).

### `ResizeFilterType`

`Nearest` (0) · `Triangle` (1) · `CatmullRom` (2) · `Gaussian` (3) · `Lanczos3` (4).

### `FastResizeFilter`

`Box` (0) · `Bilinear` (1) · `Hamming` (2) · `CatmullRom` (3) · `Mitchell` (4) · `Lanczos3` (5).

### `ResizeFit`

`Cover` (0, default — preserve aspect, crop to fill) · `Fill` (1, stretch) · `Inside` (2, preserve aspect, fit within).

### `Orientation`

EXIF orientation values 1–8: `Horizontal` (1) · `MirrorHorizontal` (2) · `Rotate180` (3) · `MirrorVertical` (4) · `MirrorHorizontalAndRotate270Cw` (5) · `Rotate90Cw` (6) · `MirrorHorizontalAndRotate90Cw` (7) · `Rotate270Cw` (8).

### `CompressionType`

`Default` (0) · `Fast` (1) · `Best` (2).

### `FilterType`

`NoFilter` (0) · `Sub` (1) · `Up` (2) · `Avg` (3) · `Paeth` (4) · `Adaptive` (5).

### `PngRowFilter`

`None` (0) · `Sub` (1) · `Up` (2) · `Average` (3) · `Paeth` (4).

### `JsColorType`

`L8` (0) · `La8` (1) · `Rgb8` (2) · `Rgba8` (3) · `L16` (4) · `La16` (5) · `Rgb16` (6) · `Rgba16` (7) · `Rgb32F` (8) · `Rgba32F` (9).

## Changes in 1.17.0

These parts of the guide do not apply to 1.16.1. For versions before that, also see the [changelog](/changelog).

| API                                                           | 1.17.0                                                      | 1.16.1                                                                                                       |
| ------------------------------------------------------------- | ----------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------ |
| `Transformer.once()`                                          | New                                                         | Not available                                                                                                |
| Several calls on one `Transformer` at the same time           | Work in parallel                                            | **Throw or crash the process**, so await each call before the next one                                       |
| `fromSvg()`: local image files                                | Left out, unless `loadLocalImages` is `true`                | **Always loaded**, so do not render untrusted SVGs                                                           |
| `fromSvg()`: second argument                                  | Background or [`SvgOptions`](#svgoptions)                   | Background only; an object throws                                                                            |
| `fromSvg()`, `losslessCompressPng()`: extreme or broken files | Throw                                                       | Can crash the process                                                                                        |
| `fromRgbaPixels()`: buffer longer than needed                 | The rest is ignored                                         | `png()` and other encoders can crash the process                                                             |
| `resize()`, `fastResize()` without a `height`                 | Keep the requested width; throw if the result would be huge | Can be a few pixels off with `ResizeFit.Inside`; very long or thin images can fail or crash the process      |
| `fastResize()` with `ResizeFit.Cover`                         | Crops around the center                                     | Can crop off-center                                                                                          |
| `fastResize()`: translucent images                            | Correct colors                                              | Colors can be wrong where the transparency changes                                                           |
| `blur()`, `unsharpen()`: `sigma`                              | 0–1000, anything else throws                                | A negative value, `NaN`, or 0 in `unsharpen()` can crash the process; very small values can damage the image |
| `brighten()`: float images (HDR)                              | Keeps the detail                                            | Rounds to whole numbers                                                                                      |
| `avif()`: grayscale images with transparency                  | Keep the transparency                                       | Come out opaque                                                                                              |
