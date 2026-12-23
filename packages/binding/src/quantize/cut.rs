//! Fast, exact version of the Wu split search of [`super::median_cut`].
//!
//! The split rule is exact: `super::MCBox::compute_best_split` sorts a box along every axis,
//! scores every cut position as an `i128` rational and keeps the first maximum. Nearly all of
//! those positions are nowhere near the maximum, and [`SplitSearch::best_split`] proves that
//! for most of them without looking at them:
//!
//! 1. The moments of every channel value ([`Bins`]) are enough to score, in `f64`, the cuts
//!    BETWEEN two values of a channel. Summing them takes one pass over the rows, and only
//!    for the smaller half of every cut: the other half has the rest of the parent's.
//! 2. The cuts inside a bin (rows that share the channel value, ordered by color) are bounded
//!    from above using the variance within the bin; see [`interior_bound`]. Only bins whose
//!    bound reaches the best score so far have their rows visited.
//! 3. The few cuts that score within a proven rounding-error bound of the best are compared
//!    exactly.
//!
//! The winner is therefore the SAME cut the exhaustive integer search returns, on every
//! platform: floats only decide which cuts cannot win.

use super::{
  ALPHA_WEIGHT, BestSplit, ColorCount, MCBox, Moments, cmp_ratio, packed, split_reduction,
};
use crate::quantize_simd::multiversion;
use rgb::RGBA8;
use std::cell::Cell;

/// Total box weight up to which the screen is used. Far above the population cap the
/// quantizer applies; it keeps every moment (`<= 6 · 255² · weight`) an exact `f64` integer and
/// the exact comparison inside `i128`.
const MAX_WEIGHT: u64 = 1 << 32;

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

  /// Sort key of packed color `key` along `axis`: the channel value, then the color. A cut
  /// keeps the rows up to some key.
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

/// Moments of a set of rows: `Σ w·feature` and `Σ w`. Exact integers.
#[derive(Clone, Copy, Default)]
#[repr(C)]
struct Sums {
  s: [f64; 4],
  n: f64,
}

impl Sums {
  #[inline(always)]
  fn add(&mut self, other: &Sums) {
    for c in 0..4 {
      self.s[c] += other.s[c];
    }
    self.n += other.n;
  }

  #[inline(always)]
  fn subtract(&mut self, other: &Sums) {
    for c in 0..4 {
      self.s[c] -= other.s[c];
    }
    self.n -= other.n;
  }

  fn moments(&self) -> Moments {
    Moments {
      n: self.n as i128,
      s: self.s.map(|v| v as i128),
    }
  }

  /// `|v|²` under the channel weights of [`Moments::term_num`].
  #[inline(always)]
  fn norm(v: [f64; 4]) -> f64 {
    let [r, g, b, a] = [v[0] * v[0], v[1] * v[1], v[2] * v[2], v[3] * v[3]];
    (r + g) + (b + ALPHA_WEIGHT as f64 * a)
  }
}

/// Moments of the rows that share one value of a channel. Exact integers.
#[derive(Clone, Copy, Default)]
#[repr(C, align(64))]
struct Bin {
  sums: Sums,
  /// `Σ w·|feature|²`.
  square: f64,
}

impl Bin {
  #[inline(always)]
  fn of(row: &CutRow) -> Self {
    let feature = row.feature.map(|c| c as f64);
    Bin {
      sums: Sums {
        s: feature.map(|c| c * row.weight),
        n: row.weight,
      },
      square: Sums::norm(feature) * row.weight,
    }
  }

  #[inline(always)]
  fn add(&mut self, other: &Bin) {
    self.sums.add(&other.sums);
    self.square += other.square;
  }

  /// `Σ w·|feature - mean of the bin|²`, never less than the true value.
  #[inline(always)]
  fn variance(&self) -> f64 {
    let between = Sums::norm(self.sums.s) / self.sums.n;
    // Both terms are at most `square` and accurate to a few units of 2^-53.
    (self.square - between).max(0.0) + self.square * (1.0 / (1u64 << 48) as f64)
  }
}

/// The range of values of one channel in [`Bins`].
#[derive(Clone, Copy, Default)]
struct Span {
  /// The first value, and where its bin is.
  first: usize,
  at: usize,
  /// 0 if the channel is constant: `first` is then its value, and it has no bins.
  len: usize,
}

