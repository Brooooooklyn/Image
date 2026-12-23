//! Floating-point screen for the Wu split search of [`super::median_cut`].
//!
//! The split rule is exact: `super::MCBox::compute_best_split` scores every cut position of
//! every axis as an `i128` rational and keeps the first maximum. Nearly all of those
//! positions are nowhere near the maximum, so [`SplitSearch::best_split`] first scores them
//! in `f64` (autovectorized, no 256-bit compares), then runs the exact comparison on the few
//! positions whose float score lies within a proven error bound of the best one. The winner
//! is therefore the SAME `(axis, position)` the exhaustive integer search returns, on every
//! platform: floats only decide which positions cannot win.

use super::{
  ALPHA_WEIGHT, BestSplit, ColorCount, MCBox, Moments, cmp_ratio, packed, split_reduction,
};
use crate::quantize_simd::multiversion;
use rgb::RGBA8;

/// Total box weight up to which the screen is used. Far above the population cap the
/// quantizer applies; it keeps every prefix moment (`<= 255 · weight`) an exact `f64` integer
/// and the exact comparison inside `i128`.
const MAX_WEIGHT: u64 = 1 << 32;

/// Positions scored per chunk; only chunks whose maximum is close to the best are revisited.
const CHUNK: usize = 64;

/// One histogram entry as the split search reads it.
#[derive(Clone, Copy)]
#[repr(C)]
pub(super) struct CutRow {
  /// [`packed`] color. Rows of a box stay sorted by it.
  pub(super) key: u32,
  /// `[r·a/255, g·a/255, b·a/255, a]`: the channel values [`Moments::add`] weighs.
  feature: [u8; 4],
  /// Entry count.
  weight: f64,
}

impl CutRow {
  pub(super) fn new(e: &ColorCount) -> Self {
    let a = e.color.a as u32;
    let premultiply = |c: u8| (c as u32 * a / 255) as u8;
    CutRow {
      key: packed(e.color),
      feature: [
        premultiply(e.color.r),
        premultiply(e.color.g),
        premultiply(e.color.b),
        e.color.a,
      ],
      weight: e.count as f64,
    }
  }

  pub(super) fn entry(&self) -> ColorCount {
    let [r, g, b, a] = self.key.to_be_bytes();
    ColorCount {
      color: RGBA8 { r, g, b, a },
      count: self.weight as u64,
    }
  }

  /// Sort key of packed color `key` along `axis`: the channel value, then the color.
  #[inline(always)]
  pub(super) fn axis_key(key: u32, axis: usize) -> u64 {
    (channel(key, axis) as u64) << 32 | key as u64
  }
}

/// Channel `axis` (r, g, b, a) of a packed color.
#[inline(always)]
fn channel(key: u32, axis: usize) -> usize {
  (key >> (24 - 8 * axis)) as usize & 0xff
}

/// Prefix moments of a run of rows: `Σ w·feature` and `Σ w`. Exact integers.
#[derive(Clone, Copy, Default)]
struct Prefix {
  s: [f64; 4],
  n: f64,
}

impl Prefix {
  #[inline(always)]
  fn add(&mut self, row: &CutRow) {
    for c in 0..4 {
      self.s[c] += row.feature[c] as f64 * row.weight;
    }
    self.n += row.weight;
  }

  fn moments(&self) -> Moments {
    Moments {
      n: self.n as i128,
      s: self.s.map(|v| v as i128),
    }
  }
}

/// A run of [`CHUNK`] consecutive cut positions of one axis.
struct Chunk {
  axis: usize,
  /// Index of the chunk's first row; it scores the cuts right after each of its rows.
  start: usize,
  /// Moments of all rows before `start`.
  before: Prefix,
  /// Largest float score in the chunk.
  max: f64,
}

/// Box-wide constants of the float score.
#[derive(Clone, Copy)]
struct Center {
  mean: [f64; 4],
  n: f64,
}

/// Reusable buffers of the split search.
#[derive(Default)]
pub(super) struct SplitSearch {
  /// The box's rows in `(channel, packed)` order for axes 1..=3.
  sorted: [Vec<CutRow>; 3],
  chunks: Vec<Chunk>,
}

