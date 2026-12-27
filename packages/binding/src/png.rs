use napi::bindgen_prelude::*;
use napi_derive::napi;
use rgb::FromSlice;

use crate::quantize;

#[napi]
#[derive(Default, Copy, Clone)]
pub enum CompressionType {
  /// Default compression level
  #[default]
  Default,
  /// Fast, minimal compression
  Fast,
  /// High compression level
  Best,
}

impl From<CompressionType> for image::codecs::png::CompressionType {
  fn from(compression_type: CompressionType) -> Self {
    match compression_type {
      CompressionType::Default => image::codecs::png::CompressionType::Default,
      CompressionType::Fast => image::codecs::png::CompressionType::Fast,
      CompressionType::Best => image::codecs::png::CompressionType::Best,
    }
  }
}

#[napi]
#[derive(Default, Clone, Copy)]
pub enum FilterType {
  /// No processing done, best used for low bit depth greyscale or data with a
  /// low color count
  #[default]
  NoFilter,
  /// Filters based on previous pixel in the same scanline
  Sub,
  /// Filters based on the scanline above
  Up,
  /// Filters based on the average of left and right neighbor pixels
  Avg,
  /// Algorithm that takes into account the left, upper left, and above pixels
  Paeth,
  /// Uses a heuristic to select one of the preceding filters for each
  /// scanline rather than one filter for the entire image
  Adaptive,
}

impl From<FilterType> for image::codecs::png::FilterType {
  fn from(filter: FilterType) -> Self {
    match filter {
      FilterType::NoFilter => image::codecs::png::FilterType::NoFilter,
      FilterType::Sub => image::codecs::png::FilterType::Sub,
      FilterType::Up => image::codecs::png::FilterType::Up,
      FilterType::Avg => image::codecs::png::FilterType::Avg,
      FilterType::Paeth => image::codecs::png::FilterType::Paeth,
      FilterType::Adaptive => image::codecs::png::FilterType::Adaptive,
    }
  }
}

#[napi(object)]
#[derive(Default)]
pub struct PngEncodeOptions {
  /// Default is `CompressionType::Default`
  pub compression_type: Option<CompressionType>,
  /// Default is `FilterType::NoFilter`
  pub filter_type: Option<FilterType>,
}

#[napi]
pub enum PngRowFilter {
  None,
  Sub,
  Up,
  Average,
  Paeth,
}

impl From<&PngRowFilter> for oxipng::FilterStrategy {
  fn from(value: &PngRowFilter) -> Self {
    match value {
      PngRowFilter::None => oxipng::FilterStrategy::NONE,
      PngRowFilter::Sub => oxipng::FilterStrategy::SUB,
      PngRowFilter::Up => oxipng::FilterStrategy::UP,
      PngRowFilter::Average => oxipng::FilterStrategy::AVERAGE,
      PngRowFilter::Paeth => oxipng::FilterStrategy::PAETH,
    }
  }
}

#[napi(object, js_name = "PNGLosslessOptions")]
#[derive(Default)]
pub struct PNGLosslessOptions {
  /// Attempt to fix errors when decoding the input file rather than returning an Err.
  /// Default: `false`
  pub fix_errors: Option<bool>,
  /// Write to output even if there was no improvement in compression.
  /// Default: `false`
  pub force: Option<bool>,
  /// Which filters to try on the file (0-5)
  pub filter: Option<Vec<PngRowFilter>>,
  /// Whether to attempt bit depth reduction
  /// Default: `true`
  pub bit_depth_reduction: Option<bool>,
  /// Whether to attempt color type reduction
  /// Default: `true`
  pub color_type_reduction: Option<bool>,
  /// Whether to attempt palette reduction
  /// Default: `true`
  pub palette_reduction: Option<bool>,
  /// Whether to attempt grayscale reduction
  /// Default: `true`
  pub grayscale_reduction: Option<bool>,
  /// Whether to perform IDAT recoding
  /// If any type of reduction is performed, IDAT recoding will be performed regardless of this setting
  /// Default: `true`
  pub idat_recoding: Option<bool>,
  /// Whether to remove ***All non-critical headers*** on PNG
  pub strip: Option<bool>,
}

/// `oxipng` allocates whatever size a header claims. 1 GiB is an RGBA image of 16384x16384. Accept
/// more only from a file that is large itself.
fn max_image_size(input: &[u8]) -> u128 {
  const MIN: u128 = if cfg!(target_pointer_width = "64") {
    1 << 30
  } else {
    1 << 29
  };
  MIN.max(input.len() as u128 * 100)
}

/// Check the headers for sizes that need too much memory and for types that `oxipng` cannot handle.
/// Everything else is left to `oxipng`. Returns whether it may also expand the pixels to 8 bits.
fn check_headers(input: &[u8]) -> Result<bool> {
  let error = |message: String| {
    let message = format!("Optimize failed: {message}");
    Err(Error::new(Status::InvalidArg, message))
  };
  let number = |data: &[u8], offset: usize| {
    let bytes = data.get(offset..)?.first_chunk::<4>()?;
    Some(u32::from_be_bytes(*bytes))
  };
  // `oxipng` uses the last header, wherever it is.
  let mut header: &[u8] = &[];
  let (mut frame_width, mut frame_height) = (0, 0);
  let mut rest = input.get(8..).unwrap_or_default();
  while let (Some(length), Some(name)) = (number(rest, 0), rest.get(4..8)) {
    let Some((data, next)) = rest[8..].split_at_checked(length as usize) else {
      break;
    };
    match name {
      b"IHDR" => header = data,
      b"fcTL" => {
        frame_width = frame_width.max(number(data, 4).unwrap_or(0));
        frame_height = frame_height.max(number(data, 8).unwrap_or(0));
      }
      b"IEND" => break,
      _ => {}
    }
    // Skip the checksum.
    rest = next.get(4..).unwrap_or_default();
  }
  let (Some(width), Some(height), [depth, color_type, ..]) = (
    number(header, 0),
    number(header, 4),
    header.get(8..).unwrap_or_default(),
  ) else {
    return Ok(true);
  };
  let channels = match color_type {
    0 | 3 => 1,
    4 => 2,
    2 => 3,
    _ => 4,
  };
  // This panics on a thread of `oxipng`, which aborts the process.
  if *depth < 8 && channels > 1 {
    return error(format!(
      "color type {color_type} does not allow a bit depth of {depth}"
    ));
  }
  let fits = |depth: u8| {
    // `oxipng` needs a byte per row even without a width.
    let row = (u128::from(width.max(1)) * channels * u128::from(depth)).div_ceil(8);
    row * u128::from(height) <= max_image_size(input)
  };
  if !fits(*depth) {
    return error(format!(
      "an image of {width}x{height} needs too much memory"
    ));
  }
  if frame_width > width || frame_height > height {
    return error("an animation frame is larger than the image".to_owned());
  }
  Ok(fits((*depth).max(8)))
}

