/// https://github.com/image-rs/image/blob/v0.24.5/src/math/utils.rs
use std::cmp::max;

use napi::bindgen_prelude::*;

use crate::fast_resize::ResizeFit;

/// The largest result of a resize without a height, unless the source is larger. A tiny file can be
/// 1 pixel wide and thousands high, and scaling that to a width of 1000 runs out of memory.
const MAX_DERIVED_PIXELS: u64 = 1 << 28;

/// The height and fit to pass to a resize. The height is derived from the source aspect ratio when
/// the caller left it out.
pub(crate) fn resize_target(
  source_width: u32,
  source_height: u32,
  width: u32,
  height: Option<u32>,
  fit: ResizeFit,
) -> Result<(u32, ResizeFit)> {
  let empty = source_width == 0 || source_height == 0;
  if let Some(height) = height {
    // `image` asks for `u32::MAX` rows or columns to cover a target with an empty image. There is
    // nothing to crop, so fill it.
    let fill = empty && matches!(fit, ResizeFit::Cover);
    return Ok((height, if fill { ResizeFit::Fill } else { fit }));
  }
  if empty {
    // There is no aspect ratio to keep. Dividing by a zero width used to give `u32::MAX` rows,
    // and the failed allocation aborted the whole process.
    return Err(Error::new(
      Status::InvalidArg,
      "Resizing an empty image requires an explicit height".to_owned(),
    ));
  }
  let pixels = |width: u64, height: u64| width.saturating_mul(height);
  let source_pixels = pixels(source_width.into(), source_height.into());
  let derived_height = pixels(width.into(), source_height.into()) / u64::from(source_width);
  if pixels(width.into(), derived_height) > source_pixels.max(MAX_DERIVED_PIXELS) {
    return Err(Error::new(
      Status::InvalidArg,
      format!(
        "Resizing {source_width}x{source_height} to a width of {width} would make it \
         {derived_height} pixels high. Pass a height to allow this"
      ),
    ));
  }
  match fit {
    // `Inside` treats the size as a bounding box, so only the width may constrain it. A derived
    // height is rounded down and would win over the width: 1000x333 to width 100 gave 99x33.
    ResizeFit::Inside => Ok((u32::MAX, fit)),
    // Integer math, because `f32` can land just below the exact value: 22x22 to width 13 gave
    // 13x12.
    ResizeFit::Cover | ResizeFit::Fill => {
      if derived_height == 0 {
        // Very wide images still need one row. That row is taller than the aspect ratio allows, so
        // `Cover` would crop most of the width away: scale instead.
        return Ok((1, ResizeFit::Fill));
      }
      // Not above `u32::MAX`, because of the limit above.
      Ok((derived_height as u32, fit))
    }
  }
}

