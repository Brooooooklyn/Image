//! The distinct-color histogram, its importance weights, and the row-wise source activity
//! both the weights and the dither read.

use super::{
  ALPHA_WEIGHT, IMPORTANCE_FULL, IMPORTANCE_MID_ACT, PAR_MIN_PIXELS, packed, shard_count,
  shard_reduce,
};
use crate::quantize_simd::multiversion;
use rgb::RGBA8;

/// `packed` color of a source pixel after canonicalization (`super::canonical_key`): the
/// matte RGB of a fully transparent pixel is dropped, everything else is posterized. `0` iff
/// the pixel is fully transparent.
#[inline(always)]
fn canonical_packed(p: RGBA8, mask: u32) -> u32 {
  let key = packed(p);
  if p.a == 0 { 0 } else { key & mask }
}

/// Mask that posterizes the color channels of a packed color by `bits`.
fn posterize_mask(bits: u8) -> u32 {
  let channel = 0xffu32 >> bits << bits;
  channel << 24 | channel << 16 | channel << 8 | 0xff
}

/// Walks an image row by row, yielding each row's canonical packed colors together with its
/// source activity: per pixel, the largest `dist2` to its 4-neighborhood.
///
/// Every neighbor distance is shared by two pixels, so a row costs two distances per pixel
/// instead of four. Equal to `super::source_activity` for every visible pixel; the value at a
/// transparent pixel is meaningless (no caller reads it).
pub(super) struct ActivityRows<'a> {
  px: &'a [RGBA8],
  width: usize,
  height: usize,
  mask: u32,
  /// The row [`Self::advance`] processes next.
  y: usize,
  current: Vec<u32>,
  below: Vec<u32>,
  /// `dist2` between each pixel of the current row and the one above it.
  above_dist: Vec<i32>,
  below_dist: Vec<i32>,
  /// `[x]` is `dist2` between pixels `x - 1` and `x`; both ends are 0.
  side_dist: Vec<i32>,
  activity: Vec<i32>,
}

impl<'a> ActivityRows<'a> {
  /// Starts at row `y`. `px` must hold exactly `width * height` pixels.
  pub(super) fn new(px: &'a [RGBA8], width: usize, height: usize, bits: u8, y: usize) -> Self {
    debug_assert_eq!(px.len(), width * height);
    let mut rows = ActivityRows {
      px,
      width,
      height,
      mask: posterize_mask(bits),
      y,
      current: vec![0; width],
      below: vec![0; width],
      above_dist: vec![0; width],
      below_dist: vec![0; width],
      side_dist: vec![0; width + 1],
      activity: vec![0; width],
    };
    if y < height {
      canonicalize_row(&px[y * width..][..width], rows.mask, &mut rows.below);
      if y > 0 {
        canonicalize_row(
          &px[(y - 1) * width..][..width],
          rows.mask,
          &mut rows.current,
        );
        row_distances(&rows.current, &rows.below, &mut rows.below_dist);
      }
    }
    rows
  }

  /// Processes the next row and returns `(canonical colors, activity)`. Must not be called
  /// more than `height - y` times.
  pub(super) fn advance(&mut self) -> (&[u32], &[i32]) {
    std::mem::swap(&mut self.current, &mut self.below);
    std::mem::swap(&mut self.above_dist, &mut self.below_dist);
    self.y += 1;
    if self.y < self.height {
      let next = &self.px[self.y * self.width..][..self.width];
      canonicalize_row(next, self.mask, &mut self.below);
      row_distances(&self.current, &self.below, &mut self.below_dist);
    } else {
      self.below_dist.fill(0);
    }
    if let [_, inner @ .., _] = &mut self.side_dist[..] {
      row_distances(&self.current[..self.width - 1], &self.current[1..], inner);
    }
    max_of_neighbors(
      &self.above_dist,
      &self.below_dist,
      &self.side_dist,
      &mut self.activity,
    );
    (&self.current, &self.activity)
  }
}

#[inline(always)]
fn canonicalize_row_impl(px: &[RGBA8], mask: u32, out: &mut [u32]) {
  for (o, &p) in out.iter_mut().zip(px) {
    *o = canonical_packed(p, mask);
  }
}