/// The [`Bin`]s of a box, for every channel that varies. Meaningless for a box of one row.
#[derive(Default)]
pub(super) struct Bins {
  spans: [Span; 4],
  bins: Vec<Bin>,
}

impl Bins {
  fn varies(&self, c: usize) -> bool {
    self.spans[c].len > 0
  }

  /// `(value, bin)` for every value of channel `c` in its range. Bins may be empty.
  #[inline(always)]
  fn channel(&self, c: usize) -> impl Iterator<Item = (usize, &Bin)> {
    let Span { first, at, len } = self.spans[c];
    (first..).zip(&self.bins[at..at + len])
  }

  fn total(&self) -> Sums {
    let mut total = Sums::default();
    let widest = (0..4).max_by_key(|&c| self.spans[c].len).unwrap_or(0);
    for (_, bin) in self.channel(widest) {
      total.add(&bin.sums);
    }
    total
  }

  /// Removes the rows counted in `part`, which has the same ranges.
  fn subtract(&mut self, part: &Bins) {
    for (span, other) in self.spans.iter().zip(&part.spans) {
      debug_assert_eq!((span.first, span.len), (other.first, other.len));
      let bins = &mut self.bins[span.at..span.at + span.len];
      for (bin, other) in bins.iter_mut().zip(&part.bins[other.at..]) {
        bin.sums.subtract(&other.sums);
        bin.square -= other.square;
      }
    }
  }

  /// Shrinks the ranges to the values that occur.
  fn trim(&mut self) {
    for span in &mut self.spans {
      let bins = &self.bins[span.at..span.at + span.len];
      let used = |bin: &Bin| bin.sums.n > 0.0;
      let Some(skip) = bins.iter().position(used) else {
        continue;
      };
      let end = bins.iter().rposition(used).map_or(0, |last| last + 1);
      span.first += skip;
      span.at += skip;
      span.len = if end - skip > 1 { end - skip } else { 0 };
    }
  }
}

/// Box-wide constants of the float score.
#[derive(Clone, Copy)]
struct Center {
  mean: [f64; 4],
  n: f64,
}

impl Center {
  /// Float score of the cut that keeps `left`: the SSE reduction divided by the box weight,
  /// `|x|² / (n·(N - n))` with `x = Σ w·(feature - mean)` over the rows kept.
  #[inline(always)]
  fn score(&self, left: &Sums) -> f64 {
    let mut x = [0.0; 4];
    for c in 0..4 {
      x[c] = left.s[c] - left.n * self.mean[c];
    }
    Sums::norm(x) / (left.n * (self.n - left.n))
  }
}

/// Upper bound of `sqrt(score)` over the cuts inside `bin`, where `from` is the weight before
/// the bin and `ends` is the larger score of the cuts on either side of it.
///
/// A cut inside keeps a part of the bin with weight `t·M` and moments `t·Q + δ`, where `M` and
/// `Q` are the bin's own.
///
/// * Without `δ` the point `(x, n)` lies on the segment between the two ends, and
///   `|x|²/(n·(N-n)) = (|x|²/n + |x|²/(N-n))/N` is convex, so the score is at most `ends`.
/// * `δ` is the between-part deviation of splitting the bin in two, so by the decomposition
///   Wu's method itself rests on `|δ|² <= t(1-t)·M·V`, with `V` the variance within the bin.
///   Hence `|δ|²/(n·(N-n))` is at most `M·V/4` over the smaller `n·(N-n)` of the two ends.
///   Since `n >= t·M` and `N-n >= (1-t)·M`, it is also at most `V/(N - from)` and
///   `V/(from + M)`, which covers the first and the last bin.
///
/// The triangle inequality combines both.
#[inline(always)]
fn interior_bound(bin: &Bin, from: f64, ends: f64, n: f64) -> f64 {
  let (m, variance) = (bin.sums.n, bin.variance());
  let to = from + m;
  let edge = (from * (n - from)).min(to * (n - to));
  // `edge` is 0 for the first and last bin; the quotient is then infinite.
  let deviation = (m * variance / (4.0 * edge)).min(variance / (n - from).max(to));
  ends.sqrt() + deviation.sqrt()
}

/// A cut that may be the best.
struct Candidate {
  axis: usize,
  /// [`CutRow::axis_key`] of the last row kept, or a key between it and the next row's.
  last: u64,
  left: Sums,
  score: f64,
}

