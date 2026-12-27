//! How much memory `resvg` needs for a tree.
//!
//! It draws patterns, masks, clip paths, filters and transparent groups into images of their own.
//! They exist at the same time when they are nested, and a pattern can be far larger than the SVG:
//! without `patternUnits`, `width="40"` means 40 times the size of the shape. This follows the
//! renderer and adds up the sizes of those images without creating them.

use napi::bindgen_prelude::*;
use resvg::{
  tiny_skia::{IntRect, Transform},
  usvg::{ClipPath, Group, ImageKind, Mask, Node, Paint, Path, Pattern, Tree, filter::Filter},
};

/// 8 GiB, or 2 GiB where a process cannot have more than 4 GiB. A filter can cover 25 times the size
/// of the SVG and needs several images, so a common shadow or glow at 3840x2160 can take 5 GiB.
const MAX_PIXELS: u64 = if cfg!(target_pointer_width = "64") {
  1 << 31
} else {
  1 << 29
};

/// Returns an error if rendering `tree` at `width` x `height` takes too much memory.
pub(super) fn check(tree: &Tree, width: u32, height: u32, scale: f32) -> Result<()> {
  let checker = Checker {
    max_pixels: MAX_PIXELS,
  };
  let Some(canvas) = Canvas::new(width, height) else {
    return Ok(());
  };
  let transform = Transform::from_scale(scale, scale);
  checker.nodes(tree.root(), &canvas, transform, 0)
}

/// An image that the renderer draws into. See `Context` in `resvg`.
#[derive(Clone, Copy)]
struct Canvas {
  width: u32,
  height: u32,
  /// The part that ends up in the final image.
  needed: IntRect,
  /// The most that a filter may cover.
  max_filter: IntRect,
  /// The content is moved by an unknown distance.
  is_moved: bool,
}

impl Canvas {
  fn new(width: u32, height: u32) -> Option<Self> {
    let start = |size: u32| i32::try_from(size).unwrap_or(i32::MAX).saturating_mul(-2);
    let huge = || IntRect::from_ltrb(i32::MIN / 2, i32::MIN / 2, i32::MAX / 2, i32::MAX / 2);
    Some(Self {
      width,
      height,
      needed: IntRect::from_xywh(0, 0, width, height)?,
      max_filter: IntRect::from_xywh(
        start(width),
        start(height),
        width.saturating_mul(5),
        height.saturating_mul(5),
      )
      .or_else(huge)?,
      is_moved: false,
    })
  }

  fn pixels(&self) -> u64 {
    u64::from(self.width) * u64::from(self.height)
  }
}

struct Checker {
  /// Not counting the final image.
  max_pixels: u64,
}

/// `used` is always the number of pixels in the images that exist at that point.
impl Checker {
  /// Add an image of `pixels`. New images are empty, and the system only provides memory for the
  /// part that is drawn to.
  fn allocate(&self, used: u64, pixels: u64, drawn_pixels: u64) -> Result<u64> {
    /// Finding out takes longer than allocating a smaller image.
    const LARGE: u64 = 1 << 24;
    let used = used.saturating_add(drawn_pixels);
    if used > self.max_pixels || (pixels > LARGE && !can_allocate(pixels)) {
      return Err(super::error("Rendering the SVG takes too much memory"));
    }
    Ok(used)
  }

  fn nodes(&self, parent: &Group, canvas: &Canvas, transform: Transform, used: u64) -> Result<()> {
    for node in parent.children() {
      match node {
        Node::Group(group) => self.group(group, canvas, transform, used)?,
        Node::Text(text) => self.group(text.flattened(), canvas, transform, used)?,
        Node::Path(path) => self.path(path, canvas, transform, used)?,
        Node::Image(image) if !image.is_visible() => {}
        Node::Image(image) => match image.kind() {
          ImageKind::SVG(tree) => {
            let used = self.allocate(used, canvas.pixels(), canvas.pixels())?;
            if let Some(sub_canvas) = Canvas::new(canvas.width, canvas.height) {
              let is_moved = canvas.is_moved;
              let sub_canvas = Canvas {
                is_moved,
                ..sub_canvas
              };
              self.nodes(tree.root(), &sub_canvas, transform, used)?;
            }
          }
          _ => {
            let size = image.size();
            let pixels = (f64::from(size.width()) * f64::from(size.height())) as u64;
            self.allocate(used, pixels, pixels)?;
          }
        },
      }
    }
    Ok(())
  }