/// `super::dist2` over two rows of packed colors.
#[inline(always)]
fn row_distances_impl(p: &[u32], q: &[u32], out: &mut [i32]) {
  let channel = |v: u32, shift: u32| (v >> shift & 0xff) as i32;
  let color = |p: u32, q: u32| {
    let dr = channel(p, 24) - channel(q, 24);
    let dg = channel(p, 16) - channel(q, 16);
    let db = channel(p, 8) - channel(q, 8);
    dr * dr + dg * dg + db * db
  };
  let opaque = |row: &[u32]| row.iter().fold(0xff, |and, &v| and & v) == 0xff;
  if opaque(p) && opaque(q) {
    // Both alphas 255: the visibility weight is 510/510 and the alpha term 0.
    for ((o, &p), &q) in out.iter_mut().zip(p).zip(q) {
      *o = color(p, q);
    }
  } else {
    for ((o, &p), &q) in out.iter_mut().zip(p).zip(q) {
      let (pa, qa) = (channel(p, 0), channel(q, 0));
      // `<= 3·255²·510 < 2^27`, so `i32` holds what `dist2` computes in `i64`.
      let weighted = (color(p, q) * (pa + qa)) as u32 / 510;
      *o = weighted as i32 + (pa - qa) * (pa - qa) * ALPHA_WEIGHT as i32;
    }
  }
}

#[inline(always)]
fn max_of_neighbors_impl(above: &[i32], below: &[i32], side: &[i32], out: &mut [i32]) {
  let n = out.len();
  let (above, below) = (&above[..n], &below[..n]);
  let (left, right) = (&side[..n], &side[1..][..n]);
  for x in 0..n {
    out[x] = above[x].max(below[x]).max(left[x].max(right[x]));
  }
}

/// [`super::importance_weight`] of a whole row.
///
/// `(W·M + (W/8)·act) / (M + act) = W/8 + (W - W/8)·M / (M + act)`, and flooring commutes
/// with the integer `W/8`. The remaining quotient has an integer numerator below 2^19, so a
/// non-integer quotient is at least a relative 2^-19 away from the next integer and the
/// correctly rounded `f32` division truncates to the exact floor.
#[inline(always)]
fn importance_weights_impl(activity: &[i32], out: &mut [u32]) {
  const FLOOR: i64 = IMPORTANCE_FULL / 8;
  const NUMERATOR: f32 = ((IMPORTANCE_FULL - FLOOR) * IMPORTANCE_MID_ACT) as f32;
  for (o, &act) in out.iter_mut().zip(activity) {
    let quotient = NUMERATOR / (IMPORTANCE_MID_ACT as i32 + act) as f32;
    *o = (FLOOR as i32 + quotient as i32) as u32;
  }
}

multiversion! {
  fn canonicalize_row(px: &[RGBA8], mask: u32, out: &mut [u32]) = canonicalize_row_impl;
}
multiversion! {
  fn row_distances(p: &[u32], q: &[u32], out: &mut [i32]) = row_distances_impl;
}
multiversion! {
  fn max_of_neighbors(above: &[i32], below: &[i32], side: &[i32], out: &mut [i32])
    = max_of_neighbors_impl;
}
multiversion! {
  fn importance_weights(activity: &[i32], out: &mut [u32]) = importance_weights_impl;
}

/// One visible color: `key:32 | count:44 | weight:52`, zero when empty (a visible color has
/// `a > 0`, so its key is never zero). One 16-byte word keeps a probe and its update on a
/// single cache line, and the fields hold any image below 2^44 pixels (the weight of a pixel
/// is at most 2^8).
#[derive(Clone, Copy, Default)]
struct Slot(u128);

impl Slot {
  const COUNT_ONE: u128 = 1 << 52;
  const COUNT_MASK: u128 = (1 << 44) - 1;

  fn new(key: u32) -> Self {
    Slot((key as u128) << 96)
  }
  #[inline(always)]
  fn key(self) -> u32 {
    (self.0 >> 96) as u32
  }
  fn count(self) -> u64 {
    (self.0 >> 52 & Self::COUNT_MASK) as u64
  }
  fn weight(self) -> u64 {
    (self.0 & (Self::COUNT_ONE - 1)) as u64
  }
}

/// Population and importance weight of every distinct canonical color: an open-addressing
/// table with linear probing over [`packed`] keys. The table order never reaches the output;
/// [`Histogram::into_sorted`] is the only way to enumerate it.
pub(super) struct Histogram {
  /// Power-of-two length, at most 5/8 full.
  slots: Vec<Slot>,
  /// Distinct visible colors.
  visible: usize,
  /// Fully transparent pixels.
  transparent: u64,
}

/// A distinct visible color of a [`Histogram`].
pub(super) struct Color {
  pub(super) key: u32,
  pub(super) count: u64,
  /// `Σ importance_weight` over the color's pixels.
  pub(super) weight: u64,
}

impl Histogram {
  fn with_capacity_bits(bits: u32) -> Self {
    Histogram {
      slots: vec![Slot::default(); 1 << bits],
      visible: 0,
      transparent: 0,
    }
  }