fn optimize(input: &[u8], options: &PNGLosslessOptions) -> Result<Vec<u8>> {
  let mut options = to_oxipng_options(options);
  if !check_headers(input)? {
    // To reduce the bit depth or to remove the interlacing, `oxipng` expands the pixels to 8 bits.
    options.bit_depth_reduction = false;
    options.interlace = None;
  }
  // `oxipng` panics on some invalid files. That must not unwind into Node, which would abort.
  std::panic::catch_unwind(|| oxipng::optimize_from_memory(input, &options))
    .map_err(|_| Error::new(Status::InvalidArg, "Optimize failed: invalid PNG file"))?
    .map_err(|err| Error::new(Status::InvalidArg, format!("Optimize failed {err}")))
}

#[inline(always)]
fn to_oxipng_options(opt: &PNGLosslessOptions) -> oxipng::Options {
  oxipng::Options {
    fix_errors: opt.fix_errors.unwrap_or(false),
    force: opt.force.unwrap_or(false),
    filters: opt
      .filter
      .as_ref()
      .map(|v| v.iter().map(|i| i.into()).collect())
      .unwrap_or_else(|| {
        oxipng::IndexSet::from_iter([
          oxipng::FilterStrategy::NONE,
          oxipng::FilterStrategy::SUB,
          oxipng::FilterStrategy::UP,
          oxipng::FilterStrategy::AVERAGE,
          oxipng::FilterStrategy::PAETH,
        ])
      }),
    bit_depth_reduction: opt.bit_depth_reduction.unwrap_or(true),
    color_type_reduction: opt.color_type_reduction.unwrap_or(true),
    palette_reduction: opt.palette_reduction.unwrap_or(true),
    grayscale_reduction: opt.grayscale_reduction.unwrap_or(true),
    idat_recoding: opt.idat_recoding.unwrap_or(true),
    strip: opt
      .strip
      .map(|s| {
        if s {
          oxipng::StripChunks::All
        } else {
          oxipng::StripChunks::None
        }
      })
      .unwrap_or(oxipng::StripChunks::Safe),
    #[cfg(target_arch = "arm")]
    deflater: oxipng::Deflater::Libdeflater { compression: 12 },
    ..Default::default()
  }
}

#[napi]
pub fn lossless_compress_png_sync(
  input: Buffer,
  options: Option<PNGLosslessOptions>,
) -> Result<Buffer> {
  Ok(optimize(&input, &options.unwrap_or_default())?.into())
}

pub struct LosslessPngTask {
  input: Uint8Array,
  options: PNGLosslessOptions,
}

#[napi]
impl Task for LosslessPngTask {
  type Output = Vec<u8>;
  type JsValue = Buffer;

  fn compute(&mut self) -> Result<Self::Output> {
    optimize(&self.input, &self.options)
  }

  fn resolve(&mut self, _env: Env, output: Self::Output) -> Result<Self::JsValue> {
    Ok(output.into())
  }
}

#[napi]
pub fn lossless_compress_png(
  input: Uint8Array,
  options: Option<PNGLosslessOptions>,
  signal: Option<AbortSignal>,
) -> Result<AsyncTask<LosslessPngTask>> {
  Ok(AsyncTask::with_optional_signal(
    LosslessPngTask {
      input,
      options: options.unwrap_or_default(),
    },
    signal,
  ))
}

#[napi(object)]
#[derive(Default)]
pub struct PngQuantOptions {
  /// default is 70
  pub min_quality: Option<u32>,
  /// default is 99
  pub max_quality: Option<u32>,
  /// 1- 10
  /// Faster speeds generate images of lower quality, but may be useful for real-time generation of images.
  /// default: 5
  pub speed: Option<u32>,
  /// Number of least significant bits to ignore.
  /// Useful for generating palettes for VGA, 15-bit textures, or other retro platforms.
  pub posterization: Option<u32>,
  /// Explicit palette size, 1-256 (1 produces a single-color palette).
  /// When set, it takes precedence over the `maxQuality`-derived color-count
  /// ramp; `minQuality` still applies.
  /// Transparency exception: an image containing both transparent and visible
  /// pixels floors the palette at 2 entries (one exact a=0 + one visible).
  /// default: unset (palette size is derived from `maxQuality`)
  pub colors: Option<u32>,
  /// Use the zopfli deflater for the final oxipng re-encode instead of
  /// libdeflater: much slower, slightly smaller output. Changes the output
  /// bytes vs the default path (still lossless; deterministic for a fixed
  /// zopfli version). Requires the `png_quantize_zopfli` cargo feature —
  /// passing true without it returns an InvalidArg error.
  /// Default: `false`
  pub use_zopfli: Option<bool>,
  /// Shrink the palette after a quality-passing pass by merging near-duplicate
  /// / dead entries while `quality >= minQuality + 2` (bounded, deterministic).
  /// Meaningful on images whose real content is far below the ramp-derived
  /// palette size — e.g. a 20-color graphic quantized at 251 — where it trades
  /// extra CPU for a smaller palette (and usually a smaller file). Costs extra
  /// remap+score passes, so it is OFF by default and ignored when `colors` is
  /// set (an explicit count is a hard size contract).
  /// Default: `false`
  pub merge_down: Option<bool>,
}

