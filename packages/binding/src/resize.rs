use fast_image_resize as fr;
use image::DynamicImage;
use napi::bindgen_prelude::*;

use crate::{fast_resize::ResizeFit, transformer::ResizeFilterType, utils::resize_dimensions};

/// Both resizers go through an intermediate image. For a very long and thin source, that can be a
/// thousand times larger than the source and the result. Avoid that above this size. `image` needs 16
/// bytes per pixel.
const MAX_INTERMEDIATE_PIXELS: u64 = if cfg!(target_pointer_width = "64") {
  1 << 27
} else {
  1 << 25
};

fn is_too_large(intermediate: (u32, u32), source: (u32, u32), result: (u32, u32)) -> bool {
  let pixels = |(width, height)| u64::from(width) * u64::from(height);
  let intermediate = pixels(intermediate);
  intermediate > MAX_INTERMEDIATE_PIXELS && intermediate / 2 > pixels(source).max(pixels(result))
}

/// Like the `resize` functions of [`DynamicImage`], but safe for very long and thin images.
pub(crate) fn resize(
  image: &DynamicImage,
  width: u32,
  height: u32,
  fit: ResizeFit,
  filter: ResizeFilterType,
) -> Result<DynamicImage> {
  let source = (image.width(), image.height());
  match fit {
    ResizeFit::Cover => {
      let (full_width, full_height) = resize_dimensions(source.0, source.1, width, height, true);
      let intermediate = (full_width.max(source.0), full_height);
      if is_too_large(intermediate, source, (width, height)) {
        return crop_and_resize(image, width, height, filter);
      }
      Ok(image.resize_to_fill(width, height, filter.into()))
    }
    ResizeFit::Fill | ResizeFit::Inside => {
      let (width, height) = match fit {
        ResizeFit::Inside => resize_dimensions(source.0, source.1, width, height, false),
        _ => (width, height),
      };
      if resizes_width_first(source, (width, height)) {
        return Ok(resize_width_first(image, width, height, filter));
      }
      Ok(image.resize_exact(width, height, filter.into()))
    }
  }
}

/// Both resizers change the height first. Returns whether to change the width first instead.
pub(crate) fn resizes_width_first(source: (u32, u32), result: (u32, u32)) -> bool {
  is_too_large((source.0, result.1), source, result)
}

fn resize_width_first(
  image: &DynamicImage,
  width: u32,
  height: u32,
  filter: ResizeFilterType,
) -> DynamicImage {
  let transpose = |image: &DynamicImage| image.rotate90().fliph();
  transpose(&transpose(image).resize_exact(height, width, filter.into()))
}

/// `image` resizes everything and then crops at a whole pixel. This crops the source at the exact
/// position, so it only computes what is left.
fn crop_and_resize(
  image: &DynamicImage,
  width: u32,
  height: u32,
  filter: ResizeFilterType,
) -> Result<DynamicImage> {
  let algorithm = match filter {
    ResizeFilterType::Nearest => fr::ResizeAlg::Nearest,
    ResizeFilterType::Triangle => fr::ResizeAlg::Convolution(fr::FilterType::Bilinear),
    ResizeFilterType::CatmullRom => fr::ResizeAlg::Convolution(fr::FilterType::CatmullRom),
    ResizeFilterType::Gaussian => fr::ResizeAlg::Convolution(fr::FilterType::Gaussian),
    ResizeFilterType::Lanczos3 => fr::ResizeAlg::Convolution(fr::FilterType::Lanczos3),
  };
  let options = fr::ResizeOptions::new()
    .resize_alg(algorithm)
    // `image` does not weight colors by alpha either.
    .use_alpha(false)
    .fit_into_destination(None);
  let mut resized = DynamicImage::new(width, height, image.color());
  fr::Resizer::new()
    .resize(image, &mut resized, &options)
    .map_err(|err| Error::new(Status::GenericFailure, format!("{err}")))?;
  Ok(resized)
}

#[cfg(test)]
mod tests {
  use super::*;
  use image::{ColorType::*, ImageBuffer, Rgba};