  /// Counts every pixel's canonical color. When the image has more than `max_colors`
  /// distinct colors the importance weights are accumulated too; otherwise nothing reads
  /// them (the colors themselves become the palette) and they are left at zero.
  ///
  /// Sharded over rows: counts and weights merge by integer addition, so the content is
  /// identical for any shard count.
  pub(super) fn build(
    px: &[RGBA8],
    width: usize,
    height: usize,
    bits: u8,
    max_colors: usize,
  ) -> Self {
    if px.is_empty() {
      return Self::with_capacity_bits(1);
    }
    // The activity needs a real grid. Any other shape is a caller bug: treat it as a single
    // row rather than read out of bounds.
    let (width, height) = if px.len() == width * height {
      (width, height)
    } else {
      debug_assert!(false, "px.len() must equal width*height");
      (px.len(), 1)
    };
    let shards = shard_count(px.len(), PAR_MIN_PIXELS).min(height);
    let partials = shard_reduce(height, shards, |start, end| {
      let mut hist = Self::with_capacity_bits(12);
      let unweighted = hist.add_rows(px, width, height, bits, max_colors, start..end);
      (hist, unweighted)
    });
    let mut unweighted = Vec::new();
    let mut merged: Option<Self> = None;
    for (part, rows) in partials {
      unweighted.push(rows);
      match &mut merged {
        None => merged = Some(part),
        Some(hist) => hist.merge(&part),
      }
    }
    let mut hist = merged.expect("at least one shard");
    if hist.distinct() > max_colors {
      for rows in unweighted {
        hist.add_weights(px, width, height, bits, rows);
      }
    }
    hist
  }

  /// Number of distinct canonical colors, the transparent one included.
  pub(super) fn distinct(&self) -> usize {
    self.visible + usize::from(self.has_transparent())
  }

  pub(super) fn has_transparent(&self) -> bool {
    self.transparent > 0
  }

  /// Counts the pixels of `rows`. Weights are only accumulated once more than `max_colors`
  /// colors were seen; returns the leading rows that were counted without them.
  fn add_rows(
    &mut self,
    px: &[RGBA8],
    width: usize,
    height: usize,
    bits: u8,
    max_colors: usize,
    rows: std::ops::Range<usize>,
  ) -> std::ops::Range<usize> {
    let mask = posterize_mask(bits);
    let mut keys = vec![0; width];
    let mut y = rows.start;
    while y < rows.end && self.distinct() <= max_colors {
      canonicalize_row(&px[y * width..][..width], mask, &mut keys);
      self.count(&keys, None);
      y += 1;
    }
    let unweighted = rows.start..y;
    if y < rows.end {
      let mut source = ActivityRows::new(px, width, height, bits, y);
      let mut weights = vec![0; width];
      for _ in y..rows.end {
        let (keys, activity) = source.advance();
        importance_weights(activity, &mut weights);
        self.count(keys, Some(&weights));
      }
    }
    unweighted
  }

  /// Adds the importance weights of rows whose pixels were already counted.
  fn add_weights(
    &mut self,
    px: &[RGBA8],
    width: usize,
    height: usize,
    bits: u8,
    rows: std::ops::Range<usize>,
  ) {
    let mut source = ActivityRows::new(px, width, height, bits, rows.start);
    let mut weights = vec![0; width];
    for _ in rows {
      let (keys, activity) = source.advance();
      importance_weights(activity, &mut weights);
      for (&key, &w) in keys.iter().zip(&weights) {
        if key != 0 {
          let slot = self.find(key).unwrap_or_else(|vacant| vacant);
          self.slots[slot].0 += w as u128;
        }
      }
    }
  }

