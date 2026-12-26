use fast_image_resize as fr;
use fr::{FilterType, images::Image};
use image::DynamicImage;
use napi::bindgen_prelude::*;
use napi_derive::napi;

use crate::resize::resizes_width_first;

#[napi]
#[derive(Default, Clone, Copy)]
pub enum FastResizeFilter {
  /// Each pixel of source image contributes to one pixel of the
  /// destination image with identical weights. For upscaling is equivalent
  /// of `Nearest` resize algorithm.
  Box,
  /// Bilinear filter calculate the output pixel value using linear
  /// interpolation on all pixels that may contribute to the output value.
  Bilinear,
  /// Hamming filter has the same performance as `Bilinear` filter while
  /// providing the image downscaling quality comparable to bicubic
  /// (`CatmulRom` or `Mitchell`). Produces a sharper image than `Bilinear`,
  /// doesn't have dislocations on local level like with `Box`.
  /// The filter don’t show good quality for the image upscaling.
  Hamming,
  /// Catmull-Rom bicubic filter calculate the output pixel value using
  /// cubic interpolation on all pixels that may contribute to the output
  /// value.
  CatmullRom,
  /// Mitchell–Netravali bicubic filter calculate the output pixel value
  /// using cubic interpolation on all pixels that may contribute to the
  /// output value.
  Mitchell,
  /// Lanczos3 filter calculate the output pixel value using a high-quality
  /// Lanczos filter (a truncated sinc) on all pixels that may contribute
  /// to the output value.
  #[default]
  Lanczos3,
}

impl From<FastResizeFilter> for FilterType {
  fn from(value: FastResizeFilter) -> Self {
    match value {
      FastResizeFilter::Box => FilterType::Box,
      FastResizeFilter::Bilinear => FilterType::Bilinear,
      FastResizeFilter::Hamming => FilterType::Hamming,
      FastResizeFilter::CatmullRom => FilterType::CatmullRom,
      FastResizeFilter::Mitchell => FilterType::Mitchell,
      FastResizeFilter::Lanczos3 => FilterType::Lanczos3,
    }
  }
}

#[napi]
#[derive(Clone, Copy, Default)]
pub enum ResizeFit {
  /// (default) Preserving aspect ratio
  /// ensure the image covers both provided dimensions by cropping/clipping to fit.
  #[default]
  Cover,
  /// Ignore the aspect ratio of the input and stretch to both provided dimensions.
  Fill,
  /// Preserving aspect ratio
  /// resize the image to be as large as possible while ensuring its dimensions are less than or equal to both those specified.
  Inside,
}

#[napi(object)]
#[derive(Clone, Copy)]
pub struct FastResizeOptions {
  pub width: u32,
  /// Follows the aspect ratio by default. This is an error if the result would be larger than both
  /// the source and 2^28 pixels (16384x16384).
  pub height: Option<u32>,
  pub filter: Option<FastResizeFilter>,
  pub fit: Option<ResizeFit>,
}

