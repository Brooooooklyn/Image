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
  // The caller owns a working image, separate from the Transformer's cached source.
  let mut src_image = Image::from_vec_u8(
    width,
    height,
    img.into_rgba8().into_raw(),
    fr::PixelType::U8x4,
  )
  .map_err(|err| Error::new(Status::GenericFailure, format!("{err}")))?;

  // Create container for data of destination image
  let mut dst_width = options.width;
  let mut dst_height = options
    .height
    .unwrap_or((options.width as f32 / width as f32 * height as f32) as u32);

  let mut resize_options = fr::ResizeOptions {
    algorithm: fr::ResizeAlg::Convolution(options.filter.unwrap_or_default().into()),
    ..Default::default()
  };

  match options.fit.unwrap_or_default() {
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
  let mut dst_image = Image::new(dst_width, dst_height, src_image.pixel_type());

  // Historically both this binding and the convolution premultiply and undo alpha.
  // Preserve both rounding steps, but use the working pixels for the inner pass
  // instead of letting the resizer allocate a second full-size alpha buffer.
  // If either axis matches, Cover may be a pure crop. Let the resizer decide
  // whether to skip its inner pass for direct copies in that case.
  let passes = if width != dst_width && height != dst_height {
    resize_options = resize_options.use_alpha(false);
    2
  } else {
    1
  };
  let alpha = fr::MulDiv::default();
  for _ in 0..passes {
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
    let pixels = image::RgbaImage::from_fn(17, 13, |x, y| {
      let i = (y * 17 + x) as u8;
      image::Rgba([i, 255 - i, 97, [0, 1, 17, 127, 254, 255][i as usize % 6]])
    });
    // Reference path: premultiply once and let fast_image_resize handle
    // convolution alpha internally (or skip it for an exact copy).
    let mut src =
      Image::from_vec_u8(17, 13, pixels.clone().into_raw(), fr::PixelType::U8x4).unwrap();
    let alpha = fr::MulDiv::default();
    alpha.multiply_alpha_inplace(&mut src).unwrap();
    for (width, height, fit) in [
      (7, 5, ResizeFit::Fill),
      (23, 19, ResizeFit::Fill),
      (17, 13, ResizeFit::Fill),
      (17, 7, ResizeFit::Fill),
      (9, 13, ResizeFit::Cover),
      (7, 5, ResizeFit::Cover),
    ] {
      let mut options = fr::ResizeOptions::default();
      if matches!(fit, ResizeFit::Cover) {
        options = options.fit_into_destination(Some((width as f64 / 2., height as f64 / 2.)));
      }
      let mut expected = Image::new(width, height, fr::PixelType::U8x4);
      fr::Resizer::new()
        .resize(&src, &mut expected, Some(&options))
        .unwrap();
      alpha.divide_alpha_inplace(&mut expected).unwrap();

      let actual = fast_resize(
        DynamicImage::ImageRgba8(pixels.clone()),
        FastResizeOptions {
          width,
          height: Some(height),
          fit: Some(fit),
          filter: None,
        },
      )
      .unwrap();
      assert_eq!(actual.buffer(), expected.buffer(), "{width}x{height}");
    }
  }
}
