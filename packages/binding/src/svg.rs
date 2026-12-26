//! SVG rendering.
//!
//! `usvg` and `resvg` panic on some extreme numbers, recurse into the document and allocate
//! whatever it asks for. A panic, a stack overflow or a failed allocation would take down the whole
//! process, so this turns them into JS errors where that is possible. It is no protection against a
//! file that was made to use up time or memory.

use std::{
  io::Read,
  sync::{
    Arc, OnceLock,
    atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed},
  },
};

use image::RgbaImage;
use napi::bindgen_prelude::*;
use resvg::{
  tiny_skia,
  usvg::{self, FontdbResolver, ImageHrefResolver, Options, Resolvers, Tree},
};

mod memory;

static FONT_RESOLVER: once_cell::sync::Lazy<FontdbResolver> =
  once_cell::sync::Lazy::new(FontdbResolver::system);

fn error(message: impl std::fmt::Display) -> Error {
  Error::from_reason(message.to_string())
}

/// Render an SVG or SVGZ file into straight (not premultiplied) RGBA.
pub(crate) fn render(
  input: Either<String, &[u8]>,
  background: Option<String>,
) -> Result<RgbaImage> {
  let data = match &input {
    Either::A(text) => text.as_bytes(),
    Either::B(data) => data,
  };
  let usage = Usage::new(data);
  let decompressed = usage.decompress(data)?;
  let data = decompressed.as_deref().unwrap_or(data);
  let tree = on_large_stack(usage.add_elements(data), || convert(data, &usage))?;
  // Dropping the tree is recursive, too, so it has to move to the other thread.
  let elements = usage.elements.load(Relaxed);
  on_large_stack(elements, move || rasterize(tree, background))
}

/// Run `f` with a stack that is large enough to recurse through `elements`, and turn a panic into an
/// error.
#[cfg(not(target_family = "wasm"))]
fn on_large_stack<T: Send>(elements: usize, f: impl FnOnce() -> Result<T> + Send) -> Result<T> {
  /// Up to 3 KB in practice.
  const STACK_PER_ELEMENT: usize = 8 * 1024;
  const MIN_STACK: usize = 64 * 1024 * 1024;
  /// The system only provides the part that is used.
  const MAX_STACK: usize = if cfg!(target_pointer_width = "64") {
    512 * 1024 * 1024
  } else {
    MIN_STACK
  };
  let size = elements.saturating_mul(STACK_PER_ELEMENT);
  std::thread::scope(|scope| {
    std::thread::Builder::new()
      .stack_size(size.clamp(MIN_STACK, MAX_STACK))
      .spawn_scoped(scope, f)
      .map_err(error)?
      .join()
      .unwrap_or_else(|_| Err(error("Failed to render the SVG: the renderer panicked")))
  })
}

/// A thread needs a worker here, and the JS engine provides the stack.
#[cfg(target_family = "wasm")]
fn on_large_stack<T>(_elements: usize, f: impl FnOnce() -> Result<T>) -> Result<T> {
  f()
}

fn convert(data: &[u8], usage: &Usage) -> Result<Tree> {
  let text = std::str::from_utf8(data).map_err(|_| error(usvg::Error::NotAnUtf8Str))?;
  let resolvers = Resolvers {
    font: &*FONT_RESOLVER,
    image_href: image_resolver(usage),
  };
  let mut options = Options::default();
  if cfg!(target_family = "wasm") {
    // The stack of the JS engine is too small for the default of 1024.
    options.max_depth = 384;
  }
  let tree = Tree::from_str(text, &options, &resolvers).map_err(error)?;
  match usage.image_error.get() {
    Some(message) => Err(error(message)),
    None => Ok(tree),
  }
}

/// What a file and the SVG images embedded in it use.
struct Usage {
  /// An upper bound.
  elements: AtomicUsize,
  decompressed: AtomicU64,
  max_decompressed: u64,
  /// `usvg` leaves out an image that fails to load. This is for images that must not be left out
  /// silently.
  image_error: OnceLock<String>,
}

impl Usage {
  fn new(input: &[u8]) -> Self {
    /// Gzip shrinks real files to a fifth, but can shrink a file to a thousandth.
    const MIN_DECOMPRESSED: u64 = 128 * 1024 * 1024;
    Self {
      elements: AtomicUsize::new(0),
      decompressed: AtomicU64::new(0),
      max_decompressed: MIN_DECOMPRESSED.max(input.len() as u64 * 20),
      image_error: OnceLock::new(),
    }
  }

  /// Returns an upper bound for the elements in a file.
  fn add_elements(&self, data: &[u8]) -> usize {
    let elements = data.iter().filter(|byte| **byte == b'<').count();
    self.elements.fetch_add(elements, Relaxed);
    elements
  }

  /// The content of a compressed file, or `None` for any other file.
  fn decompress(&self, data: &[u8]) -> Result<Option<Vec<u8>>> {
    if !data.starts_with(&[0x1f, 0x8b]) {
      return Ok(None);
    }
    let left = self.max_decompressed - self.decompressed.load(Relaxed).min(self.max_decompressed);
    let mut decompressed = Vec::new();
    flate2::read::GzDecoder::new(data)
      .take(left + 1)
      .read_to_end(&mut decompressed)
      .map_err(|_| error(usvg::Error::MalformedGZip))?;
    self
      .decompressed
      .fetch_add(decompressed.len() as u64, Relaxed);
    if decompressed.len() as u64 > left {
      let message = "The decompressed SVG is too large";
      let _ = self.image_error.set(message.to_owned());
      return Err(error(message));
    }
    Ok(Some(decompressed))
  }
}