  fn path(&self, path: &Path, canvas: &Canvas, transform: Transform, used: u64) -> Result<()> {
    let bounds = path.data().bounds();
    // The renderer does not fill horizontal and vertical lines.
    let has_area = bounds.width() != 0.0 && bounds.height() != 0.0;
    let fill = path.fill().filter(|_| has_area).map(|fill| fill.paint());
    let stroke = path.stroke().map(|stroke| stroke.paint());
    for paint in fill.into_iter().chain(stroke) {
      if let Paint::Pattern(pattern) = paint
        && path.is_visible()
      {
        self.pattern(pattern, canvas, transform, used)?;
      }
    }
    Ok(())
  }

  fn pattern(
    &self,
    pattern: &Pattern,
    canvas: &Canvas,
    transform: Transform,
    used: u64,
  ) -> Result<()> {
    let (sx, sy) = transform.pre_concat(pattern.transform()).get_scale();
    let rect = pattern.rect();
    let width = (rect.width() * sx).round() as u32;
    let height = (rect.height() * sy).round() as u32;
    // The renderer skips a pattern that is too wide for an image.
    if width > i32::MAX as u32 / 4 {
      return Ok(());
    }
    let Some(tile) = Canvas::new(width, height) else {
      // It also skips one that is empty or too high, but creates the image first.
      let pixels = u64::from(width) * u64::from(height);
      return self.allocate(used, pixels, 0).map(drop);
    };
    let tile = Canvas {
      max_filter: canvas.max_filter,
      ..tile
    };
    let (sx, sy) = (width as f32 / rect.width(), height as f32 / rect.height());
    // Tiles are often much larger than their content, so that they do not repeat.
    let drawn_rows = pattern.root().layer_bounding_box().map_or(0, |bbox| {
      let start = (bbox.top() * sy - 2.0).clamp(0.0, height as f32);
      let end = (bbox.bottom() * sy + 2.0).clamp(0.0, height as f32);
      (end - start).ceil() as u64
    });
    let used = self.allocate(used, tile.pixels(), u64::from(width) * drawn_rows)?;
    self.nodes(pattern.root(), &tile, Transform::from_scale(sx, sy), used)
  }

  fn group(&self, group: &Group, canvas: &Canvas, transform: Transform, used: u64) -> Result<()> {
    let transform = transform.pre_concat(group.transform());
    if !group.should_isolate() {
      return self.nodes(group, canvas, transform, used);
    }
    let Some((layer, transform)) = layer(group, canvas, transform) else {
      return Ok(());
    };
    let used = self.allocate(used, layer.pixels(), layer.pixels())?;
    self.nodes(group, &layer, transform, used)?;
    for filter in group.filters() {
      self.filter(filter, &layer, transform, used)?;
    }
    if let Some(clip_path) = group.clip_path() {
      self.clip_path(clip_path, layer.pixels(), used)?;
    }
    if let Some(mask) = group.mask() {
      self.mask(mask, &layer, transform, used)?;
    }
    Ok(())
  }