/// A bin that may hold the best cut in its interior.
struct OpenBin {
  channel: usize,
  value: usize,
  /// Moments of the rows before the bin.
  before: Sums,
  /// [`interior_bound`].
  bound: f64,
}

/// Reusable buffers of the split search.
pub(super) struct SplitSearch {
  /// Accumulators of [`Self::bins`], by channel and value; all zero between calls.
  accumulators: Box<[[Bin; 256]; 4]>,
  open: Vec<OpenBin>,
  /// Rows of the open bins of one channel, or of the right half of a cut.
  scratch: Vec<CutRow>,
  /// Moments of the rows up to the current one, for every open bin of that channel.
  left: Box<[Sums; 256]>,
  candidates: Vec<Candidate>,
}

impl Default for SplitSearch {
  fn default() -> Self {
    SplitSearch {
      accumulators: Box::new([[Bin::default(); 256]; 4]),
      open: Vec::new(),
      scratch: Vec::new(),
      left: Box::new([Sums::default(); 256]),
      candidates: Vec::new(),
    }
  }
}

impl SplitSearch {
  /// Sums the bins of a box.
  pub(super) fn bins(&mut self, rows: &[CutRow]) -> Bins {
    let (mut min, mut max) = ([u8::MAX; 4], [0; 4]);
    for row in rows {
      let key = row.key.to_be_bytes();
      for c in 0..4 {
        min[c] = min[c].min(key[c]);
        max[c] = max[c].max(key[c]);
      }
    }
    self.bins_within(
      rows,
      std::array::from_fn(|c| {
        (
          min[c] as usize,
          (max[c] as usize + 1).saturating_sub(min[c] as usize),
        )
      }),
    )
  }

  /// [`Self::bins`] with the given `(first, len)` as the ranges, which must cover the rows. A
  /// channel with at most one value is constant.
  fn bins_within(&mut self, rows: &[CutRow], ranges: [(usize, usize); 4]) -> Bins {
    // Alpha is the one channel that is constant in most images.
    if ranges[3].1 > 1 {
      accumulate_with_alpha(rows, &mut self.accumulators);
    } else {
      accumulate(rows, &mut self.accumulators);
    }
    let mut out = Bins::default();
    out.bins.reserve_exact(ranges.iter().map(|r| r.1).sum());
    for (c, (first, len)) in ranges.into_iter().enumerate() {
      if len <= 1 {
        // Constant, so there is nothing to cut. The bin was filled all the same.
        self.accumulators[c][first] = Bin::default();
        out.spans[c].first = first;
        continue;
      }
      let at = out.bins.len();
      out.spans[c] = Span { first, at, len };
      for bin in &mut self.accumulators[c][first..first + len] {
        out.bins.push(std::mem::take(bin));
      }
    }
    out
  }

  /// The bins of both halves of a box whose bins are `whole`.
  pub(super) fn split_bins(
    &mut self,
    mut whole: Bins,
    left: &[CutRow],
    right: &[CutRow],
  ) -> [Bins; 2] {
    // Moments this large are rounded, so differences of them are not exact.
    if whole.total().n > MAX_WEIGHT as f64 {
      return [self.bins(left), self.bins(right)];
    }
    let ranges = whole.spans.map(|span| (span.first, span.len));
    let left_is_smaller = left.len() <= right.len();
    let mut part = self.bins_within(if left_is_smaller { left } else { right }, ranges);
    whole.subtract(&part);
    whole.trim();
    part.trim();
    if left_is_smaller {
      [part, whole]
    } else {
      [whole, part]
    }
  }

  /// Cuts the rows of a box in two, keeping their order.
  pub(super) fn partition(
    &mut self,
    mut rows: Vec<CutRow>,
    split: &BestSplit,
  ) -> (Vec<CutRow>, Vec<CutRow>) {
    if self.scratch.len() < rows.len() {
      self.scratch.resize(rows.len(), rows[0]);
    }
    let left = partition(&mut rows, split, &mut self.scratch);
    let right = self.scratch[..rows.len() - left].to_vec();
    rows.truncate(left);
    debug_assert!(!rows.is_empty() && !right.is_empty());
    (rows, right)
  }