pub fn fast_resize(img: DynamicImage, options: FastResizeOptions) -> Result<Image<'static>> {
  let width = img.width();
  let height = img.height();
  let fit = options.fit.unwrap_or_default();
  // Create container for data of destination image
  let mut dst_width = options.width;
  let (mut dst_height, fit) =
    crate::utils::resize_target(width, height, options.width, options.height, fit)?;

  let mut resize_options = fr::ResizeOptions {
    algorithm: fr::ResizeAlg::Convolution(options.filter.unwrap_or_default().into()),
    ..Default::default()
  };

  match fit {
    ResizeFit::Cover => {
      resize_options = resize_options.fit_into_destination(None);
    }
    ResizeFit::Fill => {}
    ResizeFit::Inside => {
      let (width, height) =
        crate::utils::resize_dimensions(width, height, dst_width, dst_height, false);
      dst_width = width;
      dst_height = height;
    }
  }
  let mut dst_image = Image::new(dst_width, dst_height, fr::PixelType::U8x4);

  if width == 0 || height == 0 || dst_width == 0 || dst_height == 0 {
    return Ok(dst_image);
  }

  let has_alpha = img.color().has_alpha();
  // The caller owns a working image, separate from the Transformer's cached source.
  let mut src_image = Image::from_vec_u8(
    width,
    height,
    img.into_rgba8().into_raw(),
    fr::PixelType::U8x4,
  )
  .map_err(|err| Error::new(Status::GenericFailure, format!("{err}")))?;

  // Only identical dimensions or a crop-only Cover can qualify for the
  // resizer's direct-copy shortcut. Leave its exact (including floating-point
  // crop coordinates) decision to the resizer in those cases.
  let may_direct_copy = (width == dst_width && height == dst_height)
    || (matches!(fit, ResizeFit::Cover)
      && ((width == dst_width && dst_height <= height)
        || (height == dst_height && dst_width <= width)));
  let alpha = fr::MulDiv::default();
  if !may_direct_copy {
    // The resizer needs 48 bytes for every pixel of a side. `Cover` only uses a part of such a source.
    const MAX_SIDE: u32 = if cfg!(target_pointer_width = "64") {
      1 << 26
    } else {
      1 << 24
    };
    if width.max(height) > MAX_SIDE && !matches!(fit, ResizeFit::Cover) {
      return Err(Error::new(
        Status::InvalidArg,
        format!("fastResize() cannot resize {width}x{height}. Use resize() instead"),
      ));
    }
    resize_options = resize_options.use_alpha(false);
    // RGB conversion fills alpha with 255. Only the input multiply is an identity: fixed-point
    // convolution can still produce alpha < 255, so opaque sources need the divide below.
    if has_alpha {
      alpha
        .multiply_alpha_inplace(&mut src_image)
        .map_err(|err| Error::new(Status::GenericFailure, format!("{err}")))?;
    }
  }

  let mut resizer = fr::Resizer::new();
  if matches!(fit, ResizeFit::Fill) && resizes_width_first((width, height), (dst_width, dst_height))
  {
    let mut narrow_image = Image::new(dst_width, height, fr::PixelType::U8x4);
    resizer
      .resize(&src_image, &mut narrow_image, Some(&resize_options))
      .map_err(|err| Error::new(Status::GenericFailure, format!("{err}")))?;
    src_image = narrow_image;
  }
  resizer
    .resize(&src_image, &mut dst_image, Some(&resize_options))
    .map_err(|err| Error::new(Status::GenericFailure, format!("{err}")))?;

  if !may_direct_copy {
    alpha
      .divide_alpha_inplace(&mut dst_image)
      .map_err(|err| Error::new(Status::GenericFailure, format!("{err}")))?;
  }
  Ok(dst_image)
}

#[cfg(test)]
mod tests {
  use super::*;
  use image::{Rgba, RgbaImage};