  fn filter(&self, filter: &Filter, layer: &Canvas, transform: Transform, used: u64) -> Result<()> {
    let (sx, sy) = transform.get_scale();
    let plan = filtra::Plan::new(
      filter,
      filtra::Transform::new(sx, sy, transform.tx, transform.ty),
      layer.width,
      layer.height,
    );
    let count = plan.buffer_count() as u64;
    let pixels = plan.buffer_size().saturating_mul(count);
    let used = self.allocate(used, plan.buffer_size(), pixels)?;
    for node in filter.nodes() {
      if let filtra::types::Primitive::Image(root) = &node.primitive
        && let Some(image) = Canvas::new(layer.width, layer.height)
      {
        // The renderer moves the content to the area of the filter primitive.
        let image = Canvas {
          max_filter: image.needed,
          is_moved: true,
          ..image
        };
        self.nodes(root, &image, Transform::from_scale(sx, sy), used)?;
      }
    }
    Ok(())
  }

  fn mask(&self, mask: &Mask, layer: &Canvas, transform: Transform, used: u64) -> Result<()> {
    let used = self.allocate(used, layer.pixels(), layer.pixels())?;
    self.nodes(mask.root(), layer, transform, used)?;
    match mask.mask() {
      Some(mask) => self.mask(mask, layer, transform, used),
      None => Ok(()),
    }
  }

  fn clip_path(&self, clip_path: &ClipPath, pixels: u64, used: u64) -> Result<()> {
    let used = self.allocate(used, pixels, pixels)?;
    self.clipped_children(clip_path.root(), pixels, used)?;
    match clip_path.clip_path() {
      Some(clip_path) => self.clip_path(clip_path, pixels, used),
      None => Ok(()),
    }
  }

  fn clipped_children(&self, parent: &Group, pixels: u64, used: u64) -> Result<()> {
    for node in parent.children() {
      if let Node::Group(group) = node {
        let mut used = used;
        if let Some(clip_path) = group.clip_path() {
          used = self.allocate(used, pixels, pixels)?;
          self.clip_path(clip_path, pixels, used)?;
        }
        self.clipped_children(group, pixels, used)?;
      }
    }
    Ok(())
  }
}

/// Whether the system could provide an image of this size.
fn can_allocate(pixels: u64) -> bool {
  let bytes = usize::try_from(pixels)
    .ok()
    .and_then(|it| it.checked_mul(4));
  bytes.is_some_and(|bytes| Vec::<u8>::new().try_reserve_exact(bytes).is_ok())
}

/// The image for an isolated group and the transform for its content. `None` if the renderer skips
/// the group. See `render_group` and `render_layer` in `resvg`.
fn layer(group: &Group, canvas: &Canvas, transform: Transform) -> Option<(Canvas, Transform)> {
  let has_filters = !group.filters().is_empty();
  let rest = if has_filters {
    // Filters are applied without rotation and skew.
    let sx = transform.sx.hypot(transform.ky);
    let sy = transform.kx.hypot(transform.sy);
    Transform::from_row(
      transform.sx / sx,
      transform.ky / sx,
      transform.kx / sy,
      transform.sy / sy,
      0.0,
      0.0,
    )
  } else {
    Transform::identity()
  };
  let inverse = rest.invert()?;
  let map = |rect: IntRect| rect.to_rect().transform(inverse)?.round_out();
  let needed = map(canvas.needed)?;
  let max_filter = map(canvas.max_filter)?;
  let transform = inverse.pre_concat(transform);

  let bbox = group.layer_bounding_box()?.transform(transform)?;
  if canvas.is_moved {
    // It could be anywhere, so assume that as much as possible is visible.
    let limit = if has_filters { max_filter } else { needed };
    let size = |size: f32, max: u32| (size.ceil() as u32).saturating_add(4).min(max);
    let layer = Canvas::new(
      size(bbox.width(), limit.width()),
      size(bbox.height(), limit.height()),
    )?;
    let is_moved = true;
    return Some((
      Canvas {
        max_filter,
        is_moved,
        ..layer
      },
      transform,
    ));
  }
  let rect = if has_filters {
    let rect = IntRect::from_xywh(
      bbox.x().floor() as i32,
      bbox.y().floor() as i32,
      bbox.width().ceil().max(1.0) as u32,
      bbox.height().ceil().max(1.0) as u32,
    )?;
    intersect(rect, max_filter)?
  } else {
    let rect = IntRect::from_xywh(
      (bbox.x().floor() as i32).checked_sub(2)?,
      (bbox.y().floor() as i32).checked_sub(2)?,
      (bbox.width().ceil() as u32).checked_add(4)?,
      (bbox.height().ceil() as u32).checked_add(4)?,
    )?;
    intersect(rect, needed)?
  };
  let layer = Canvas {
    width: rect.width(),
    height: rect.height(),
    is_moved: false,
    needed: IntRect::from_xywh(0, 0, rect.width(), rect.height())?,
    max_filter: max_filter.translate(-rect.x(), -rect.y())?,
  };
  let shift = Transform::from_translate(-rect.x() as f32, -rect.y() as f32);
  Some((layer, shift.pre_concat(transform)))
}