#[napi]
pub fn png_quantize_sync(input: &[u8], options: Option<PngQuantOptions>) -> Result<Buffer> {
  let output = png_quantize_inner(input, &options.unwrap_or_default())?;
  Ok(output.into())
}

/// Decodes a PNG buffer to 8-bit RGBA pixels.
///
/// This function is extracted to support future refactoring and to guard against
/// accidental format-sniffing. It pins decoding to PNG format exclusively:
/// non-PNG inputs (e.g., JPEG, BMP, WebP) return an error rather than being
/// silently re-encoded as PNG, which would break the format contract (callers
/// rely on input format being PNG and output remaining PNG).
///
/// Valid PNGs of any color type or bit depth are normalized to 8-bit RGBA.
/// Returns the raw RGBA byte buffer (reinterpret with `as_rgba()`) plus width/height.
///
/// COLOR TRANSFER — deliberately sRGB: the quantizer scores color distance in
/// Oklab derived from a FIXED sRGB transfer (`lab::SRGB_TO_LINEAR`), and this
/// decode intentionally does NOT honor a `gAMA`/`sRGB`/`iCCP` chunk. This matches
/// the PNG spec's precedence (gAMA is the lowest-priority color chunk, overridden
/// by sRGB/iCCP) and how the web stack treats PNGs (browsers, libvips/sharp,
/// ImageMagick's default all normalize untagged/gAMA PNGs to sRGB). For the
/// overwhelmingly common sRGB-ish tag (`gAMA == 45455 ≈ 1/2.2`) the difference
/// from the sRGB piecewise curve is ~3 ΔE76 and shadow-only — below the
/// quantization step. A genuinely non-sRGB `gAMA` (e.g. linear `100000`) is the
/// rare, least-portable tail and is intentionally not special-cased here. NOTE:
/// the prior imagequant path DID pass a per-image gamma into `new_image` (it was
/// live, not dead code) — dropping it is an intentional sRGB-normalization
/// decision, not an oversight.
fn decode_rgba8(input: &[u8]) -> std::result::Result<(Vec<u8>, u32, u32), String> {
  let rgba = image::load_from_memory_with_format(input, image::ImageFormat::Png)
    .map_err(|err| err.to_string())?
    .to_rgba8();
  let (width, height) = (rgba.width(), rgba.height());
  Ok((rgba.into_raw(), width, height))
}

/// Validates the public quantization options against their documented ranges,
/// matching the previous imagequant-backed behavior, which rejected
/// out-of-range speed/quality values instead of silently clamping them.
fn validate_png_quant_options(o: &PngQuantOptions) -> Result<()> {
  if let Some(speed) = o.speed
    && !(1..=10).contains(&speed)
  {
    return Err(Error::new(
      Status::InvalidArg,
      format!("speed must be between 1 and 10, got {speed}"),
    ));
  }
  let min = o.min_quality.unwrap_or(70);
  let max = o.max_quality.unwrap_or(99);
  if min > 100 {
    return Err(Error::new(
      Status::InvalidArg,
      format!("minQuality must be between 0 and 100, got {min}"),
    ));
  }
  if max > 100 {
    return Err(Error::new(
      Status::InvalidArg,
      format!("maxQuality must be between 0 and 100, got {max}"),
    ));
  }
  // `colors` is an explicit palette size: 1 is legal (a single-color palette).
  // When set it overrides the `maxQuality`→color-count ramp in
  // `QuantizeConfig::from_options`, making `maxQuality` dead — so the
  // `minQuality > maxQuality` ordering check below is skipped in that case.
  // `minQuality` still applies as the acceptance gate.
  if let Some(colors) = o.colors
    && !(1..=256).contains(&colors)
  {
    return Err(Error::new(
      Status::InvalidArg,
      format!("colors must be between 1 and 256, got {colors}"),
    ));
  }
  if o.colors.is_none() && min > max {
    return Err(Error::new(
      Status::InvalidArg,
      format!("minQuality ({min}) must not exceed maxQuality ({max})"),
    ));
  }
  // `useZopfli` needs `Deflater::Zopfli`, which only exists when `oxipng/zopfli`
  // is compiled in (via `png_quantize_zopfli` or `oxipng_libdeflater`). Fail
  // loudly at validation time — before the decode/quantize work — rather than
  // silently falling back to libdeflater.
  #[cfg(not(any(feature = "png_quantize_zopfli", feature = "oxipng_libdeflater")))]
  if o.use_zopfli == Some(true) {
    return Err(Error::new(
      Status::InvalidArg,
      "useZopfli requires the `png_quantize_zopfli` cargo feature (enables oxipng/zopfli)",
    ));
  }
  Ok(())
}