  /// Slot of `key`, or the vacant slot where it belongs.
  #[inline(always)]
  fn find(&self, key: u32) -> Result<usize, usize> {
    let slots = &self.slots[..];
    let mask = slots.len() - 1;
    // Fibonacci hashing: the high half of the product depends on every key bit.
    let hash = (key as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32;
    let mut i = hash as usize & mask;
    loop {
      let found = slots[i].key();
      if found == key {
        return Ok(i);
      }
      if found == 0 {
        return Err(i);
      }
      i = (i + 1) & mask;
    }
  }

  /// Slot of `key`, inserted if missing.
  #[inline(always)]
  fn find_or_insert(&mut self, key: u32) -> usize {
    match self.find(key) {
      Ok(slot) => slot,
      Err(vacant) => self.insert(key, vacant),
    }
  }

  #[inline(never)]
  fn insert(&mut self, key: u32, mut vacant: usize) -> usize {
    if (self.visible + 1) * 8 > self.slots.len() * 5 {
      // Quadruple while small, then double: past the cache sizes an oversized table costs
      // more than another rehash.
      let factor = if self.slots.len() < 1 << 16 { 4 } else { 2 };
      let grown = vec![Slot::default(); self.slots.len() * factor];
      let old = std::mem::replace(&mut self.slots, grown);
      for slot in old.into_iter().filter(|s| s.key() != 0) {
        let to = self.find(slot.key()).unwrap_or_else(|vacant| vacant);
        self.slots[to] = slot;
      }
      vacant = self.find(key).unwrap_or_else(|vacant| vacant);
    }
    self.slots[vacant] = Slot::new(key);
    self.visible += 1;
    vacant
  }

  fn count(&mut self, keys: &[u32], weights: Option<&[u32]>) {
    let mut last = 0;
    let mut slot = 0;
    let mut add = |hist: &mut Self, key: u32, w: u32| {
      if key != last {
        if key == 0 {
          hist.transparent += 1;
          return;
        }
        slot = hist.find_or_insert(key);
        last = key;
      } else if key == 0 {
        hist.transparent += 1;
        return;
      }
      hist.slots[slot].0 += Slot::COUNT_ONE | w as u128;
    };
    match weights {
      Some(weights) => {
        for (&key, &w) in keys.iter().zip(weights) {
          add(self, key, w);
        }
      }
      None => {
        for &key in keys {
          add(self, key, 0);
        }
      }
    }
  }

  fn merge(&mut self, other: &Self) {
    self.transparent += other.transparent;
    for slot in other.slots.iter().filter(|s| s.key() != 0) {
      let to = self.find_or_insert(slot.key());
      self.slots[to].0 += slot.0 & (u128::MAX >> 32);
    }
  }

  /// The distinct visible colors in ascending packed order, and the table that maps a pixel
  /// back to its color's position in that order.
  pub(super) fn into_sorted(self) -> (Vec<Color>, ColorLookup) {
    let mut order: Vec<u64> = Vec::with_capacity(self.visible);
    for (i, slot) in self.slots.iter().enumerate() {
      if slot.key() != 0 {
        order.push((slot.key() as u64) << 32 | i as u64);
      }
    }
    radix_sort_by_high_word(&mut order, 32);
    let mut table = self;
    let colors = order
      .iter()
      .enumerate()
      .map(|(position, &packed)| {
        let slot = &mut table.slots[packed as u32 as usize];
        let color = Color {
          key: slot.key(),
          count: slot.count(),
          weight: slot.weight(),
        };
        // From here on the slot answers lookups: key -> position.
        *slot = Slot((color.key as u128) << 96 | position as u128);
        color
      })
      .collect();
    (colors, ColorLookup { table })
  }
}

/// Maps the canonical colors of the image a [`Histogram`] was built from to their position in
/// its sorted color list.
pub(super) struct ColorLookup {
  table: Histogram,
}

impl ColorLookup {
  /// Maps every pixel through `index[position of its color]`; fully transparent pixels get
  /// `transparent`.
  pub(super) fn map_pixels(
    &self,
    px: &[RGBA8],
    bits: u8,
    index: &[u8],
    transparent: u8,
    out: &mut [u8],
  ) {
    let mask = posterize_mask(bits);
    let mut last = 0;
    let mut last_index = transparent;
    for (o, &p) in out.iter_mut().zip(px) {
      let key = canonical_packed(p, mask);
      if key != last {
        last = key;
        last_index = if key == 0 {
          transparent
        } else {
          let slot = self.table.find(key).unwrap_or_else(|vacant| vacant);
          index[self.table.slots[slot].0 as u32 as usize]
        };
      }
      *o = last_index;
    }
  }
}

/// Sorts `key << 32 | payload` words by their high half, of which only the low `key_bits` may
/// be set. Stable, so equal keys keep their order.
pub(super) fn radix_sort_by_high_word(words: &mut Vec<u64>, key_bits: u32) {
  if words.len() < 1 << 9 {
    words.sort_by_key(|w| w >> 32);
    return;
  }
  const MAX_DIGIT: u32 = 11;
  let passes = key_bits.div_ceil(MAX_DIGIT);
  let digit = key_bits.div_ceil(passes);
  let mask = (1usize << digit) - 1;
  let mut scratch = vec![0u64; words.len()];
  for pass in 0..passes {
    let shift = 32 + pass * digit;
    let mut offsets = [0u32; 1 << MAX_DIGIT];
    for &w in words.iter() {
      offsets[(w >> shift) as usize & mask] += 1;
    }
    let mut sum = 0;
    for o in offsets.iter_mut() {
      sum += std::mem::replace(o, sum);
    }
    for &w in words.iter() {
      let o = &mut offsets[(w >> shift) as usize & mask];
      scratch[*o as usize] = w;
      *o += 1;
    }
    std::mem::swap(words, &mut scratch);
  }
}