fn intersect(a: IntRect, b: IntRect) -> Option<IntRect> {
  IntRect::from_ltrb(
    a.left().max(b.left()),
    a.top().max(b.top()),
    a.right().min(b.right()),
    a.bottom().min(b.bottom()),
  )
}

#[cfg(test)]
mod tests {
  use super::{super::*, *};

  fn tree(content: &str) -> Tree {
    let svg = format!(
      r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">{content}</svg>"#
    );
    convert(svg.as_bytes(), &Usage::default(), false).unwrap()
  }

  /// The pixels that rendering needs in addition to an image of 100x100.
  fn needed_pixels(content: &str) -> u64 {
    let tree = tree(content);
    let canvas = Canvas::new(100, 100).unwrap();
    let fits = |max_pixels| {
      let checker = Checker { max_pixels };
      let result = checker.nodes(tree.root(), &canvas, Transform::identity(), 0);
      result.is_ok()
    };
    // The smallest limit that is enough.
    let (mut low, mut high) = (0, 1 << 40);
    while low < high {
      let middle = (low + high) / 2;
      if fits(middle) {
        high = middle;
      } else {
        low = middle + 1;
      }
    }
    low
  }

  fn check_svg(content: &str) -> std::result::Result<(), String> {
    check(&tree(content), 100, 100, 1.0).map_err(|err| err.reason.clone())
  }

  const RECT: &str = r#"<rect width="100" height="100"/>"#;
  const TOO_MUCH: &str = "Rendering the SVG takes too much memory";