  /// The best Wu split of a box given its rows in packed order and their bins: identical to
  /// `MCBox::compute_best_split`, `None` included.
  pub(super) fn best_split(&mut self, rows: &[CutRow], bins: &Bins) -> Option<BestSplit> {
    if rows.len() < 2 {
      return None;
    }
    match screened(self, rows, bins) {
      Ok(split) => split,
      Err(Unscreenable) => {
        let entries: Vec<ColorCount> = rows.iter().map(CutRow::entry).collect();
        MCBox::compute_best_split(&entries).map(|(split, _)| split)
      }
    }
  }
}

#[inline(always)]
fn accumulate_impl<const CHANNELS: usize>(rows: &[CutRow], bins: &mut [[Bin; 256]; 4]) {
  for row in rows {
    let moments = Bin::of(row);
    for c in 0..CHANNELS {
      bins[c][channel(row.key, c)].add(&moments);
    }
  }
}

multiversion! {
  fn accumulate(rows: &[CutRow], bins: &mut [[Bin; 256]; 4]) = accumulate_impl::<3>;
}
multiversion! {
  fn accumulate_with_alpha(rows: &[CutRow], bins: &mut [[Bin; 256]; 4]) = accumulate_impl::<4>;
}

/// The float score cannot rank this box's cuts; use the exact search.
struct Unscreenable;

/// Candidates are collected before the best score is known. This margin is wider than any
/// tolerance [`screened`] accepts.
const PREFILTER: f64 = 0.99;