  #[test]
  fn fast_resize_matches_resizer_alpha_handling() {
    for (src_width, src_height, width, height, fit) in [
      (17, 13, 7, Some(5), ResizeFit::Fill),
      (17, 13, 23, Some(19), ResizeFit::Fill),
      (17, 13, 17, Some(13), ResizeFit::Fill),
      (17, 13, 17, Some(7), ResizeFit::Fill),
      (17, 13, 9, Some(13), ResizeFit::Cover),
      (17, 13, 10, Some(13), ResizeFit::Cover),
      (17, 13, 17, Some(23), ResizeFit::Cover),
      (17, 13, 23, Some(13), ResizeFit::Cover),
      (17, 13, 7, Some(5), ResizeFit::Cover),
      (17, 13, 7, Some(4), ResizeFit::Inside),
      (30, 22, 15, Some(22), ResizeFit::Cover),
      (22, 30, 22, Some(15), ResizeFit::Cover),
      (17, 13, 0, Some(5), ResizeFit::Fill),
      (17, 13, 7, Some(0), ResizeFit::Cover),
      (100, 1, 5, None, ResizeFit::Fill),
      (17, 13, 0, Some(0), ResizeFit::Inside),
      (0, 13, 7, Some(5), ResizeFit::Fill),
      (17, 0, 7, Some(5), ResizeFit::Cover),
    ] {
      let pixels = image::RgbaImage::from_fn(src_width, src_height, |x, y| {
        let i = (y * src_width + x) as u8;
        image::Rgba([i, 255 - i, 97, [0, 1, 17, 127, 254, 255][i as usize % 6]])
      });
      // Compare against the resizer's default alpha handling.
      let src = Image::from_vec_u8(
        src_width,
        src_height,
        pixels.clone().into_raw(),
        fr::PixelType::U8x4,
      )
      .unwrap();
      let mut options = fr::ResizeOptions::default();
      let (dst_height, fit) =
        crate::utils::resize_target(src_width, src_height, width, height, fit).unwrap();
      let (dst_width, dst_height) = match fit {
        ResizeFit::Cover => {
          options = options.fit_into_destination(None);
          (width, dst_height)
        }
        ResizeFit::Inside => {
          crate::utils::resize_dimensions(src_width, src_height, width, dst_height, false)
        }
        ResizeFit::Fill => (width, dst_height),
      };
      let mut expected = Image::new(dst_width, dst_height, fr::PixelType::U8x4);
      fr::Resizer::new()
        .resize(&src, &mut expected, Some(&options))
        .unwrap();

      let actual = fast_resize(
        DynamicImage::ImageRgba8(pixels),
        FastResizeOptions {
          width,
          height,
          fit: Some(fit),
          filter: None,
        },
      )
      .unwrap();
      assert_eq!((actual.width(), actual.height()), (dst_width, dst_height));
      assert_eq!(
        actual.buffer(),
        expected.buffer(),
        "{src_width}x{src_height} -> {dst_width}x{dst_height}"
      );
    }
  }