  const FILTERS: [ResizeFilterType; 5] = [
    ResizeFilterType::Nearest,
    ResizeFilterType::Triangle,
    ResizeFilterType::CatmullRom,
    ResizeFilterType::Gaussian,
    ResizeFilterType::Lanczos3,
  ];

  /// A smooth image in every color type that the decoders produce.
  fn sources(width: u32, height: u32) -> impl Iterator<Item = DynamicImage> {
    let wave = |position: u32, period: f32| {
      let angle = position as f32 / period * std::f32::consts::TAU;
      (128.0 + 100.0 * angle.sin()) as u8
    };
    let source = DynamicImage::ImageRgba8(ImageBuffer::from_fn(width, height, |x, y| {
      let i = x + y;
      Rgba([wave(i, 40.0), wave(i, 60.0), wave(i, 90.0), wave(i, 130.0)])
    }));
    [
      L8, La8, Rgb8, Rgba8, L16, La16, Rgb16, Rgba16, Rgb32F, Rgba32F,
    ]
    .into_iter()
    .map(move |color| {
      let mut image = DynamicImage::new(width, height, color);
      image::imageops::replace(&mut image, &source, 0, 0);
      image
    })
  }

  fn assert_similar(actual: &DynamicImage, expected: &DynamicImage, what: &str) {
    assert_eq!(actual.color(), expected.color(), "{what}");
    assert_eq!(
      (actual.width(), actual.height()),
      (expected.width(), expected.height()),
      "{what}"
    );
    for (a, b) in actual.to_rgba8().iter().zip(expected.to_rgba8().iter()) {
      assert!(a.abs_diff(*b) <= 3, "{what}: {a} vs {b}");
    }
  }

  #[test]
  fn crop_and_resize_matches_the_image_crate() {
    // Sizes where `image` crops at the exact position, too.
    for (width, height) in [(1, 400), (400, 1), (30, 300)] {
      for image in sources(width, height) {
        for (filter_index, filter) in FILTERS.into_iter().enumerate().skip(1) {
          let actual = crop_and_resize(&image, 20, 20, filter).unwrap();
          let expected = image.resize_to_fill(20, 20, filter.into());
          let what = format!("{width}x{height} {:?} filter {filter_index}", image.color());
          assert_similar(&actual, &expected, &what);
        }
      }
    }
  }

  #[test]
  fn resize_width_first_matches_the_image_crate() {
    for image in sources(97, 5) {
      for (filter_index, filter) in FILTERS.into_iter().enumerate() {
        let actual = resize_width_first(&image, 20, 40, filter);
        let expected = image.resize_exact(20, 40, filter.into());
        let what = format!("{:?} filter {filter_index}", image.color());
        assert_similar(&actual, &expected, &what);
        if matches!(filter, ResizeFilterType::Nearest) {
          assert_eq!(actual, expected, "{what}");
        }
      }
    }
  }

  #[test]
  fn only_avoids_intermediate_images_that_are_much_larger() {
    for (source, result, expected) in [
      ((1 << 20, 1), (300, 300), true),
      ((1 << 20, 1), (300, 30), false),
      // The first step is smaller than the source.
      ((16400, 16400), (8200, 8200), false),
      ((16384, 32000), (16000, 8200), false),
      // The first step is not much larger than the result.
      ((16000, 100), (15000, 16000), false),
      ((1, 1 << 20), (300, 300), false),
      ((u32::MAX, 1), (1, u32::MAX), true),
    ] {
      assert_eq!(
        resizes_width_first(source, result),
        expected,
        "{source:?} to {result:?}"
      );
    }
  }

  #[test]
  fn extreme_aspect_ratios_do_not_need_a_huge_intermediate_image() {
    let mut tall = DynamicImage::new(1, 1 << 20, L8);
    tall.invert();
    let wide = tall.rotate90();
    for image in [&tall, &wide] {
      for fit in [ResizeFit::Cover, ResizeFit::Fill] {
        for filter in FILTERS {
          let resized = resize(image, 300, 300, fit, filter).unwrap();
          assert_eq!((resized.width(), resized.height()), (300, 300));
          assert!(resized.as_bytes().iter().all(|value| *value >= 254));
        }
      }
    }
  }
}