  #[test]
  fn counts_images_that_exist_at_the_same_time() {
    let layer = 100 * 100;
    let group = |attributes: &str, content: &str| format!("<g {attributes}>{content}</g>");
    let transparent = |content: &str| group(r#"opacity=".9""#, content);
    assert_eq!(needed_pixels(RECT), 0);
    assert_eq!(needed_pixels(&transparent(RECT)), layer);
    assert_eq!(needed_pixels(&transparent(RECT).repeat(5)), layer);
    assert_eq!(needed_pixels(&transparent(&transparent(RECT))), 2 * layer);
    // Only the visible part.
    let outside = transparent(r#"<rect x="50" width="9999" height="9999"/>"#);
    assert_eq!(needed_pixels(&outside), 52 * 100);

    let mask = r#"<mask id="b"><rect width="100" height="100" fill="white"/></mask>"#;
    let masks = format!(r#"<mask id="a" mask="url(#b)">{RECT}</mask>{mask}"#);
    let masked = group(r#"mask="url(#a)""#, RECT);
    assert_eq!(needed_pixels(&(masks + &masked)), 3 * layer);

    let clips = format!(
      r#"<clipPath id="a" clip-path="url(#b)">{RECT}</clipPath><clipPath id="b">{RECT}</clipPath>"#
    );
    let clipped = group(r#"clip-path="url(#a)""#, RECT);
    assert_eq!(needed_pixels(&(clips + &clipped)), 3 * layer);
  }

  #[test]
  fn counts_the_part_of_a_pattern_that_is_drawn() {
    let pattern = |attributes: &str| {
      format!(
        r#"<pattern id="p" {attributes}><rect y="10" width="9" height="5"/></pattern>
           <rect width="100" height="100" fill="url(#p)"/>"#
      )
    };
    let user_space = r#"patternUnits="userSpaceOnUse" width="9999" height="9999""#;
    // 5 rows and 2 more on each side for smooth edges.
    assert_eq!(needed_pixels(&pattern(user_space)), 9999 * 9);
    // This is 40 times as large as the shape.
    assert_eq!(
      needed_pixels(&pattern(r#"width="40" height="40""#)),
      4000 * 9
    );
    // No system can provide the whole image.
    let huge = r#"patternUnits="userSpaceOnUse" width="1e8" height="1e9""#;
    assert_eq!(check_svg(&pattern(huge)), Err(TOO_MUCH.to_owned()));
    // More rows than an `i32` can count.
    let high = r#"patternUnits="userSpaceOnUse" width="1e8" height="4e9""#;
    assert_eq!(check_svg(&pattern(high)), Err(TOO_MUCH.to_owned()));
    let empty = r#"patternUnits="userSpaceOnUse" width="1e-9" height="9""#;
    assert_eq!(check_svg(&pattern(empty)), Ok(()));
    let line =
      pattern(user_space).replace(r#"<rect width="100" height="100""#, r#"<path d="M0 9H90""#);
    assert_eq!(needed_pixels(&line), 0);
  }

  #[test]
  fn counts_embedded_images() {
    let png = |width: u32, height: u32| {
      let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
      png.extend([width.to_be_bytes(), height.to_be_bytes()].concat());
      png.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
      let hex: String = png.iter().map(|byte| format!("%{byte:02x}")).collect();
      format!(r#"<image width="9" height="9" href="data:image/png,{hex}"/>"#)
    };
    assert_eq!(needed_pixels(&png(3000, 2000)), 3000 * 2000);
    assert_eq!(check_svg(&png(100_000, 100_000)), Err(TOO_MUCH.to_owned()));
    let hidden = format!(r#"<g visibility="hidden">{}</g>"#, png(3000, 2000));
    assert_eq!(needed_pixels(&hidden), 0);
  }

  /// The filter covers 5 times the width and height of the image it is drawn into.
  const HUGE_FILTER: &str = r#"
    <filter id="f" x="-99" y="-99" width="199" height="199"><feOffset/></filter>"#;

  #[test]
  fn counts_filters_in_an_embedded_svg() {
    let svg = |content: &str| {
      let hex: String = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">{content}</svg>"#
      )
      .bytes()
      .map(|byte| format!("%{byte:02x}"))
      .collect();
      format!(r#"<image width="100" height="100" href="data:image/svg+xml,{hex}"/>"#)
    };
    let filtered = |content: &str| format!(r#"{HUGE_FILTER}<g filter="url(#f)">{content}</g>"#);
    let one = needed_pixels(&filtered(RECT));
    assert!(one >= 500 * 500, "{one}");
    // The embedded SVG is drawn into an image as large as the filter, and has a larger one itself.
    let two = needed_pixels(&filtered(&svg(&filtered(RECT))));
    assert!(two >= 2500 * 2500, "{two}");
  }

  #[test]
  fn counts_groups_in_a_filter_wherever_they_are() {
    let content = r#"<g opacity=".9">"#.repeat(20)
      + r#"<rect x="1800" y="-200" width="500" height="500"/>"#
      + &"</g>".repeat(20);
    let filter = |x: i32| {
      format!(
        r##"<filter id="f" filterUnits="userSpaceOnUse" x="-200" y="-200" width="500" height="500">
              <feImage href="#c" x="{x}" y="0" width="2900" height="500"/>
            </filter>
            <defs><g id="c">{content}</g></defs><g filter="url(#f)">{RECT}</g>"##
      )
    };
    for x in [0, -2000] {
      let pixels = needed_pixels(&filter(x));
      assert!(pixels >= 20 * 500 * 500, "{x}: {pixels}");
    }
  }
}