  #[test]
  fn fast_resize_rgb_matches_opaque_rgba() {
    // With a wide Box kernel, rounded weights can reduce even constant alpha.
    for (width, height) in [(1, 1), (13, 1), (5, 0)] {
      let rgb = DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
        8372,
        1,
        image::Rgb([200, 160, 90]),
      ));
      let rgba = DynamicImage::ImageRgba8(rgb.to_rgba8());
      let options = FastResizeOptions {
        width,
        height: Some(height),
        fit: Some(ResizeFit::Fill),
        filter: Some(FastResizeFilter::Box),
      };
      assert_eq!(
        fast_resize(rgb, options).unwrap().buffer(),
        fast_resize(rgba, options).unwrap().buffer()
      );
    }
  }

  #[test]
  fn fast_resize_weights_colors_by_alpha_once() {
    // Box averages two source samples. Straight RGB is the alpha-weighted
    // sum divided by the summed alpha: red=255*64/256, blue=255*192/256.
    let image = DynamicImage::ImageRgba8(
      RgbaImage::from_raw(2, 1, vec![255, 0, 0, 64, 0, 0, 255, 192]).unwrap(),
    );
    let result = fast_resize(
      image,
      FastResizeOptions {
        width: 1,
        height: Some(1),
        filter: Some(FastResizeFilter::Box),
        fit: Some(ResizeFit::Fill),
      },
    )
    .unwrap();
    assert_eq!(result.buffer(), &[64, 0, 191, 128]);
  }

  #[test]
  fn fast_resize_ignores_transparent_rgb_during_convolution() {
    // Blue is below 255 on purpose: a second divide by alpha would brighten it,
    // while a saturated value would clip and hide that.
    let image = DynamicImage::ImageRgba8(
      RgbaImage::from_raw(2, 1, vec![255, 0, 0, 0, 0, 0, 100, 255]).unwrap(),
    );
    let result = fast_resize(
      image,
      FastResizeOptions {
        width: 1,
        height: Some(1),
        filter: Some(FastResizeFilter::Box),
        fit: Some(ResizeFit::Fill),
      },
    )
    .unwrap();
    assert_eq!(result.buffer(), &[0, 0, 100, 128]);
  }

  #[test]
  fn fast_resize_preserves_direct_copy_pixels() {
    let pixels = RgbaImage::from_fn(6, 2, |x, y| {
      Rgba([x as u8 * 37, y as u8 * 91, 127, x as u8])
    });
    let image = DynamicImage::ImageRgba8(pixels.clone());
    let same = fast_resize(
      image,
      FastResizeOptions {
        width: 6,
        height: Some(2),
        filter: None,
        fit: Some(ResizeFit::Fill),
      },
    )
    .unwrap();
    assert_eq!(same.buffer(), pixels.as_raw());

    // Uniform columns make the crop test independent of Cover alignment.
    let crop_pixels = RgbaImage::from_fn(6, 2, |_, y| Rgba([37, y as u8 * 91, 127, y as u8]));
    let crop_image = DynamicImage::ImageRgba8(crop_pixels.clone());
    let cropped = fast_resize(
      crop_image,
      FastResizeOptions {
        width: 2,
        height: Some(2),
        filter: None,
        fit: Some(ResizeFit::Cover),
      },
    )
    .unwrap();
    let expected = image::imageops::crop_imm(&crop_pixels, 0, 0, 2, 2).to_image();
    assert_eq!(cropped.buffer(), expected.as_raw());
  }

  #[test]
  fn fast_resize_cover_crops_from_center_on_both_axes() {
    for (width, height, left, top) in [(6, 2, 2, 0), (2, 6, 0, 2)] {
      let pixels = RgbaImage::from_fn(width, height, |x, y| {
        Rgba([x as u8 * 37, y as u8 * 37, 91, 255])
      });
      let image = DynamicImage::ImageRgba8(pixels.clone());
      let result = fast_resize(
        image,
        FastResizeOptions {
          width: 2,
          height: Some(2),
          filter: None,
          fit: Some(ResizeFit::Cover),
        },
      )
      .unwrap();
      let expected = image::imageops::crop_imm(&pixels, left, top, 2, 2).to_image();
      assert_eq!(result.buffer(), expected.as_raw());
    }
  }

  #[test]
  fn fast_resize_cover_centers_before_downsampling() {
    for (width, height) in [(8, 4), (4, 8)] {
      // Four central samples along the long axis are preserved, then Box
      // averages each adjacent pair. Other channels distinguish the short axis.
      let pixels = RgbaImage::from_fn(width, height, |x, y| {
        Rgba([x as u8 * 20, y as u8 * 20, 91, 255])
      });
      let image = DynamicImage::ImageRgba8(pixels);
      let result = fast_resize(
        image,
        FastResizeOptions {
          width: 2,
          height: Some(2),
          filter: Some(FastResizeFilter::Box),
          fit: Some(ResizeFit::Cover),
        },
      )
      .unwrap();
      let left = ((width - 4) / 2 * 20) as u8;
      let top = ((height - 4) / 2 * 20) as u8;
      assert_eq!(
        result.buffer(),
        &[
          left + 10,
          top + 10,
          91,
          255,
          left + 50,
          top + 10,
          91,
          255,
          left + 10,
          top + 50,
          91,
          255,
          left + 50,
          top + 50,
          91,
          255,
        ]
      );
    }
  }

  #[test]
  fn fast_resize_cover_interpolates_half_pixel_center() {
    // A 17 -> 10 crop starts at 3.5. Rounding to either column loses the midpoint.
    let pixels = RgbaImage::from_fn(17, 13, |x, _| Rgba([x as u8 * 10, 0, 0, 255]));
    let image = DynamicImage::ImageRgba8(pixels);
    let result = fast_resize(
      image,
      FastResizeOptions {
        width: 10,
        height: Some(13),
        filter: Some(FastResizeFilter::Bilinear),
        fit: Some(ResizeFit::Cover),
      },
    )
    .unwrap();
    let expected = RgbaImage::from_fn(10, 13, |x, _| Rgba([35 + x as u8 * 10, 0, 0, 255]));
    assert_eq!(result.buffer(), expected.as_raw());
  }
}