impl SplitSearch {
  /// The best Wu split of a box given its rows in packed order: identical to
  /// `MCBox::compute_best_split`, `None` included.
  pub(super) fn best_split(&mut self, rows: &[CutRow]) -> Option<BestSplit> {
    if rows.len() < 2 {
      return None;
    }
    match self.screened(rows) {
      Ok(split) => split,
      Err(Unscreenable) => {
        let entries: Vec<ColorCount> = rows.iter().map(CutRow::entry).collect();
        MCBox::compute_best_split(&entries).map(|(split, _)| split)
      }
    }
  }

  fn screened(&mut self, rows: &[CutRow]) -> Result<Option<BestSplit>, Unscreenable> {
    let (total, varying) = summarize(rows);
    if total.n > MAX_WEIGHT as f64 {
      return Err(Unscreenable);
    }
    let center = Center {
      mean: total.s.map(|s| s / total.n),
      n: total.n,
    };

    self.chunks.clear();
    for axis in 0..4 {
      // An axis is worth scoring only if its row order differs from the packed order axis 0
      // already covers. It does not when the channel is constant, nor when every more
      // significant channel is: the cuts are then the same sets, so they can only tie, and
      // ties go to the lower axis.
      if axis > 0 && (channel(varying, axis) == 0 || varying >> (32 - 8 * axis) == 0) {
        continue;
      }
      let ordered = if axis == 0 {
        rows
      } else {
        let sorted = &mut self.sorted[axis - 1];
        sort_by_channel(rows, axis, sorted);
        sorted
      };
      // The last row has no cut after it.
      let cuts = &ordered[..rows.len() - 1];
      if channel(varying, 3) == 0 {
        score_axis_flat_alpha(cuts, axis, &center, &mut self.chunks);
      } else {
        score_axis(cuts, axis, &center, &mut self.chunks);
      }
    }
    let max = self.chunks.iter().fold(0.0f64, |m, c| m.max(c.max));

    // Error bound. With `x = S_L - n_L·mean` a score is `|x|² / (n_L·n_R)`. The moments are
    // exact, so each component of `x` is off by a few roundings of values `<= 255·N`:
    // `e = 2^-50·255·N` is generous. `|x|²` then has relative error `<= 8·e/|x|` (alpha
    // weight included), and any cut scoring `max` has `|x|² = max·n_L·n_R >= max·(N-1)`.
    let e = total.n * 255.0 * f64::EPSILON * 4.0;
    let tolerance = 8.0 * e / (max * (total.n - 1.0)).sqrt() + 64.0 * f64::EPSILON;
    // All features equal (`max == 0`) makes it infinite or NaN.
    if tolerance.is_nan() || tolerance >= 1e-3 {
      return Err(Unscreenable);
    }
    let threshold = max * (1.0 - 4.0 * tolerance);

    // Exact comparison of the survivors in (axis, position) order; strictly greater keeps
    // the first maximum, i.e. the lower axis, then the lower position.
    let parent = total.moments();
    let mut best: Option<BestSplit> = None;
    for chunk in self.chunks.iter().filter(|c| c.max >= threshold) {
      let ordered = match chunk.axis {
        0 => rows,
        axis => &self.sorted[axis - 1],
      };
      let end = (chunk.start + CHUNK).min(rows.len() - 1);
      let mut left = chunk.before;
      for (i, row) in ordered[chunk.start..end].iter().enumerate() {
        left.add(row);
        if score(&left, &center) < threshold {
          continue;
        }
        let l = left.moments();
        let r = parent.sub(&l);
        // merit = A_L/N_L + A_R/N_R = (A_L*N_R + A_R*N_L) / (N_L*N_R)
        let num = l.term_num() * r.n + r.term_num() * l.n;
        let den = l.n * r.n;
        if best.is_none_or(|b| cmp_ratio(num, den, b.red_num, b.red_den).is_gt()) {
          let pos = chunk.start + i + 1;
          best = Some(BestSplit {
            axis: chunk.axis,
            pos,
            pivot: ordered[pos].key,
            // The merit for now; turned into the reduction below.
            red_num: num,
            red_den: den,
          });
        }
      }
    }
    let merit = best.ok_or(Unscreenable)?;
    Ok(
      split_reduction(merit.red_num, merit.red_den, parent.term_num(), parent.n).map(
        |(red_num, red_den)| BestSplit {
          red_num,
          red_den,
          ..merit
        },
      ),
    )
  }
}