#[inline(always)]
fn screened_impl(
  search: &mut SplitSearch,
  rows: &[CutRow],
  bins: &Bins,
) -> Result<Option<BestSplit>, Unscreenable> {
  // An axis is worth searching only if it orders the rows differently from the axes before
  // it. A constant channel orders them by color, like axis 0, and equal cuts tie, which the
  // lower axis wins. The first channel that varies does the same, and stands for axis 0.
  let Some(lead) = (0..4).find(|&c| bins.varies(c)) else {
    return Err(Unscreenable);
  };
  let axis_of = |c: usize| if c == lead { 0 } else { c };
  let total = bins.total();
  if total.n > MAX_WEIGHT as f64 {
    return Err(Unscreenable);
  }
  let center = Center {
    mean: total.s.map(|s| s / total.n),
    n: total.n,
  };

  // The cuts between two bins.
  let mut max = 0.0f64;
  search.candidates.clear();
  search.open.clear();
  for c in (lead..4).filter(|&c| bins.varies(c)) {
    let mut left = Sums::default();
    let mut previous = 0.0;
    for (value, bin) in bins.channel(c) {
      if bin.sums.n == 0.0 {
        continue;
      }
      let before = left;
      left.add(&bin.sums);
      // There is no cut after the last bin.
      let score = if left.n < total.n {
        center.score(&left)
      } else {
        0.0
      };
      if score > max * PREFILTER {
        max = max.max(score);
        let last = if c == lead {
          // The channels above are constant; below, no key of the bin has more bits set.
          let shift = 24 - 8 * c as u32;
          let last = (rows[0].key >> shift & !0xff | value as u32) << shift | ((1 << shift) - 1);
          CutRow::axis_key(last, 0)
        } else {
          (value as u64) << 32 | u32::MAX as u64
        };
        search.candidates.push(Candidate {
          axis: axis_of(c),
          last,
          left,
          score,
        });
      }
      let bound = interior_bound(bin, before.n, score.max(previous), total.n);
      if bound * bound > max * PREFILTER {
        search.open.push(OpenBin {
          channel: c,
          value,
          before,
          bound,
        });
      }
      previous = score;
    }
  }

  // Error bound. With `x = S_L - n_L·mean` a score is `|x|² / (n_L·n_R)`. The moments are
  // exact, so each component of `x` is off by a few roundings of values `<= 255·N`:
  // `e = 2^-50·255·N` is generous. `|x|²` then has relative error `<= 8·e/|x|` (alpha
  // weight included), and any cut scoring `max` has `|x|² = max·n_L·n_R >= max·(N-1)`.
  // In the square root, where `interior_bound` works, that is an absolute error of less than
  // `tolerance·sqrt(max)` for every score, large or small.
  let e = total.n * 255.0 * f64::EPSILON * 4.0;
  let tolerance = 8.0 * e / (max * (total.n - 1.0)).sqrt() + 64.0 * f64::EPSILON;
  // Equal scores everywhere (`max == 0`) make it infinite or NaN.
  if tolerance.is_nan() || tolerance >= 1e-3 {
    return Err(Unscreenable);
  }
  let near = 1.0 - 4.0 * tolerance;

  // The cuts inside the open bins. The rows of a bin come in packed order, so each bin's cuts
  // are visited in order even though the bins are interleaved.
  let reach = max.sqrt() * near;
  for c in (lead..4).filter(|&c| bins.varies(c)) {
    let mut is_open = [false; 256];
    let (mut first, mut last) = (usize::MAX, 0);
    for bin in &search.open {
      if bin.channel == c && bin.bound >= reach {
        is_open[bin.value] = true;
        search.left[bin.value] = bin.before;
        first = first.min(bin.value);
        last = bin.value;
      }
    }
    if first > last {
      continue;
    }
    // Along the leading channel the open bins are found by bisection.
    let within = if c == lead {
      let from = rows.partition_point(|r| channel(r.key, c) < first);
      let to = rows.partition_point(|r| channel(r.key, c) <= last);
      &rows[from..to]
    } else {
      rows
    };
    let selected = select_rows(within, c, &is_open, &mut search.scratch);
    let axis = axis_of(c);
    for row in &search.scratch[..selected] {
      let left = &mut search.left[channel(row.key, c)];
      left.add(&Bin::of(row).sums);
      // The cut after a bin's last row is not inside it, but harmless; except that after the
      // last row of all there is nothing left to cut off, and the score is not a number.
      let score = center.score(left);
      if score > max * PREFILTER && left.n < total.n {
        max = max.max(score);
        search.candidates.push(Candidate {
          axis,
          last: CutRow::axis_key(row.key, axis),
          left: *left,
          score,
        });
      }
    }
  }

  // Exact comparison of the survivors. Ties go to the lower axis, then to the lower position.
  let parent = total.moments();
  let mut best: Option<BestSplit> = None;
  for cut in search.candidates.iter().filter(|c| c.score >= max * near) {
    let l = cut.left.moments();
    let r = parent.sub(&l);
    // merit = A_L/N_L + A_R/N_R = (A_L*N_R + A_R*N_L) / (N_L*N_R)
    let num = l.term_num() * r.n + r.term_num() * l.n;
    let den = l.n * r.n;
    let take = best.is_none_or(|b| match cmp_ratio(num, den, b.red_num, b.red_den) {
      std::cmp::Ordering::Greater => true,
      std::cmp::Ordering::Equal => (cut.axis, cut.last) < (b.axis, b.last),
      std::cmp::Ordering::Less => false,
    });
    if take {
      best = Some(BestSplit {
        axis: cut.axis,
        last: cut.last,
        // The merit for now; turned into the reduction below.
        red_num: num,
        red_den: den,
      });
    }
  }
  let merit = best.ok_or(Unscreenable)?;
  let reduction = split_reduction(merit.red_num, merit.red_den, parent.term_num(), parent.n);
  Ok(reduction.map(|(red_num, red_den)| BestSplit {
    red_num,
    red_den,
    ..merit
  }))
}

multiversion! {
  /// [`SplitSearch::best_split`] without the fallback.
  fn screened(
    search: &mut SplitSearch, rows: &[CutRow], bins: &Bins
  ) -> Result<Option<BestSplit>, Unscreenable> = screened_impl;
}

/// Moves the rows `split` keeps to the front of `rows` and copies the others to `right`, both
/// in order. Returns the number of rows kept.
#[inline(always)]
fn partition_impl(rows: &mut [CutRow], split: &BestSplit, right: &mut [CutRow]) -> usize {
  // Every row is written to both sides and only one side advances: which side a row falls on
  // is close to random, so a branch here would mispredict constantly.
  let rows = Cell::from_mut(rows).as_slice_of_cells();
  let right = &mut right[..rows.len()];
  let mut kept = 0;
  for (i, row) in rows.iter().enumerate() {
    let row = row.get();
    rows[kept].set(row);
    right[i - kept] = row;
    kept += split.keeps(&row) as usize;
  }
  kept
}

multiversion! {
  fn partition(rows: &mut [CutRow], split: &BestSplit, right: &mut [CutRow]) -> usize
    = partition_impl;
}