#[inline(never)]
fn png_quantize_inner(input: &[u8], options: &PngQuantOptions) -> Result<Vec<u8>> {
  validate_png_quant_options(options)?;
  let (rgba_bytes, width, height) = decode_rgba8(input)
    .map_err(|err| Error::new(Status::InvalidArg, format!("Decode png failed {err}")))?;

  let cfg = quantize::QuantizeConfig::from_options(options);
  let out = quantize::quantize_rgba(rgba_bytes.as_rgba(), width as usize, height as usize, &cfg);
  if out.quality < cfg.min_quality {
    return Err(Error::new(
      Status::GenericFailure,
      format!(
        "Quantization quality {} below requested minimum {}",
        out.quality, cfg.min_quality
      ),
    ));
  }
  let palette = out.palette;
  let pixels = out.indices;
  let mut encoder = lodepng::Encoder::new();
  // Cheapen this encode: its bytes are almost always thrown away — the oxipng
  // pass below re-encodes from decoded pixels, and the lodepng output is only
  // kept when oxipng errors or fails to produce a smaller file. So emit the
  // cheapest VALID PNG lodepng can make:
  //  - `set_auto_convert(false)` skips `auto_choose_color`, a full-image
  //    histogram analysis that picks a minimal colortype/bitdepth. We keep the
  //    8-bit palette we set explicitly; oxipng's own reductions pick a smaller
  //    representation in the re-encode anyway.
  //  - `set_level(1)` replaces the default zlib level 7 with flate2's fastest
  //    still-compressing level (lodepng 3.x maps `set_level` onto flate2; the
  //    other legacy CompressSettings knobs are deprecated no-ops, and palette
  //    images already take the zero-filter path via `filter_palette_zero`).
  // CAVEAT: on the oxipng-error / not-smaller fallback path the returned bytes
  // may differ from before (weaker intermediate compression, always 8-bit
  // palette) — still a valid, lossless PNG. On the happy path (oxipng succeeds
  // and shrinks) the output is byte-identical to before, because oxipng decodes
  // pixels rather than reusing the compressed IDAT bytes.
  encoder.set_auto_convert(false);
  encoder.settings_mut().set_level(1);
  encoder.set_palette(palette.as_slice()).map_err(|err| {
    Error::new(
      Status::GenericFailure,
      format!("Set palette on png encoder {err}"),
    )
  })?;
  let output = encoder
    .encode(pixels.as_slice(), width as usize, height as usize)
    .map_err(|err| {
      Error::new(
        Status::GenericFailure,
        format!("Encode quantized png failed {err}"),
      )
    })?;

  // P2: losslessly recompress the quantized PNG with the in-repo oxipng pass.
  // The quantizer (palette/indices/quality gate) is untouched; this only re-encodes
  // the final PNG container/IDAT smaller. oxipng is lossless (decoded pixels, incl.
  // alpha, are unchanged) and `StripChunks::Safe` preserves tRNS, so partial alpha
  // survives. Keep the oxipng bytes ONLY if strictly smaller; on any error fall back
  // to the lodepng bytes — recompression must never fail or enlarge.
  //
  // DEDICATED, self-contained options (NOT the shared `to_oxipng_options`, which also
  // drives the public `losslessCompressPng` and only pins the level-12 deflater under
  // `#[cfg(target_arch = "arm")]`). Here the deflater is pinned EXPLICITLY and
  // UNCONDITIONALLY, so the recompress path takes no arch `cfg` branch: for a given
  // pinned toolchain + dep set (oxipng/libdeflater in `Cargo.lock`) the output is
  // deterministic and reproducible across targets — libdeflate's compressed-byte choice
  // is arch-independent, and oxipng's parallel filter search picks its winner by an
  // order-independent key, so threading does not perturb the bytes. We do NOT claim a
  // frozen golden-byte contract across libdeflater version bumps; the guarantees we rely
  // on are losslessness (decoded pixels incl. alpha unchanged, tRNS preserved by
  // `StripChunks::Safe`) and never-enlarge (keep the oxipng bytes only if strictly
  // smaller, else fall back to the lodepng bytes). Lossless reductions stay ON: they only
  // shrink the file (e.g. bit-depth/palette) and preserve the decoded pixels.
  let opts = oxipng::Options {
    filters: oxipng::IndexSet::from_iter([
      oxipng::FilterStrategy::NONE,
      oxipng::FilterStrategy::SUB,
      oxipng::FilterStrategy::UP,
      oxipng::FilterStrategy::AVERAGE,
      oxipng::FilterStrategy::PAETH,
    ]),
    bit_depth_reduction: true,
    color_type_reduction: true,
    palette_reduction: true,
    grayscale_reduction: true,
    idat_recoding: true,
    strip: oxipng::StripChunks::Safe,
    // `useZopfli` (validated above) selects the zopfli deflater — much slower,
    // slightly smaller; deterministic for a fixed zopfli version but changes
    // output bytes vs libdeflater. When no zopfli-enabling feature is compiled
    // in the arm is cfg'd out and validation already rejected `useZopfli: true`.
    deflater: match options.use_zopfli {
      #[cfg(any(feature = "png_quantize_zopfli", feature = "oxipng_libdeflater"))]
      Some(true) => oxipng::Deflater::Zopfli(oxipng::ZopfliOptions::default()),
      _ => oxipng::Deflater::Libdeflater { compression: 12 },
    },
    ..Default::default()
  };
  let final_png = match oxipng::optimize_from_memory(&output, &opts) {
    Ok(optimized) if optimized.len() < output.len() => optimized,
    _ => output,
  };

  // pngQuantize is a size optimizer, so it must NEVER hand back a file at least as
  // large as the caller gave us. For an already-optimized / already-indexed input
  // (classically a smooth truecolor gradient whose PAETH-filtered DEFLATE stream is
  // tiny), re-quantizing to an indexed palette + error-diffusion dither injects
  // incompressible noise that can exceed the original. In that case the original
  // bytes are both smaller AND higher-fidelity, so return them verbatim. The caller
  // then receives the un-quantized original rather than a larger palette PNG — a
  // deliberate trade-off (Codex P2): pngQuantize never grows a file. `>=` (not `>`)
  // also keeps the lossless original when the sizes merely tie.
  //
  // EXCEPTION: an explicit `colors` request is an output contract — `colors: 1`
  // promises a single-color palette, and handing back the (larger-content)
  // original would silently violate it. With `colors` set we keep the quantized
  // result even when it grows the file.
  if options.colors.is_none() && final_png.len() >= input.len() {
    return Ok(input.to_vec());
  }
  Ok(final_png)
}

pub struct PngQuantTask {
  input: Uint8Array,
  options: PngQuantOptions,
}

#[napi]
impl Task for PngQuantTask {
  type Output = Vec<u8>;
  type JsValue = Buffer;

  fn compute(&mut self) -> Result<Self::Output> {
    png_quantize_inner(self.input.as_ref(), &self.options)
  }

  fn resolve(&mut self, _env: Env, output: Self::Output) -> Result<Self::JsValue> {
    Ok(output.into())
  }
}

#[napi]
pub fn png_quantize(
  input: Uint8Array,
  options: Option<PngQuantOptions>,
  signal: Option<AbortSignal>,
) -> AsyncTask<PngQuantTask> {
  AsyncTask::with_optional_signal(
    PngQuantTask {
      input,
      options: options.unwrap_or_default(),
    },
    signal,
  )
}