/// Load images like `usvg` does by default, but handle embedded SVG files like the main one.
fn image_resolver(usage: &Usage) -> ImageHrefResolver<'_> {
  let resolve_data = ImageHrefResolver::default_data_resolver();
  let resolve_string = ImageHrefResolver::default_string_resolver();
  ImageHrefResolver {
    resolve_data: Box::new(move |mime, data, options, resolvers| {
      // The default resolver detects the format of plain text.
      if !matches!(mime, "image/svg+xml" | "text/plain") {
        return resolve_data(mime, data, options, resolvers);
      }
      if usage.image_error.get().is_some() {
        return None;
      }
      let data = match usage.decompress(&data).ok()? {
        Some(decompressed) => Arc::new(decompressed),
        None => data,
      };
      on_large_stack(usage.add_elements(&data), || {
        Ok(resolve_data(mime, data, options, resolvers))
      })
      .unwrap_or_else(|err| {
        let _ = usage.image_error.set(err.reason.clone());
        None
      })
    }),
    resolve_string: Box::new(move |href, options, resolvers| {
      // Reading a device such as /dev/zero, or some files in /proc, never ends. Those files claim to
      // be empty.
      let metadata = options.get_abs_path(href.as_ref()).metadata().ok()?;
      if !metadata.is_file() || metadata.len() == 0 {
        return None;
      }
      resolve_string(href, options, resolvers)
    }),
  }
}

fn rasterize(tree: Tree, background: Option<String>) -> Result<RgbaImage> {
  let svg_width = tree.size().width();
  let svg_height = tree.size().height();
  // (usvg's `Size` is `NonZeroPositiveF32`, so both are > 0 and finite here.)
  const MIN_SVG_SIZE: f32 = 1000.0;
  // Upper bound on the rasterized SVG area (~1 GiB of RGBA). Bounds memory for adversarial or
  // degenerate intrinsic SVG sizes; tune if you need larger native-size SVG rasters.
  const MAX_SVG_PIXELS: u64 = 1 << 28; // 268_435_456 px
  // Smallest uniform power-of-two scale whose ROUNDED longer axis reaches `MIN_SVG_SIZE`, for
  // resize quality. Thresholding on the rounded dimension (not the raw float) avoids needlessly
  // doubling a value like 999.6 -> 1000. Targeting only the longer axis keeps a thin, high-aspect
  // SVG (e.g. 1x2000) from exploding into a huge raster. `scale` stays f32 (the render transform
  // is f32); for an intrinsic size so tiny that `scale` would overflow f32, the loop exits at +inf
  // and the size is rejected below rather than rendered with a broken transform.
  let mut scale = 1.0_f32;
  while scale.is_finite()
    && (svg_width * scale).round() < MIN_SVG_SIZE
    && (svg_height * scale).round() < MIN_SVG_SIZE
  {
    scale *= 2.0;
  }
  // Final integer dimensions, computed in f64 so an f32-overflowed scale or an astronomically large
  // axis is caught here rather than silently saturating an `as u32` cast.
  let target_width = (svg_width as f64 * scale as f64).round();
  let target_height = (svg_height as f64 * scale as f64).round();
  // Reject degenerate sizes instead of corrupting output: a non-finite product, a sub-pixel axis
  // that rounds to 0 (rendering it would be an invisible blank), a dimension past u32, or an area
  // over the budget (tiny-skia's `Pixmap::new` bounds only row width, not total pixels, on 64-bit,
  // so a huge size aborts the process). NB: 0.5 rounds to 1 and still renders; 0.1 rounds to 0 and
  // is rejected.
  if !(target_width.is_finite() && target_height.is_finite())
    || target_width < 1.0
    || target_height < 1.0
    || target_width > u32::MAX as f64
    || target_height > u32::MAX as f64
    || (target_width as u64).saturating_mul(target_height as u64) > MAX_SVG_PIXELS
  {
    return Err(Error::from_reason(format!(
      "SVG raster size out of range: source {svg_width}x{svg_height} scaled by {scale}"
    )));
  }
  let target_width = target_width as u32;
  let target_height = target_height as u32;
  let mut pix_map = tiny_skia::Pixmap::new(target_width, target_height).ok_or_else(|| {
    Error::from_reason(format!(
      "Failed to rasterize SVG at {target_width}x{target_height}"
    ))
  })?;

  // Inspired by [resvg-js/src/options.rs/fn create_pixmap](https://github.com/yisibl/resvg-js/blob/475ed45c091ef101f62f274b8a30883440bdfd89/src/options.rs#L185)
  let background = background
    .map(|bg| bg.parse::<svgtypes::Color>())
    .transpose()
    .map_err(|err| Error::from_reason(format!("{err}")))?;
  if let Some(bg) = background {
    let color = tiny_skia::Color::from_rgba8(bg.red, bg.green, bg.blue, bg.alpha);
    pix_map.fill(color);
  }
  memory::check(&tree, target_width, target_height, scale)?;
  resvg::render(
    &tree,
    tiny_skia::Transform::from_scale(scale, scale),
    &mut pix_map.as_mut(),
  );

  let width = pix_map.width();
  let height = pix_map.height();
  // tiny_skia stores premultiplied RGBA; demultiply to straight RGBA before treating the buffer as
  // an `RgbaImage`, otherwise semi-transparent pixels (rgba backgrounds and antialiased edges) are
  // darkened. `take_demultiplied` still returns the owned buffer, so the handoff stays copy-free.
  let data = pix_map.take_demultiplied();
  RgbaImage::from_vec(width, height, data).ok_or_else(|| {
    Error::new(
      Status::InvalidArg,
      "Rendered SVG pixel buffer does not match its dimensions".to_owned(),
    )
  })
}