/// The float score cannot rank this box's cuts; use the exact search.
struct Unscreenable;

/// Moments of a whole box, and a packed color whose channel bytes are non-zero exactly where
/// the box's rows differ.
fn summarize(rows: &[CutRow]) -> (Prefix, u32) {
  let mut total = Prefix::default();
  let (mut and, mut or) = (u32::MAX, 0u32);
  for row in rows {
    total.add(row);
    and &= row.key;
    or |= row.key;
  }
  (total, and ^ or)
}

/// Stable counting sort of packed-ordered rows by one channel, i.e. `(channel, packed)` order.
fn sort_by_channel(rows: &[CutRow], axis: usize, out: &mut Vec<CutRow>) {
  let mut offsets = [0u32; 256];
  for row in rows {
    offsets[channel(row.key, axis)] += 1;
  }
  let mut sum = 0;
  for o in offsets.iter_mut() {
    sum += std::mem::replace(o, sum);
  }
  // Only the length matters: every slot is overwritten below.
  if out.len() < rows.len() {
    out.resize(rows.len(), rows[0]);
  }
  for row in rows {
    let o = &mut offsets[channel(row.key, axis)];
    out[*o as usize] = *row;
    *o += 1;
  }
}

/// Float score of the cut after `left`: the SSE reduction divided by the box weight.
#[inline(always)]
fn score(left: &Prefix, center: &Center) -> f64 {
  let mut sum = 0.0;
  for c in 0..4 {
    let x = left.s[c] - left.n * center.mean[c];
    let weight = if c == 3 { ALPHA_WEIGHT as f64 } else { 1.0 };
    sum += weight * (x * x);
  }
  sum / (left.n * (center.n - left.n))
}

/// Largest value of a score chunk. NaN lanes (the padding of a short chunk scores `0/0`)
/// never compare greater, so they are ignored.
#[inline(always)]
fn lane_max(max: [f64; 4]) -> f64 {
  max.into_iter().fold(0.0, |m, v| if v > m { v } else { m })
}

#[inline(always)]
fn score_axis_impl(rows: &[CutRow], axis: usize, center: &Center, chunks: &mut Vec<Chunk>) {
  let mut left = Prefix::default();
  for (i, chunk) in rows.chunks(CHUNK).enumerate() {
    let before = left;
    let mut prefix = [Prefix::default(); CHUNK];
    for (p, row) in prefix.iter_mut().zip(chunk) {
      left.add(row);
      *p = left;
    }
    let mut max = [0.0f64; 4];
    for group in prefix.as_chunks::<4>().0 {
      for lane in 0..4 {
        let s = score(&group[lane], center);
        max[lane] = if s > max[lane] { s } else { max[lane] };
      }
    }
    chunks.push(Chunk {
      axis,
      start: i * CHUNK,
      before,
      max: lane_max(max),
    });
  }
}

/// [`score_axis_impl`] for a box whose rows all share one alpha: its alpha term is zero and
/// the weight is `Σ w·a / a`, so four sums per position are enough.
#[inline(always)]
fn score_axis_flat_alpha_impl(
  rows: &[CutRow],
  axis: usize,
  center: &Center,
  chunks: &mut Vec<Chunk>,
) {
  let inv_alpha = 1.0 / rows[0].feature[3] as f64;
  let mean = center.mean;
  let mut sum = [0.0f64; 4];
  for (i, chunk) in rows.chunks(CHUNK).enumerate() {
    let before = Prefix {
      s: sum,
      n: (sum[3] * inv_alpha).round(),
    };
    let mut prefix = [[0.0f64; 4]; CHUNK];
    for (p, row) in prefix.iter_mut().zip(chunk) {
      for (sum, &feature) in sum.iter_mut().zip(&row.feature) {
        *sum += feature as f64 * row.weight;
      }
      *p = sum;
    }
    let mut max = [0.0f64; 4];
    for group in prefix.as_chunks::<4>().0 {
      let mut s = [0.0f64; 4];
      for lane in 0..4 {
        let [r, g, b, a] = group[lane];
        let n = a * inv_alpha;
        let x = r - n * mean[0];
        let y = g - n * mean[1];
        let z = b - n * mean[2];
        s[lane] = (x * x + y * y + z * z) / (n * (center.n - n));
      }
      for lane in 0..4 {
        max[lane] = if s[lane] > max[lane] {
          s[lane]
        } else {
          max[lane]
        };
      }
    }
    chunks.push(Chunk {
      axis,
      start: i * CHUNK,
      before,
      max: lane_max(max),
    });
  }
}