#[cfg(test)]
mod tests {
  use std::io::Cursor;

  use image::{DynamicImage, ImageBuffer, ImageFormat, Rgb, Rgba};
  use rgb::FromSlice;

  use super::{
    PNGLosslessOptions, PngQuantOptions, check_headers, decode_rgba8, optimize, png_quantize_inner,
  };
  use crate::quantize;

  fn encode_png(img: &DynamicImage) -> Vec<u8> {
    let mut bytes = Vec::new();
    img
      .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
      .expect("encode test png");
    bytes
  }

  /// Replicates the bare-lodepng encode block from `png_quantize_inner` WITHOUT the
  /// P2 oxipng recompression, so a test can prove the inner output is strictly smaller
  /// than this and (prove-fail) that the difference is the oxipng pass, not the encoder.
  fn quantize_bare_lodepng(input: &[u8], options: &PngQuantOptions) -> Vec<u8> {
    let (rgba_bytes, width, height) = decode_rgba8(input).expect("decode");
    let cfg = quantize::QuantizeConfig::from_options(options);
    let out = quantize::quantize_rgba(rgba_bytes.as_rgba(), width as usize, height as usize, &cfg);
    let mut encoder = lodepng::Encoder::new();
    // Mirror the cheapened encode settings in `png_quantize_inner` so this stays
    // a faithful replica of the intermediate lodepng step.
    encoder.set_auto_convert(false);
    encoder.settings_mut().set_level(1);
    encoder
      .set_palette(out.palette.as_slice())
      .expect("palette");
    encoder
      .encode(out.indices.as_slice(), width as usize, height as usize)
      .expect("encode")
  }

  /// Build a deterministic, many-color opaque test PNG that compresses non-trivially
  /// (so oxipng has real headroom over the bare lodepng encode).
  fn multicolor_rgba_png(w: u32, h: u32) -> Vec<u8> {
    let mut img: ImageBuffer<Rgba<u8>, Vec<u8>> = ImageBuffer::new(w, h);
    for y in 0..h {
      for x in 0..w {
        // A smooth-ish gradient with enough distinct colors to need a palette.
        let r = ((x * 255) / w.max(1)) as u8;
        let g = ((y * 255) / h.max(1)) as u8;
        let b = (((x + y) * 255) / (w + h).max(1)) as u8;
        img.put_pixel(x, y, Rgba([r, g, b, 255]));
      }
    }
    encode_png(&DynamicImage::ImageRgba8(img))
  }

  /// Decode a PNG to FULL 8-bit RGBA (4 channels incl. alpha). Panics if the bytes
  /// are not a valid, decodable PNG — so callers also use this as a "valid PNG" check.
  fn decode_rgba_pixels(png: &[u8]) -> (Vec<u8>, u32, u32) {
    let img = image::load_from_memory_with_format(png, ImageFormat::Png)
      .expect("decode png")
      .to_rgba8();
    let (w, h) = (img.width(), img.height());
    (img.into_raw(), w, h)
  }

