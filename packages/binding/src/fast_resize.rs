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

pub fn fast_resize<'env>(
  img: &'env DynamicImage,
  options: FastResizeOptions,
) -> Result<Image<'env>> {
  let width = img.width();
  let height = img.height();
  let mut rgba8 = img.to_rgba8();
  let src_image = Image::from_slice_u8(width, height, rgba8.as_mut(), fr::PixelType::U8x4)
    .map_err(|err| Error::new(Status::GenericFailure, format!("{err}")))?;

  // Create container for data of destination image
  let mut dst_width = options.width;
  let mut dst_height = options
    .height
    .unwrap_or_else(|| (options.width as f32 / img.width() as f32 * img.height() as f32) as u32);

  let mut resize_options = fr::ResizeOptions {
    algorithm: fr::ResizeAlg::Convolution(options.filter.unwrap_or_default().into()),
    ..Default::default()
  };

  match options.fit.unwrap_or_default() {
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
  let mut dst_image = Image::new(dst_width, dst_height, src_image.pixel_type());

  // The resizer handles alpha premultiplication and division for convolution.
  // Direct copies keep the original RGBA bytes.
  let mut resizer = fr::Resizer::new();
  resizer
    .resize(&src_image, &mut dst_image, Some(&resize_options))
    .map_err(|err| Error::new(Status::GenericFailure, format!("{err}")))?;

  Ok(dst_image)
}

#[cfg(test)]
mod tests {
  use super::*;
  use image::{Rgba, RgbaImage};

  #[test]
  fn fast_resize_weights_colors_by_alpha_once() {
    // Box averages two source samples. Straight RGB is the alpha-weighted
    // sum divided by the summed alpha: red=255*64/256, blue=255*192/256.
    let image = DynamicImage::ImageRgba8(
      RgbaImage::from_raw(2, 1, vec![255, 0, 0, 64, 0, 0, 255, 192]).unwrap(),
    );
    let result = fast_resize(
      &image,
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
    let image = DynamicImage::ImageRgba8(
      RgbaImage::from_raw(2, 1, vec![255, 0, 0, 0, 0, 0, 255, 255]).unwrap(),
    );
    let result = fast_resize(
      &image,
      FastResizeOptions {
        width: 1,
        height: Some(1),
        filter: Some(FastResizeFilter::Box),
        fit: Some(ResizeFit::Fill),
      },
    )
    .unwrap();
    assert_eq!(result.buffer(), &[0, 0, 255, 128]);
  }

  #[test]
  fn fast_resize_preserves_direct_copy_pixels() {
    let pixels = RgbaImage::from_fn(6, 2, |x, y| {
      Rgba([x as u8 * 37, y as u8 * 91, 127, x as u8])
    });
    let image = DynamicImage::ImageRgba8(pixels.clone());
    let same = fast_resize(
      &image,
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
      &crop_image,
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
        &image,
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
        &image,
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
      &image,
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