/// Copies the rows whose channel `c` has a value in `is_open` to the front of `out`, in
/// order, and returns their number. Branch-free, as the outcome is hard to predict.
#[inline(always)]
fn select_rows(rows: &[CutRow], c: usize, is_open: &[bool; 256], out: &mut Vec<CutRow>) -> usize {
  // Only the length matters: whatever is read later has been written below.
  if out.len() < rows.len() {
    out.resize(rows.len(), rows[0]);
  }
  let mut len = 0;
  for row in rows {
    out[len] = *row;
    len += is_open[channel(row.key, c)] as usize;
  }
  len
}

#[cfg(test)]
mod tests {
  use super::super::Lcg;
  use super::*;
  use crate::quantize_simd::test_override::for_each_level;

  /// Everything that identifies a split: axis, number of rows kept, exact reduction.
  fn describe(rows: &[CutRow], s: BestSplit) -> (usize, usize, i128, i128) {
    let kept = rows.iter().filter(|r| s.keeps(r)).count();
    (s.axis, kept, s.red_num, s.red_den)
  }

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
        let mut search = SplitSearch::default();
        let bins = search.bins(&rows);
        let got = search.best_split(&rows, &bins);
        let key = |s| describe(&rows, s);
        assert_eq!(got.map(key), expected.map(key), "case {case} {level:?}");
      });
    }
    assert!(searched > 600, "most boxes must be splittable: {searched}");
  }

  /// Bins derived from the parent's must equal those summed from the rows, through a whole
  /// tree of cuts: channels become constant on the way down, and boxes shrink to one row.
  #[test]
  fn split_bins_match_direct_sums() {
    fn check(search: &mut SplitSearch, rows: Vec<CutRow>, bins: Bins) -> usize {
      if rows.len() < 2 {
        return 1;
      }
      let direct = search.bins(&rows);
      for c in 0..4 {
        let of = |bins: &Bins| -> Vec<(usize, [f64; 4], f64, f64)> {
          let bins = bins.channel(c);
          bins
            .map(|(value, b)| (value, b.sums.s, b.sums.n, b.square))
            .collect()
        };
        assert_eq!(of(&bins), of(&direct), "channel {c} of {} rows", rows.len());
      }
      let empty = |b: &Bin| b.sums.n == 0.0 && b.sums.s == [0.0; 4] && b.square == 0.0;
      assert!(search.accumulators.iter().flatten().all(empty));
      let Some(split) = search.best_split(&rows, &bins) else {
        return 1;
      };
      let (left, right) = search.partition(rows, &split);
      let [a, b] = search.split_bins(bins, &left, &right);
      check(search, left, a) + check(search, right, b)
    }
    let mut lcg = Lcg(0xB145);
    let mut below = move |n: u64| (lcg.next_u64() >> 16) % n;
    for levels in [[256; 4], [4, 256, 1, 2], [1, 1, 9, 256], [2, 3, 4, 1]] {
      let mut entries: Vec<ColorCount> = (0..300)
        .map(|_| {
          let [r, g, b, a] = levels.map(|n| (below(n) * 255 / n.max(2)) as u8);
          ColorCount {
            color: RGBA8::new(r, g, b, 255 - a),
            count: 1 + below(1000),
          }
        })
        .collect();
      entries.sort_by_key(|e| packed(e.color));
      entries.dedup_by_key(|e| packed(e.color));
      let rows: Vec<CutRow> = entries.iter().map(CutRow::new).collect();
      for_each_level(|_| {
        let mut search = SplitSearch::default();
        let bins = search.bins(&rows);
        let boxes = check(&mut search, rows.clone(), bins);
        assert!(boxes * 2 > rows.len(), "{boxes} boxes of {}", rows.len());
      });
    }
  }

  /// Boxes the float screen cannot bound get the exact search's answer.
  #[test]
  fn unscreenable_boxes_fall_back_to_exact_search() {
    let check = |entries: &[ColorCount]| {
      let rows: Vec<CutRow> = entries.iter().map(CutRow::new).collect();
      let mut search = SplitSearch::default();
      let bins = search.bins(&rows);
      assert!(
        screened(&mut search, &rows, &bins).is_err(),
        "must not be screened"
      );
      let key = |s| describe(&rows, s);
      let expected = MCBox::compute_best_split(entries).map(|(split, _)| key(split));
      assert_eq!(search.best_split(&rows, &bins).map(key), expected);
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