  /// Asserts `png` is a valid PNG: correct 8-byte signature and a leading IHDR chunk.
  /// (`decode_rgba_pixels` already proves it decodes; this proves the container too.)
  fn assert_valid_png(png: &[u8]) {
    const SIGNATURE: [u8; 8] = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];
    assert!(png.len() > 8 + 8 + 4, "PNG too short to hold IHDR");
    assert_eq!(&png[..8], &SIGNATURE, "PNG signature");
    // First chunk after the signature must be IHDR (4-byte length, then type).
    assert_eq!(&png[12..16], b"IHDR", "first chunk must be IHDR");
  }

  /// Asserts the bare-lodepng encode and the `png_quantize_inner` output of the SAME
  /// quantizer input decode to BYTE-IDENTICAL full RGBA (all 4 channels, incl. alpha),
  /// and that the inner output is a valid PNG. This is the lossless contract: the
  /// oxipng recompression may pick any smaller representation, but the decoded pixels
  /// (incl. alpha) must be exactly preserved.
  fn assert_lossless_full_rgba(input: &[u8], opts: &PngQuantOptions) {
    let bare = quantize_bare_lodepng(input, opts);
    let inner = png_quantize_inner(input, opts).expect("quantize");
    assert_valid_png(&inner);
    let (bare_px, bw, bh) = decode_rgba_pixels(&bare);
    let (inner_px, iw, ih) = decode_rgba_pixels(&inner);
    assert_eq!((bw, bh), (iw, ih), "dimensions preserved");
    assert_eq!(
      bare_px.len() % 4,
      0,
      "decoded buffer must be full RGBA (4 channels)"
    );
    assert_eq!(
      bare_px, inner_px,
      "recompressed full RGBA (incl. alpha) must equal the bare lodepng pixels (lossless)"
    );
  }

  #[test]
  fn recompress_shrinks_and_is_lossless() {
    // P2: png_quantize_inner now losslessly recompresses the quantized PNG with
    // oxipng. Prove (1) the inner output is STRICTLY smaller than the bare lodepng
    // encode of the SAME quantizer output, and (2) it decodes to IDENTICAL pixels
    // (oxipng is lossless). PROVE-FAIL: drop the oxipng call in png_quantize_inner
    // and these two encodes are byte-for-byte equal, so the `<` assertion fails.
    let png = multicolor_rgba_png(96, 96);
    let opts = PngQuantOptions {
      max_quality: Some(75),
      min_quality: Some(0),
      ..Default::default()
    };

    let bare = quantize_bare_lodepng(&png, &opts);
    let inner = png_quantize_inner(&png, &opts).expect("quantize");

    assert!(
      inner.len() < bare.len(),
      "oxipng recompression must strictly shrink: inner {} vs bare lodepng {}",
      inner.len(),
      bare.len()
    );

    // Valid PNG (signature + IHDR) and lossless: the recompressed PNG decodes to the
    // same FULL RGBA (all 4 channels, incl. alpha) as the bare encode.
    assert_valid_png(&inner);
    let (bare_px, bw, bh) = decode_rgba_pixels(&bare);
    let (inner_px, iw, ih) = decode_rgba_pixels(&inner);
    assert_eq!((bw, bh), (iw, ih), "dimensions preserved");
    assert_eq!(
      bare_px.len() % 4,
      0,
      "decoded buffer must be full RGBA (4 channels)"
    );
    assert_eq!(
      bare_px, inner_px,
      "recompressed full RGBA (incl. alpha) must equal the bare lodepng pixels (lossless)"
    );
  }

  #[test]
  fn recompress_is_deterministic() {
    // The oxipng pass must be deterministic: two png_quantize_inner calls on the
    // same input/options produce byte-identical output (locks the size win in CI).
    let png = multicolor_rgba_png(80, 64);
    let opts = PngQuantOptions {
      max_quality: Some(75),
      min_quality: Some(0),
      ..Default::default()
    };
    let run1 = png_quantize_inner(&png, &opts).expect("run1");
    let run2 = png_quantize_inner(&png, &opts).expect("run2");
    assert_eq!(run1, run2, "recompression must be deterministic");
  }

  #[test]
  fn recompress_preserves_partial_alpha() {
    // PARTIAL-ALPHA: oxipng's `StripChunks::Safe` keeps tRNS, so transparency must
    // survive recompression. Strengthened from a weak alpha-RANGE check to FULL
    // bare-vs-inner RGBA equality: every pixel's R,G,B AND A must be byte-identical
    // pre/post recompression. A dropped/flattened tRNS (alpha forced to 255) would
    // make the alpha channels differ and fail the equality assert.
    let w = 32u32;
    let h = 32u32;
    let mut img: ImageBuffer<Rgba<u8>, Vec<u8>> = ImageBuffer::new(w, h);
    for y in 0..h {
      for x in 0..w {
        let r = ((x * 255) / w) as u8;
        let g = ((y * 255) / h) as u8;
        // Alpha sweeps the full 0..=255 range across the image.
        let a = (((x + y) * 255) / (w + h - 2)) as u8;
        img.put_pixel(x, y, Rgba([r, g, 128, a]));
      }
    }
    let png = encode_png(&DynamicImage::ImageRgba8(img));
    let opts = PngQuantOptions {
      max_quality: Some(75),
      min_quality: Some(0),
      ..Default::default()
    };

    // Full RGBA (incl. alpha) byte-equality bare-vs-inner + valid PNG.
    assert_lossless_full_rgba(&png, &opts);

    // Also assert the decoded alpha is genuinely a gradient (not all-opaque): this
    // guards against the source/quantizer collapsing alpha, so the equality above is
    // a meaningful partial-alpha test rather than a trivially-opaque one.
    let out = png_quantize_inner(&png, &opts).expect("quantize partial-alpha");
    let (px, ow, oh) = decode_rgba_pixels(&out);
    assert_eq!((ow, oh), (w, h), "dimensions preserved");
    let alphas: Vec<u8> = px.chunks_exact(4).map(|p| p[3]).collect();
    let min_a = *alphas.iter().min().unwrap();
    let max_a = *alphas.iter().max().unwrap();
    assert!(
      min_a < 64,
      "transparent pixels must survive recompression (min alpha {min_a})"
    );
    assert!(
      max_a > 192,
      "opaque pixels must survive recompression (max alpha {max_a})"
    );
    assert!(
      min_a < max_a,
      "alpha channel must remain a gradient, not flattened ({min_a}..{max_a})"
    );
  }

  #[test]
  fn recompress_lossless_on_edge_cases() {
    // Empirically prove the lossless contract (identical decoded full RGBA + valid PNG)
    // across the shapes Codex worried about. Each case is the bare lodepng encode vs
    // png_quantize_inner of the same quantizer input; oxipng may losslessly pick a
    // smaller representation (e.g. fewer bits/channels) but decoded pixels must match.
    // This intentionally does NOT pin colortype==Indexed.
    let opts = PngQuantOptions {
      max_quality: Some(75),
      min_quality: Some(0),
      ..Default::default()
    };

    // 1x1 (tiny) and 1xN (thin strip) — degenerate dimensions.
    for (w, h) in [(1u32, 1u32), (1u32, 17u32), (17u32, 1u32)] {
      let mut img: ImageBuffer<Rgba<u8>, Vec<u8>> = ImageBuffer::new(w, h);
      for y in 0..h {
        for x in 0..w {
          let r = ((x.wrapping_mul(37) + y.wrapping_mul(11)) % 256) as u8;
          let g = ((x.wrapping_mul(13) + y.wrapping_mul(53)) % 256) as u8;
          let b = ((x.wrapping_mul(101) + y.wrapping_mul(7)) % 256) as u8;
          img.put_pixel(x, y, Rgba([r, g, b, 255]));
        }
      }
      let png = encode_png(&DynamicImage::ImageRgba8(img));
      assert_lossless_full_rgba(&png, &opts);
    }

    // All-transparent (a == 0 everywhere) with VARIED RGB under the zero alpha: a
    // dropped tRNS or RGB clobber would corrupt the decoded pixels.
    {
      let (w, h) = (24u32, 24u32);
      let mut img: ImageBuffer<Rgba<u8>, Vec<u8>> = ImageBuffer::new(w, h);
      for y in 0..h {
        for x in 0..w {
          let r = ((x * 255) / w) as u8;
          let g = ((y * 255) / h) as u8;
          let b = (((x + y) * 255) / (w + h - 2)) as u8;
          img.put_pixel(x, y, Rgba([r, g, b, 0]));
        }
      }
      let png = encode_png(&DynamicImage::ImageRgba8(img));
      assert_lossless_full_rgba(&png, &opts);
    }

    // Near-grayscale image (R≈G≈B): exercises grayscale_reduction without forcing it.
    {
      let (w, h) = (40u32, 30u32);
      let mut img: ImageBuffer<Rgba<u8>, Vec<u8>> = ImageBuffer::new(w, h);
      for y in 0..h {
        for x in 0..w {
          let v = (((x + y) * 255) / (w + h - 2)) as u8;
          img.put_pixel(x, y, Rgba([v, v.wrapping_add(1), v, 255]));
        }
      }
      let png = encode_png(&DynamicImage::ImageRgba8(img));
      assert_lossless_full_rgba(&png, &opts);
    }

    // >256 distinct colors: forces the quantizer to actually reduce the palette.
    {
      let (w, h) = (48u32, 48u32); // 2304 pixels, many distinct gradient colors
      let png = multicolor_rgba_png(w, h);
      assert_lossless_full_rgba(&png, &opts);
    }
  }

  #[test]
  fn decode_16bit_rgba_is_downscaled_not_split() {
    // Regression (Codex F1): a 16-bit RGBA PNG is 8 bytes/pixel. The old path
    // passed those bytes straight to `as_rgba()`, splitting each pixel into two
    // garbage RGBA8 pixels (2x the pixel count, corrupted color). Normalizing via
    // `image::to_rgba8()` must yield exactly width*height pixels, 16->8 bit scaled.
    let mut img: ImageBuffer<Rgba<u16>, Vec<u16>> = ImageBuffer::new(2, 1);
    img.put_pixel(0, 0, Rgba([65535, 0, 0, 65535])); // opaque red
    img.put_pixel(1, 0, Rgba([0, 65535, 0, 32768])); // half-alpha green
    let png = encode_png(&DynamicImage::ImageRgba16(img));

    let (bytes, w, h) = decode_rgba8(&png).expect("decode");
    assert_eq!((w, h), (2, 1));
    assert_eq!(
      bytes.len(),
      (w * h * 4) as usize,
      "exactly width*height*4 bytes"
    );
    let px = bytes.as_rgba();
    assert_eq!(px.len(), 2, "exactly width*height pixels, not 2x");
    assert_eq!(px[0], rgb::RGBA8::new(255, 0, 0, 255));
    assert_eq!(px[1].g, 255);
    assert_eq!(px[1].a, 128, "16-bit 32768 scales to 8-bit 128");
  }

  #[test]
  fn decode_8bit_rgb_gets_opaque_alpha_not_dropped() {
    // Regression (Codex F1): an 8-bit RGB PNG is 3 bytes/pixel, so the old
    // `len >= width*height*4` guard failed and the image was returned unquantized.
    // Normalizing must expand RGB to RGBA8 with a fully-opaque alpha so the image
    // is actually quantized.
    let mut img: ImageBuffer<Rgb<u8>, Vec<u8>> = ImageBuffer::new(3, 1);
    img.put_pixel(0, 0, Rgb([10, 20, 30]));
    img.put_pixel(1, 0, Rgb([100, 110, 120]));
    img.put_pixel(2, 0, Rgb([200, 210, 220]));
    let png = encode_png(&DynamicImage::ImageRgb8(img));

    let (bytes, w, h) = decode_rgba8(&png).expect("decode");
    assert_eq!((w, h), (3, 1));
    let px = bytes.as_rgba();
    assert_eq!(px.len(), 3);
    assert_eq!(px[0], rgb::RGBA8::new(10, 20, 30, 255));
    assert_eq!(px[2], rgb::RGBA8::new(200, 210, 220, 255));
  }

  #[test]
  fn decode_rejects_non_png_input() {
    // Regression (Codex P0): pngQuantize is a PNG optimizer. It must reject non-PNG
    // input (e.g., JPEG, BMP, WebP) rather than sniffing the format and re-encoding
    // to PNG, which breaks the format contract (callers rely on output MIME/extension
    // remaining PNG).
    let mut img: ImageBuffer<Rgb<u8>, Vec<u8>> = ImageBuffer::new(2, 2);
    img.put_pixel(0, 0, Rgb([255, 0, 0]));
    img.put_pixel(1, 0, Rgb([0, 255, 0]));
    img.put_pixel(0, 1, Rgb([0, 0, 255]));
    img.put_pixel(1, 1, Rgb([255, 255, 0]));
    let mut bytes = Vec::new();
    DynamicImage::ImageRgb8(img)
      .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Jpeg)
      .expect("encode test jpeg");

    assert!(
      decode_rgba8(&bytes).is_err(),
      "non-PNG (JPEG) input must be rejected"
    );
  }

  #[test]
  fn never_grows_an_already_optimized_png() {
    // Codex P2: pngQuantize is a size optimizer, so it must NEVER return a file at
    // least as large as the input. The adversarial case is an ALREADY-OPTIMIZED PNG:
    // a smooth gradient stored as truecolor with PAETH filtering compresses to a few
    // hundred bytes, but re-quantizing it to an indexed palette + error-diffusion
    // dither injects incompressible noise that is many times larger. The guard in
    // png_quantize_inner returns the original bytes whenever the quantized result is
    // not strictly smaller.
    //
    // PROVE-FAIL: drop the `final_png.len() >= input.len()` guard and this returns
    // the ~9x-larger quantized PNG, so BOTH asserts below fail (output is larger AND
    // differs from the input bytes).
    let opts = PngQuantOptions {
      max_quality: Some(75),
      min_quality: Some(0),
      ..Default::default()
    };

    // The "already-optimized" input: a smooth gradient recompressed as truecolor (no
    // palette/colortype reduction) with the same level-12 deflater the pipeline uses,
    // so it is genuinely tight — not a weak-encoder strawman. ~455 B for 96x96.
    let raw = multicolor_rgba_png(96, 96);
    let tc_opts = oxipng::Options {
      filters: oxipng::IndexSet::from_iter([
        oxipng::FilterStrategy::NONE,
        oxipng::FilterStrategy::SUB,
        oxipng::FilterStrategy::UP,
        oxipng::FilterStrategy::AVERAGE,
        oxipng::FilterStrategy::PAETH,
      ]),
      color_type_reduction: false,
      palette_reduction: false,
      grayscale_reduction: false,
      bit_depth_reduction: false,
      deflater: oxipng::Deflater::Libdeflater { compression: 12 },
      ..Default::default()
    };
    let input = oxipng::optimize_from_memory(&raw, &tc_opts).expect("pre-optimize input");

    // The fixture genuinely grows under quantization: even the bare lodepng encode
    // (before the pipeline's oxipng recompress, which only shrinks it further) is far
    // larger than this tight truecolor input — so the guard is doing real work, not a
    // vacuous `<=` on an input we would have shrunk anyway.
    let bare = quantize_bare_lodepng(&input, &opts);
    assert!(
      bare.len() > input.len(),
      "fixture must actually grow under quantization: bare {} vs input {}",
      bare.len(),
      input.len()
    );

    let out = png_quantize_inner(&input, &opts).expect("quantize");
    assert!(
      out.len() <= input.len(),
      "pngQuantize must never grow a file: out {} vs input {}",
      out.len(),
      input.len()
    );
    assert_eq!(
      out, input,
      "when quantization would not shrink, the original input bytes are returned verbatim"
    );
    // The fallback path still returns a valid PNG (it is the input, but assert the
    // container contract holds here too).
    assert_valid_png(&out);
  }

  /// A PNG signature and these chunks, without checksums.
  fn png_chunks(chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    for (name, data) in chunks {
      png.extend((data.len() as u32).to_be_bytes());
      png.extend(*name);
      png.extend(*data);
      png.extend([0; 4]);
    }
    png
  }

  fn image_header(width: u32, height: u32, depth: u8, color_type: u8) -> Vec<u8> {
    let mut data = [width.to_be_bytes(), height.to_be_bytes()].concat();
    data.extend([depth, color_type, 0, 0, 1]);
    data
  }

  fn frame_header(width: u32, height: u32) -> Vec<u8> {
    let mut data = [0, width, height].map(u32::to_be_bytes).concat();
    data.extend([0; 14]);
    data
  }

  #[test]
  fn check_headers_limits_the_memory() {
    for (width, height, depth, color_type, valid) in [
      (16384, 16384, 8, 6, true),
      (16384, 16385, 8, 6, false),
      (16384, 16384, 16, 6, false),
      (92672, 92672, 1, 0, true),
      (92736, 92736, 1, 0, false),
      (0, 0, 8, 6, true),
      (0, u32::MAX, 8, 6, false),
      (1, u32::MAX, 1, 0, false),
      // The size of this one overflows 64 bits.
      (2_142_815_816, 1_076_080_824, 16, 6, false),
    ] {
      let image = image_header(width, height, depth, color_type);
      let png = png_chunks(&[(b"IHDR", &image)]);
      let result = check_headers(&png);
      assert_eq!(
        result.is_ok(),
        valid,
        "{width}x{height} {depth} {color_type}"
      );
    }
    // This one is only too large at 8 bits.
    for (height, expected) in [(32768, true), (32769, false)] {
      let image = image_header(32768, height, 1, 0);
      let png = png_chunks(&[(b"IHDR", &image)]);
      assert_eq!(check_headers(&png).unwrap(), expected);
    }
    // A large file may contain a large image.
    let image = image_header(20000, 20000, 8, 6);
    let png = png_chunks(&[(b"IHDR", &image), (b"IDAT", &vec![0; 16_000_000])]);
    assert!(check_headers(&png).is_ok());
  }

  #[test]
  fn check_headers_rejects_types_that_make_oxipng_abort() {
    for depth in [1, 2, 4, 8, 16] {
      for color_type in [0, 2, 3, 4, 6] {
        let image = image_header(60, 1, depth, color_type);
        let png = png_chunks(&[(b"IHDR", &image)]);
        let valid = depth >= 8 || matches!(color_type, 0 | 3);
        let result = check_headers(&png);
        assert_eq!(result.is_ok(), valid, "{depth} {color_type}");
      }
    }
  }

  #[test]
  fn animation_frames_must_fit_into_the_image() {
    let image = image_header(20, 10, 8, 6);
    let huge = image_header(u32::MAX, u32::MAX, 8, 6);
    for (width, height, valid) in [(20, 10, true), (1, 1, true), (21, 1, false), (1, 11, false)] {
      let frame = frame_header(width, height);
      for png in [
        png_chunks(&[(b"IHDR", &image), (b"fcTL", &frame)]),
        // The last header counts, even if it comes after the frame.
        png_chunks(&[(b"IHDR", &huge), (b"fcTL", &frame), (b"IHDR", &image)]),
        // Not after the end.
        png_chunks(&[
          (b"fcTL", &frame),
          (b"IHDR", &image),
          (b"IEND", &[]),
          (b"IHDR", &huge),
        ]),
      ] {
        assert_eq!(check_headers(&png).is_ok(), valid, "{width}x{height}");
        // Truncated files are left to `oxipng`.
        for end in 0..png.len() {
          let _ = check_headers(&png[..end]);
        }
      }
    }
    let mut endless = png_chunks(&[(b"IHDR", &image)]);
    endless.extend([0xff; 100]);
    assert!(check_headers(&endless).is_ok());
  }

  #[test]
  fn optimize_returns_an_error_if_oxipng_panics() {
    let options = PNGLosslessOptions {
      // Ignores the missing checksums.
      fix_errors: Some(true),
      ..Default::default()
    };
    let png = encode_png(&DynamicImage::new_rgba8(4, 4));
    assert!(optimize(&png, &options).is_ok());

    // Content of a single 0.
    let content = [0x78, 0x01, 1, 1, 0, 0xfe, 0xff, 0, 0, 1, 0, 1];
    let image = image_header(1, 1, 8, 6);
    for png in [
      png_chunks(&[
        (b"IHDR", &image_header(0, 1, 8, 6)),
        (b"IDAT", &content),
        (b"IEND", &[]),
      ]),
      png_chunks(&[
        (b"IHDR", &image),
        (b"IDAT", &content),
        (b"fdAT", &[]),
        (b"IEND", &[]),
      ]),
    ] {
      let error = optimize(&png, &options).unwrap_err();
      assert_eq!(error.reason, "Optimize failed: invalid PNG file");
    }
  }
}