/// Calculates the width and height an image should be resized to.
/// This preserves aspect ratio, and based on the `fill` parameter
/// will either fill the dimensions to fit inside the smaller constraint
/// (will overflow the specified bounds on one axis to preserve
/// aspect ratio), or will shrink so that both dimensions are
/// completely contained within the given `width` and `height`,
/// with empty space on one axis.
pub(crate) fn resize_dimensions(
  width: u32,
  height: u32,
  nwidth: u32,
  nheight: u32,
  fill: bool,
) -> (u32, u32) {
  let wratio = nwidth as f64 / width as f64;
  let hratio = nheight as f64 / height as f64;

  let ratio = if fill {
    f64::max(wratio, hratio)
  } else {
    f64::min(wratio, hratio)
  };

  let nw = max((width as f64 * ratio).round() as u64, 1);
  let nh = max((height as f64 * ratio).round() as u64, 1);

  if nw > u64::from(u32::MAX) {
    let ratio = u32::MAX as f64 / width as f64;
    (u32::MAX, max((height as f64 * ratio).round() as u32, 1))
  } else if nh > u64::from(u32::MAX) {
    let ratio = u32::MAX as f64 / height as f64;
    (max((width as f64 * ratio).round() as u32, 1), u32::MAX)
  } else {
    (nw as u32, nh as u32)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  const FITS: [ResizeFit; 3] = [ResizeFit::Cover, ResizeFit::Fill, ResizeFit::Inside];

  fn target(source: (u32, u32), width: u32, height: Option<u32>, fit: ResizeFit) -> (u32, bool) {
    let (height, new_fit) = resize_target(source.0, source.1, width, height, fit).unwrap();
    let same_fit = std::mem::discriminant(&new_fit) == std::mem::discriminant(&fit);
    (height, same_fit)
  }

  #[test]
  fn resize_target_keeps_an_explicit_height() {
    for fit in FITS {
      assert_eq!(target((10, 10), 5, Some(7), fit), (7, true));
      // Asking for one row with `Cover` still crops.
      assert_eq!(target((100, 1), 5, Some(1), fit), (1, true));
    }
  }

  #[test]
  fn resize_target_keeps_the_aspect_ratio() {
    for fit in [ResizeFit::Cover, ResizeFit::Fill] {
      for size in 1..=512 {
        for width in 1..=size {
          assert_eq!(target((size, size), width, None, fit), (width, true));
        }
      }
      // Rounds down.
      assert_eq!(target((1024, 678), 256, None, fit), (169, true));
      assert_eq!(target((1, u32::MAX), 1, None, fit), (u32::MAX, true));
    }
  }

  #[test]
  fn resize_target_scales_very_wide_images_to_one_row() {
    for source in [(100, 1), (1000, 5)] {
      let (height, fit) = resize_target(source.0, source.1, 5, None, ResizeFit::Cover).unwrap();
      assert_eq!(height, 1);
      assert!(matches!(fit, ResizeFit::Fill));
      assert_eq!(target(source, 5, None, ResizeFit::Fill), (1, true));
    }
  }

  #[test]
  fn resize_target_lets_only_the_width_bound_inside() {
    for (width, height, new_width, expected) in [
      (1000, 333, 100, (100, 33)),
      (640, 427, 200, (200, 133)),
      (1920, 1080, 300, (300, 169)),
      (100, 1, 5, (5, 1)),
    ] {
      let (bound, _) = resize_target(width, height, new_width, None, ResizeFit::Inside).unwrap();
      assert_eq!(
        resize_dimensions(width, height, new_width, bound, false),
        expected
      );
    }
  }

  #[test]
  fn resize_target_fills_from_an_empty_source() {
    for source in [(0, 10), (10, 0), (0, 0)] {
      let (height, fit) = resize_target(source.0, source.1, 5, Some(7), ResizeFit::Cover).unwrap();
      assert_eq!(height, 7);
      assert!(matches!(fit, ResizeFit::Fill));
      for fit in [ResizeFit::Fill, ResizeFit::Inside] {
        assert_eq!(target(source, 5, Some(7), fit), (7, true));
      }
    }
  }

  #[test]
  fn resize_target_rejects_an_empty_source_without_a_height() {
    for fit in FITS {
      for (width, height) in [(0, 1), (1, 0), (0, 0)] {
        assert!(resize_target(width, height, 1, None, fit).is_err());
      }
    }
  }

  #[test]
  fn resize_target_rejects_a_huge_derived_height() {
    for fit in FITS {
      assert!(resize_target(1, 16000, 1024, None, fit).is_err());
      assert!(resize_target(1, u32::MAX, 2, None, fit).is_err());
      // 16384 x 16384 is the limit.
      assert!(target((1, 1), 16384, None, fit).0 >= 16384);
      assert!(resize_target(1, 1, 16385, None, fit).is_err());
      // Making a large image smaller is fine, and so is asking for a large one.
      assert!(resize_target(30000, 30000, 20000, None, fit).is_ok());
      assert_eq!(target((1, 16000), 1024, Some(7), fit).0, 7);
    }
  }
}