multiversion! {
  /// Scores every cut after a row of `rows` and appends one [`Chunk`] per [`CHUNK`] rows.
  fn score_axis(rows: &[CutRow], axis: usize, center: &Center, chunks: &mut Vec<Chunk>)
    = score_axis_impl;
}

multiversion! {
  /// [`score_axis`] specialised for a constant alpha.
  fn score_axis_flat_alpha(
    rows: &[CutRow], axis: usize, center: &Center, chunks: &mut Vec<Chunk>
  ) = score_axis_flat_alpha_impl;
}

#[cfg(test)]
mod tests {
  use super::super::Lcg;
  use super::*;
  use crate::quantize_simd::test_override::for_each_level;

  /// The screened search must return the exhaustive integer search's split — cut, axis and
  /// exact merit — on boxes built to tie or nearly tie: few distinct channel values, symmetric
  /// colors, equal weights, constant channels, and heavy weights next to light ones.
  #[test]
  fn screened_split_matches_exact_search() {
    let mut lcg = Lcg(0x5EED);
    let mut below = move |n: u64| (lcg.next_u64() >> 16) % n;
    let mut searched = 0;
    for case in 0..1200 {
      let len = [2, 3, 5, 17, 64, 65, 66, 130, 400][case % 9];
      // Channel values come from a grid of `levels` steps; one level makes a channel constant.
      let levels: [u64; 4] = std::array::from_fn(|_| [1, 2, 4, 32, 256][below(5) as usize]);
      let weights = [1, 2, 1000, 1 << 24][below(4) as usize];
      let opaque = below(2) == 0;
      let mut entries: Vec<ColorCount> = (0..len)
        .map(|_| {
          let [r, g, b, a] = levels.map(|n| (below(n) * 255 / n.max(2)) as u8);
          ColorCount {
            color: RGBA8::new(r, g, b, if opaque { 255 } else { a.max(1) }),
            count: 1 + below(weights),
          }
        })
        .collect();
      entries.sort_by_key(|e| packed(e.color));
      entries.dedup_by_key(|e| packed(e.color));
      let rows: Vec<CutRow> = entries.iter().map(CutRow::new).collect();
      let expected = MCBox::compute_best_split(&entries).map(|(split, _)| split);
      searched += usize::from(expected.is_some());
      for_each_level(|level| {
        let got = SplitSearch::default().best_split(&rows);
        let key = |s: BestSplit| (s.axis, s.pos, s.pivot, s.red_num, s.red_den);
        assert_eq!(got.map(key), expected.map(key), "case {case} {level:?}");
      });
    }
    assert!(searched > 600, "most boxes must be splittable: {searched}");
  }

  /// Boxes the float screen cannot bound get the exact search's answer.
  #[test]
  fn unscreenable_boxes_fall_back_to_exact_search() {
    let check = |entries: &[ColorCount]| {
      let rows: Vec<CutRow> = entries.iter().map(CutRow::new).collect();
      let mut search = SplitSearch::default();
      assert!(search.screened(&rows).is_err(), "must not be screened");
      let key = |s: BestSplit| (s.axis, s.pos, s.pivot, s.red_num, s.red_den);
      let expected = MCBox::compute_best_split(entries).map(|(split, _)| key(split));
      assert_eq!(search.best_split(&rows).map(key), expected);
    };
    // Colors that differ only below the resolution of their premultiplied channels: every
    // cut scores exactly 0, so none is worth making.
    let entries = |alpha: u8, count: u64| -> Vec<ColorCount> {
      (0..40)
        .map(|i| ColorCount {
          color: RGBA8::new(i * 5, i, i / 3, alpha),
          count: count + i as u64,
        })
        .collect()
    };
    check(&entries(1, 10));
    // Too heavy for the error bound (and for the exact search, which then declines to split).
    check(&entries(255, MAX_WEIGHT / 32));
  }
}
