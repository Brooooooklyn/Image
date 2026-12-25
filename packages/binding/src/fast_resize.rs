use fast_image_resize as fr;
use fr::{FilterType, images::Image};
use image::DynamicImage;
use napi::bindgen_prelude::*;
use napi_derive::napi;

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
  pub height: Option<u32>,
  pub filter: Option<FastResizeFilter>,
  pub fit: Option<ResizeFit>,
}

pub fn fast_resize(img: DynamicImage, options: FastResizeOptions) -> Result<Image<'static>> {
  let width = img.width();
  let height = img.height();
  // Create container for data of destination image
  let mut dst_width = options.width;
  let mut dst_height = options
    .height
    .unwrap_or((options.width as f32 / width as f32 * height as f32) as u32);

  let mut resize_options = fr::ResizeOptions {
    algorithm: fr::ResizeAlg::Convolution(options.filter.unwrap_or_default().into()),
    ..Default::default()
  };

  let fit = options.fit.unwrap_or_default();
  match fit {
    ResizeFit::Cover => {
      resize_options = resize_options
        .fit_into_destination(Some(((dst_width as f64) / 2.0, (dst_height as f64) / 2.0)));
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

  // Historically both this binding and the convolution premultiply and undo alpha.
  // Preserve both rounding steps, but use the working pixels for the inner pass
  // instead of letting the resizer allocate a second full-size alpha buffer.
  // Only identical dimensions or a crop-only Cover can qualify for the
  // resizer's direct-copy shortcut. Leave its exact (including floating-point
  // crop coordinates) decision to the resizer in those cases.
  let may_direct_copy = (width == dst_width && height == dst_height)
    || (matches!(fit, ResizeFit::Cover)
      && ((width == dst_width && dst_height <= height)
        || (height == dst_height && dst_width <= width)));
  let passes = if !may_direct_copy {
    resize_options = resize_options.use_alpha(false);
    2
  } else {
    1
  };
  let alpha = fr::MulDiv::default();
  // Conversion fills missing alpha with 255, so source multiplication is
  // an identity. Fixed-point convolution can still produce alpha < 255.
  let source_passes = if has_alpha { passes } else { 0 };
  for _ in 0..source_passes {
    alpha
      .multiply_alpha_inplace(&mut src_image)
      .map_err(|err| Error::new(Status::GenericFailure, format!("{err}")))?;
  }

  fr::Resizer::new()
    .resize(&src_image, &mut dst_image, Some(&resize_options))
    .map_err(|err| Error::new(Status::GenericFailure, format!("{err}")))?;

  for _ in 0..passes {
    alpha
      .divide_alpha_inplace(&mut dst_image)
      .map_err(|err| Error::new(Status::GenericFailure, format!("{err}")))?;
  }
  Ok(dst_image)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn fast_resize_preserves_alpha_rounding() {
    for (src_width, src_height, width, height, fit) in [
      (17, 13, 7, Some(5), ResizeFit::Fill),
      (17, 13, 23, Some(19), ResizeFit::Fill),
      (17, 13, 17, Some(13), ResizeFit::Fill),
      (17, 13, 17, Some(7), ResizeFit::Fill),
      (17, 13, 9, Some(13), ResizeFit::Cover),
      (17, 13, 17, Some(23), ResizeFit::Cover),
      (17, 13, 23, Some(13), ResizeFit::Cover),
      (17, 13, 7, Some(5), ResizeFit::Cover),
      (17, 13, 7, Some(4), ResizeFit::Inside),
      (30, 22, 15, Some(22), ResizeFit::Cover),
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
      // Reference path: premultiply once and let fast_image_resize handle
      // convolution alpha internally (or skip it for an exact copy).
      let mut src = Image::from_vec_u8(
        src_width,
        src_height,
        pixels.clone().into_raw(),
        fr::PixelType::U8x4,
      )
      .unwrap();
      let alpha = fr::MulDiv::default();
      alpha.multiply_alpha_inplace(&mut src).unwrap();
      let mut options = fr::ResizeOptions::default();
      let dst_height =
        height.unwrap_or((width as f32 / src_width as f32 * src_height as f32) as u32);
      let (dst_width, dst_height) = match fit {
        ResizeFit::Cover => {
          options = options.fit_into_destination(Some((width as f64 / 2., dst_height as f64 / 2.)));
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
      alpha.divide_alpha_inplace(&mut expected).unwrap();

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
}
