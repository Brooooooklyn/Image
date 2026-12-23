//! Exact nearest-palette-entry search without scanning the whole palette.
//!
//! Every assignment in the quantizer (k-means, split-merge, quality, both remaps) needs the
//! argmin of the same score over up to 256 palette entries. Three observations make almost
//! all of those comparisons unnecessary, without approximating anything:
//!
//! * **Opaque query, opaque entries** (the bulk of every image): the score is a squared
//!   distance between integer Oklab points, so for a cube of query points most entries are
//!   provably farther than one reference entry from EVERY point of the cube. Dropping them
//!   ([`Candidates::narrow`]) leaves ~5 candidates of 251 for a 256-unit cube. K-means walks
//!   its entries cube by cube ([`EntrySet`]); the dither builds the cubes it meets on demand
//!   ([`NearestGrid`]).
//! * **Any translucency**: the score contains `4000·Δα²`, which dwarfs typical color
//!   distances, so visiting the palette by increasing `Δα` ([`AlphaOrder`]) ends the scan
//!   after a few entries.
//! * **Lloyd iterations** change only part of the palette and move few entries between
//!   clusters. [`Clusters`] therefore keeps the previous assignment and each cluster's integer
//!   moments, compares an entry only with what changed around it, and updates the moments only
//!   for entries that moved.
//!
//! Ties always resolve to the lowest palette index, exactly like the exhaustive scan
//! (`super::nearest_oklab`, kept as the test reference).

use super::{
  ALPHA_WEIGHT_LAB, ColorCount, MAX_PALETTE, dim_penalty, palette_oklabs, pdist_oklab,
  vanish_penalty,
};
use crate::lab::{OkLab, rgb_to_oklab};
use crate::quantize_simd::multiversion;
use rgb::RGBA8;

/// Entries handled per step by the autovectorized loops.
const LANES: usize = 8;

/// Edge of the cubes [`Candidates::narrow`] is applied to, as powers of two: a coarse cube
/// first, then the fine cubes inside it.
const COARSE_BITS: u32 = 10;
const FINE_BITS: u32 = 8;
/// Fine cubes per axis over the stored `0..=16383` component range.
const FINE_AXIS_BITS: u32 = 14 - FINE_BITS;

/// Opaque palette entries that can still be nearest to some query of a cube, by ascending
/// palette index. Arrays are padded to a multiple of [`LANES`] with copies of entry 0, which
/// can tie with it but never win.
pub(super) struct Candidates {
  len: usize,
  l: [i32; MAX_PALETTE],
  a: [i32; MAX_PALETTE],
  b: [i32; MAX_PALETTE],
  /// `l² + a² + b²`.
  norm: [i32; MAX_PALETTE],
  id: [u8; MAX_PALETTE],
}

impl Candidates {
  const fn empty() -> Self {
    Candidates {
      len: 0,
      l: [0; MAX_PALETTE],
      a: [0; MAX_PALETTE],
      b: [0; MAX_PALETTE],
      norm: [0; MAX_PALETTE],
      id: [0; MAX_PALETTE],
    }
  }

  #[inline(always)]
  fn push_from(&mut self, src: &Candidates, i: usize) {
    let at = self.len;
    self.l[at] = src.l[i];
    self.a[at] = src.a[i];
    self.b[at] = src.b[i];
    self.norm[at] = src.norm[i];
    self.id[at] = src.id[i];
    self.len = at + 1;
  }

  #[inline(always)]
  fn pad(&mut self) {
    for i in self.len..self.len.next_multiple_of(LANES) {
      self.l[i] = self.l[0];
      self.a[i] = self.a[0];
      self.b[i] = self.b[0];
      self.norm[i] = self.norm[0];
      self.id[i] = self.id[0];
    }
  }

  /// Copies into `out` the candidates that are nearest (ties included) to at least one
  /// point of the cube `lo ..= lo + side - 1` as far as one pairwise test can tell, and
  /// returns the position in `self` of the entry the others were tested against.
  ///
  /// For a query `p` and entries `e`, `r`, `|p-e|² - |p-r|² = |e|² - |r|² - 2p·(e-r)` is
  /// linear in `p`. Writing `p = c + t` with `c` the cube centre and `|tᵢ| <= (side-1)/2`,
  /// its minimum over the cube is
  /// `(|e|² - 2c·e) - (|r|² - 2c·r) - (side-1)·|e-r|₁`. When that is positive, `r` is
  /// strictly nearer than `e` everywhere in the cube and `e` can never be the argmin. `r` is
  /// the entry nearest the centre. `2c = 2·lo + side - 1` is an integer, so the test is
  /// exact; every intermediate fits `i32` (`|e|² - 2c·e = |c-e|² - |c|²`, both squares are
  /// at most `3·16383²`, and `(side-1)·|e-r|₁ < 2^27`).
  #[inline(always)]
  fn narrow(&self, lo: [i32; 3], side: i32, out: &mut Candidates) -> usize {
    let c2 = lo.map(|v| 2 * v + side - 1);
    let mut key = [0i32; MAX_PALETTE];
    let mut min = [i32::MAX; LANES];
    let blocks = self.len.div_ceil(LANES);
    for (((k, l), a), (b, norm)) in key
      .as_chunks_mut::<LANES>()
      .0
      .iter_mut()
      .zip(self.l.as_chunks::<LANES>().0)
      .zip(self.a.as_chunks::<LANES>().0)
      .zip(
        self
          .b
          .as_chunks::<LANES>()
          .0
          .iter()
          .zip(self.norm.as_chunks::<LANES>().0),
      )
      .take(blocks)
    {
      for j in 0..LANES {
        k[j] = norm[j] - (c2[0] * l[j] + c2[1] * a[j] + c2[2] * b[j]);
        min[j] = min[j].min(k[j]);
      }
    }
    let min = min.into_iter().fold(i32::MAX, i32::min);
    let nearest = key[..self.len].iter().position(|&k| k == min).unwrap_or(0);
    let (rl, ra, rb) = (self.l[nearest], self.a[nearest], self.b[nearest]);

    out.len = 0;
    for block in 0..blocks {
      let at = block * LANES;
      let k: &[i32; LANES] = key[at..][..LANES].try_into().unwrap();
      let l: &[i32; LANES] = self.l[at..][..LANES].try_into().unwrap();
      let a: &[i32; LANES] = self.a[at..][..LANES].try_into().unwrap();
      let b: &[i32; LANES] = self.b[at..][..LANES].try_into().unwrap();
      let mut keep = [false; LANES];
      for j in 0..LANES {
        let l1 = (l[j] - rl).abs() + (a[j] - ra).abs() + (b[j] - rb).abs();
        keep[j] = k[j] - min <= (side - 1) * l1;
      }
      let mut mask = lane_mask(keep, self.len - at);
      while mask != 0 {
        out.push_from(self, at + mask.trailing_zeros() as usize);
        mask &= mask - 1;
      }
    }
    out.pad();
    nearest
  }

  /// Copies into `out` the candidates that can be as near as `r` to some point of the cube:
  /// the test of [`Self::narrow`] against a given entry.
  #[inline(always)]
  fn rivals_of(&self, r: OkLab, lo: [i32; 3], side: i32, out: &mut Candidates) {
    let c2 = lo.map(|v| 2 * v + side - 1);
    let key = |l: i32, a: i32, b: i32, norm: i32| norm - (c2[0] * l + c2[1] * a + c2[2] * b);
    let r_key = key(r.l, r.a, r.b, r.l * r.l + r.a * r.a + r.b * r.b);
    out.len = 0;
    for at in (0..self.len).step_by(LANES) {
      let l: &[i32; LANES] = self.l[at..][..LANES].try_into().unwrap();
      let a: &[i32; LANES] = self.a[at..][..LANES].try_into().unwrap();
      let b: &[i32; LANES] = self.b[at..][..LANES].try_into().unwrap();
      let norm: &[i32; LANES] = self.norm[at..][..LANES].try_into().unwrap();
      let mut keep = [false; LANES];
      for j in 0..LANES {
        let l1 = (l[j] - r.l).abs() + (a[j] - r.a).abs() + (b[j] - r.b).abs();
        keep[j] = key(l[j], a[j], b[j], norm[j]) - r_key <= (side - 1) * l1;
      }
      let mut mask = lane_mask(keep, self.len - at);
      while mask != 0 {
        out.push_from(self, at + mask.trailing_zeros() as usize);
        mask &= mask - 1;
      }
    }
    out.pad();
  }
}

/// Bit `j` set for every true lane `j < len`.
#[inline(always)]
fn lane_mask(lanes: [bool; LANES], len: usize) -> u32 {
  // Byte `j` is 0 or 1; the multiplication moves its bit `8j` to `56 + j`.
  let bytes = u64::from_le_bytes(lanes.map(|lane| lane as u8));
  let mask = (bytes.wrapping_mul(0x0102_0408_1020_4080) >> 56) as u32;
  if len < LANES {
    mask & ((1 << len) - 1)
  } else {
    mask
  }
}

/// A set of palette indices.
#[derive(Clone, Copy, Default)]
struct IdSet([u64; MAX_PALETTE / 64]);

impl IdSet {
  const ALL: Self = IdSet([u64::MAX; MAX_PALETTE / 64]);

  #[inline(always)]
  fn insert(&mut self, id: u8) {
    self.0[id as usize / 64] |= 1 << (id % 64);
  }

  #[inline(always)]
  fn contains(&self, id: u8) -> bool {
    self.0[id as usize / 64] >> (id % 64) & 1 != 0
  }

  #[inline(always)]
  fn intersects(&self, other: &IdSet) -> bool {
    let mut common = 0;
    for (a, b) in self.0.iter().zip(&other.0) {
      common |= a & b;
    }
    common != 0
  }
}

impl FromIterator<u8> for IdSet {
  #[inline(always)]
  fn from_iter<I: IntoIterator<Item = u8>>(ids: I) -> Self {
    let mut set = IdSet::default();
    for id in ids {
      set.insert(id);
    }
    set
  }
}

/// A palette prepared for nearest-entry queries. Build once per palette.
pub(super) struct PaletteIndex {
  pub(super) labs: Vec<OkLab>,
  pub(super) alpha: Vec<u8>,
  /// The `a == 255` entries.
  opaque: Candidates,
  /// Every entry by ascending `(alpha, index)`.
  by_alpha: Vec<u8>,
  /// Where the entries with `a > 0` and those with `a == 255` start in `by_alpha`.
  visible_from: usize,
  opaque_from: usize,
}

impl PaletteIndex {
  pub(super) fn new(palette: &[RGBA8]) -> Self {
    debug_assert!(!palette.is_empty() && palette.len() <= MAX_PALETTE);
    let labs = palette_oklabs(palette);
    let alpha: Vec<u8> = palette.iter().map(|p| p.a).collect();
    let mut opaque = Candidates::empty();
    for (i, lab) in labs.iter().enumerate().filter(|&(i, _)| alpha[i] == 255) {
      let at = opaque.len;
      opaque.l[at] = lab.l;
      opaque.a[at] = lab.a;
      opaque.b[at] = lab.b;
      opaque.norm[at] = lab.l * lab.l + lab.a * lab.a + lab.b * lab.b;
      opaque.id[at] = i as u8;
      opaque.len = at + 1;
    }
    opaque.pad();
    let mut by_alpha: Vec<u8> = (0..palette.len()).map(|i| i as u8).collect();
    by_alpha.sort_by_key(|&i| alpha[i as usize]);
    let start_of = |a: u8| by_alpha.partition_point(|&i| alpha[i as usize] < a);
    PaletteIndex {
      visible_from: start_of(1),
      opaque_from: start_of(255),
      labs,
      alpha,
      opaque,
      by_alpha,
    }
  }

  /// The entries a visible pixel may map to, by ascending `(alpha, index)`: everything but
  /// the reserved `a == 0` slot, unless the palette holds nothing else.
  fn eligible(&self) -> &[u8] {
    match &self.by_alpha[self.visible_from..] {
      [] => &self.by_alpha,
      visible => visible,
    }
  }

  /// The entries with `0 < a < 255`, by ascending `(alpha, index)`.
  fn translucent(&self) -> &[u8] {
    &self.by_alpha[self.visible_from..self.opaque_from]
  }

  /// `true` when every entry is fully opaque: `pdist` is then a plain squared distance.
  pub(super) fn all_opaque(&self) -> bool {
    self.opaque.len == self.alpha.len()
  }

  /// `pdist` between a query and entry `id`.
  #[inline(always)]
  pub(super) fn distance(&self, q: OkLab, qa: u8, id: usize) -> i64 {
    pdist_oklab(q, qa, self.labs[id], self.alpha[id])
  }

  /// The assignment score: `pdist` plus the final-remap visibility guard terms.
  #[inline(always)]
  fn score(&self, q: OkLab, qa: u8, guard: u8, id: usize) -> i64 {
    let ea = self.alpha[id];
    self.distance(q, qa, id) + dim_penalty(guard, ea) + vanish_penalty(guard, ea)
  }

  /// The translucent entries that can beat an opaque entry at `nearest` for some opaque query
  /// of the cube. The comparison uses the largest distance to the opaque entry and only the
  /// `4000·Δα²` term of the translucent one, a lower bound of its score under any guard.
  #[inline(always)]
  fn translucent_rivals(&self, nearest: OkLab, lo: [i32; 3], side: i32) -> &[u8] {
    let entries = self.translucent();
    if entries.is_empty() {
      return entries;
    }
    let far = |lo: i32, e: i32| ((lo - e).abs().max((lo + side - 1 - e).abs())) as i64;
    let l = far(lo[0], nearest.l);
    let a = far(lo[1], nearest.a);
    let b = far(lo[2], nearest.b);
    let bound = l * l + a * a + b * b;
    let mut from = entries.len();
    while from > 0 {
      let da = 255 - self.alpha[entries[from - 1] as usize] as i64;
      if da * da * ALPHA_WEIGHT_LAB > bound {
        break;
      }
      from -= 1;
    }
    &entries[from..]
  }
}

/// `dim_penalty + vanish_penalty` in `i32`, where it always fits: `8000·255² + 7·255³ < 2^30`.
#[inline(always)]
fn guard_terms(guard: i32, entry: i32) -> i32 {
  let drop = (guard - entry).max(0);
  drop * drop * (super::DIM_WEIGHT as i32 + super::VANISH_WEIGHT as i32 * drop)
}

/// Palette entries sorted by distance in alpha from one query alpha, with everything a score
/// needs that depends only on the two alphas.
pub(super) struct AlphaOrder {
  qa: u8,
  len: usize,
  l: [i32; MAX_PALETTE],
  a: [i32; MAX_PALETTE],
  b: [i32; MAX_PALETTE],
  /// Entry alpha.
  alpha: [i32; MAX_PALETTE],
  /// `(qa + alpha) / 510`: the visibility weight of the color term.
  visibility: [f32; MAX_PALETTE],
  /// `4000·(qa - alpha)²`, ascending.
  floor: [f32; MAX_PALETTE],
  /// `floor` plus the guard terms of a query whose guard alpha is [`Self::guard`].
  base: [f32; MAX_PALETTE],
  guard: u8,
  id: [u8; MAX_PALETTE],
}

impl AlphaOrder {
  pub(super) const fn empty() -> Self {
    AlphaOrder {
      qa: 0,
      len: 0,
      l: [0; MAX_PALETTE],
      a: [0; MAX_PALETTE],
      b: [0; MAX_PALETTE],
      alpha: [0; MAX_PALETTE],
      visibility: [0.0; MAX_PALETTE],
      floor: [0.0; MAX_PALETTE],
      base: [0.0; MAX_PALETTE],
      guard: 0,
      id: [0; MAX_PALETTE],
    }
  }

  /// Rebuilds the order from `entries` (ascending by alpha) for query alpha `qa` and the most
  /// common guard alpha, `guard`.
  pub(super) fn rebuild(&mut self, palette: &PaletteIndex, entries: &[u8], qa: u8, guard: u8) {
    let alpha_of = |i: usize| palette.alpha[entries[i] as usize];
    let n = entries.len();
    // Merge outwards from `qa`: entries below it on the left, the rest on the right.
    let mut right = entries.partition_point(|&i| palette.alpha[i as usize] < qa);
    let mut left = right;
    self.qa = qa;
    self.guard = guard;
    self.len = n;
    for at in 0..self.len {
      let take_left = left > 0 && (right == n || qa - alpha_of(left - 1) <= alpha_of(right) - qa);
      let i = if take_left {
        left -= 1;
        left
      } else {
        right += 1;
        right - 1
      };
      let id = entries[i];
      let (lab, ea) = (palette.labs[id as usize], palette.alpha[id as usize]);
      let da = qa as i32 - ea as i32;
      self.l[at] = lab.l;
      self.a[at] = lab.a;
      self.b[at] = lab.b;
      self.alpha[at] = ea as i32;
      self.visibility[at] = (qa as i32 + ea as i32) as f32 / 510.0;
      let floor = da * da * ALPHA_WEIGHT_LAB as i32;
      self.floor[at] = floor as f32;
      self.base[at] = (floor + guard_terms(guard as i32, ea as i32)) as f32;
      self.id[at] = id;
    }
    // Padding lanes must lose: an infinite floor does that for any color.
    for at in self.len..self.len.next_multiple_of(LANES) {
      self.visibility[at] = 0.0;
      self.floor[at] = f32::INFINITY;
      self.base[at] = f32::INFINITY;
    }
  }

  /// Index of the entry with the lowest [`PaletteIndex::score`], lowest index on ties.
  ///
  /// Scores are screened in `f32`: the color term `de·(qa+ea)/510`, the alpha term and the
  /// guard terms are each a handful of correctly rounded operations on integers, and the
  /// integer score additionally floors the color term, so
  /// `|screen - score| <= 8·2^-24·score + 1`. Entries within [`Self::slack`] of the best
  /// screened score are compared exactly; usually that is just the winner.
  ///
  /// `rival` is an entry outside the order (or in it) with its score; it is returned unless an
  /// entry of the order beats it.
  #[inline(always)]
  pub(super) fn nearest(
    &self,
    palette: &PaletteIndex,
    q: OkLab,
    guard: u8,
    rival: Option<(i64, usize)>,
  ) -> usize {
    if guard == self.guard {
      self.scan(palette, q, guard, rival, |at, _| {
        self.base[at..][..LANES].try_into().unwrap()
      })
    } else {
      self.scan(palette, q, guard, rival, |at, guard| {
        let alpha: &[i32; LANES] = self.alpha[at..][..LANES].try_into().unwrap();
        let mut base: [f32; LANES] = self.floor[at..][..LANES].try_into().unwrap();
        for j in 0..LANES {
          base[j] += guard_terms(guard, alpha[j]) as f32;
        }
        base
      })
    }
  }

  /// [`Self::nearest`], with `base(at, guard)` giving everything but the color term of the
  /// [`LANES`] scores from `at` on.
  #[inline(always)]
  fn scan(
    &self,
    palette: &PaletteIndex,
    q: OkLab,
    guard: u8,
    rival: Option<(i64, usize)>,
    base: impl Fn(usize, i32) -> [f32; LANES],
  ) -> usize {
    let (mut winner, mut winner_score) = match rival {
      Some((score, id)) => (id, Some(score)),
      None => (usize::MAX, None),
    };
    let mut best = winner_score.map_or(f32::INFINITY, |s| s as f32);
    if self.len == 0 || self.floor[0] > Self::slack(best) {
      debug_assert!(winner != usize::MAX);
      return winner;
    }
    let mut screened = [[0.0f32; LANES]; MAX_PALETTE / LANES];
    let mut scanned = 0;
    for (block, score) in screened[..self.len.div_ceil(LANES)].iter_mut().enumerate() {
      let at = block * LANES;
      // Every later score is at least its alpha term, and those only grow.
      if self.floor[at] > Self::slack(best) {
        break;
      }
      let l: &[i32; LANES] = self.l[at..][..LANES].try_into().unwrap();
      let a: &[i32; LANES] = self.a[at..][..LANES].try_into().unwrap();
      let b: &[i32; LANES] = self.b[at..][..LANES].try_into().unwrap();
      let visibility: &[f32; LANES] = self.visibility[at..][..LANES].try_into().unwrap();
      let base = base(at, guard as i32);
      for j in 0..LANES {
        let (dl, da, db) = (l[j] - q.l, a[j] - q.a, b[j] - q.b);
        let de = dl * dl + da * da + db * db;
        score[j] = de as f32 * visibility[j] + base[j];
      }
      let mut min = [f32::INFINITY; LANES / 2];
      for j in 0..LANES / 2 {
        let (x, y) = (score[j], score[j + LANES / 2]);
        min[j] = if x < y { x } else { y };
      }
      for v in min {
        best = if v < best { v } else { best };
      }
      scanned = block + 1;
    }

    let limit = Self::slack(best);
    for (block, score) in screened[..scanned].iter().enumerate() {
      let mut near = [false; LANES];
      for j in 0..LANES {
        near[j] = score[j] <= limit;
      }
      let mut mask = lane_mask(near, self.len - block * LANES);
      while mask != 0 {
        let id = self.id[block * LANES + mask.trailing_zeros() as usize] as usize;
        mask &= mask - 1;
        if winner == usize::MAX {
          winner = id;
          continue;
        }
        let best = *winner_score.get_or_insert_with(|| palette.score(q, self.qa, guard, winner));
        let s = palette.score(q, self.qa, guard, id);
        if s < best || (s == best && id < winner) {
          winner = id;
          winner_score = Some(s);
        }
      }
    }
    debug_assert!(winner != usize::MAX);
    winner
  }

  /// Largest screened score an entry can have and still tie with one screened at `best`.
  #[inline(always)]
  fn slack(best: f32) -> f32 {
    best * (1.0 + 1.0 / (1 << 19) as f32) + 4.0
  }
}

/// A set of distinct visible colors arranged for batch assignment. Holds no weights, so the
/// clustering and the true-population view of an image share one instance.
pub(super) struct EntrySet {
  len: usize,
  /// Rows `..opaque` are the `a == 255` entries grouped by fine cube, the rest the
  /// translucent ones grouped by alpha. Components are padded by [`LANES`] rows.
  opaque: usize,
  l: Vec<i16>,
  a: Vec<i16>,
  b: Vec<i16>,
  alpha: Vec<u8>,
  /// Position of each row's entry in the slice the set was built from.
  order: Vec<u32>,
  /// `(cube key, first row)` of every non-empty fine cube; see [`cube_key`].
  cubes: Vec<(u32, u32)>,
}

/// Fine-cube number of a color, with the coarse cube in the high bits.
#[inline(always)]
fn cube_key(lab: OkLab) -> u32 {
  let (l, a, b) = (lab.l as u32, lab.a as u32, lab.b as u32);
  let coarse = (l >> COARSE_BITS) << 8 | (a >> COARSE_BITS) << 4 | b >> COARSE_BITS;
  let sub = |v: u32| v >> FINE_BITS & 3;
  coarse << 6 | sub(l) << 4 | sub(a) << 2 | sub(b)
}

/// Lowest corner of coarse cube `key >> 6`, and of fine cube `key`.
#[inline(always)]
fn cube_corners(key: u32) -> ([i32; 3], [i32; 3]) {
  let coarse = [key >> 14 & 15, key >> 10 & 15, key >> 6 & 15].map(|v| (v << COARSE_BITS) as i32);
  let sub = [key >> 4 & 3, key >> 2 & 3, key & 3].map(|v| (v << FINE_BITS) as i32);
  (
    coarse,
    [coarse[0] + sub[0], coarse[1] + sub[1], coarse[2] + sub[2]],
  )
}

impl EntrySet {
  pub(super) fn new(entries: &[ColorCount]) -> Self {
    let len = entries.len();
    let labs: Vec<OkLab> = entries
      .iter()
      .map(|e| rgb_to_oklab(e.color.r, e.color.g, e.color.b))
      .collect();
    // Opaque entries sort by cube, translucent ones after them by alpha.
    const TRANSLUCENT: u32 = 1 << (3 * FINE_AXIS_BITS);
    let mut rows: Vec<u64> = Vec::with_capacity(len);
    let mut opaque = 0;
    for (i, (e, &lab)) in entries.iter().zip(&labs).enumerate() {
      let key = if e.color.a == 255 {
        opaque += 1;
        cube_key(lab)
      } else {
        TRANSLUCENT | e.color.a as u32
      };
      rows.push((key as u64) << 32 | i as u64);
    }
    super::radix_sort_by_high_word(&mut rows, 3 * FINE_AXIS_BITS + 1);

    let mut set = EntrySet {
      len,
      opaque,
      l: Vec::with_capacity(len + LANES),
      a: Vec::with_capacity(len + LANES),
      b: Vec::with_capacity(len + LANES),
      alpha: Vec::with_capacity(len),
      order: Vec::with_capacity(len),
      cubes: Vec::new(),
    };
    let mut previous = u32::MAX;
    for (row, &packed) in rows.iter().enumerate() {
      let (key, i) = ((packed >> 32) as u32, packed as u32);
      if key != previous && key < TRANSLUCENT {
        set.cubes.push((key, row as u32));
        previous = key;
      }
      let lab = labs[i as usize];
      set.l.push(lab.l as i16);
      set.a.push(lab.a as i16);
      set.b.push(lab.b as i16);
      set.alpha.push(entries[i as usize].color.a);
      set.order.push(i);
    }
    for v in [&mut set.l, &mut set.a, &mut set.b] {
      v.resize(len + LANES, 0);
    }
    set
  }

  /// `true` when every entry is fully opaque.
  pub(super) fn all_opaque(&self) -> bool {
    self.opaque == self.len
  }

  /// Weights of `entries` (the slice the set was built from, or one with the same colors) in
  /// row order.
  fn weights(&self, entries: &[ColorCount]) -> Vec<u64> {
    debug_assert_eq!(entries.len(), self.len);
    let mut w: Vec<u64> = self
      .order
      .iter()
      .map(|&i| entries[i as usize].count)
      .collect();
    w.resize(self.len + LANES, 0);
    w
  }

  #[inline(always)]
  fn lab(&self, row: usize) -> OkLab {
    OkLab {
      l: self.l[row] as i32,
      a: self.a[row] as i32,
      b: self.b[row] as i32,
    }
  }

  /// Finds the nearest palette entry of every row and hands it to `sink`.
  ///
  /// `guarded` selects the final-remap score (visibility guard keyed on each entry's own
  /// alpha); otherwise the score is the plain clustering `pdist`.
  #[inline(always)]
  fn assign<S: Sink>(&self, palette: &PaletteIndex, guarded: bool, sink: &mut S) {
    let is_changed = sink.changed();
    let changed: Vec<u8> = palette
      .eligible()
      .iter()
      .copied()
      .filter(|&i| is_changed.contains(i))
      .collect();
    let mut orders = Orders {
      all: AlphaOrder::empty(),
      changed: AlphaOrder::empty(),
    };
    let mut row = self.opaque;
    while row < self.len {
      let run = self.alpha[row..]
        .iter()
        .take_while(|&&a| a == self.alpha[row]);
      let end = row + run.count();
      self.assign_run(palette, guarded, &changed, row..end, &mut orders, sink);
      row = end;
    }
    if self.opaque == 0 {
      return;
    }
    if palette.opaque.len == 0 {
      self.assign_run(
        palette,
        guarded,
        &changed,
        0..self.opaque,
        &mut orders,
        sink,
      );
      return;
    }

    let translucent = &mut orders.all;
    translucent.rebuild(
      palette,
      palette.translucent(),
      255,
      if guarded { 255 } else { 0 },
    );
    let mut coarse = Candidates::empty();
    let mut fine = Candidates::empty();
    // The changed opaque entries, those that matter in the current coarse cube, and those that
    // matter in the current fine cube.
    let mut moved = Candidates::empty();
    let mut moved_coarse = Candidates::empty();
    let mut moved_fine = Candidates::empty();
    for i in (0..palette.opaque.len).filter(|&i| is_changed.contains(palette.opaque.id[i])) {
      moved.push_from(&palette.opaque, i);
    }
    moved.pad();
    let mut scan = Scan::empty();
    let mut batch = Batch::empty();
    let (mut coarse_key, mut moved_key) = (u32::MAX, u32::MAX);
    for (i, &(key, start)) in self.cubes.iter().enumerate() {
      let (coarse_lo, fine_lo) = cube_corners(key);
      let (coarse_side, fine_side) = (1 << COARSE_BITS, 1 << FINE_BITS);
      if let Some(nearest) = sink.unaffected(i) {
        let nearest = palette.labs[nearest as usize];
        if key >> 6 != moved_key {
          moved_key = key >> 6;
          moved.rivals_of(nearest, coarse_lo, coarse_side, &mut moved_coarse);
        }
        moved_coarse.rivals_of(nearest, fine_lo, fine_side, &mut moved_fine);
        let rivals = palette.translucent_rivals(nearest, fine_lo, fine_side);
        if moved_fine.len == 0 && !rivals.iter().any(|&i| is_changed.contains(i)) {
          continue;
        }
      }

      let start = start as usize;
      let end = self.cubes.get(i + 1).map_or(self.opaque, |c| c.1 as usize);
      if key >> 6 != coarse_key {
        coarse_key = key >> 6;
        palette.opaque.narrow(coarse_lo, coarse_side, &mut coarse);
      }
      let nearest = coarse.id[coarse.narrow(fine_lo, fine_side, &mut fine)];
      let rivals = palette.translucent_rivals(palette.labs[nearest as usize], fine_lo, fine_side);
      let candidates = fine.id[..fine.len].iter().chain(rivals).copied().collect();
      sink.enter(
        i,
        CubeState {
          candidates,
          nearest,
        },
      );
      scan.load(&fine);
      for at in (start..end).step_by(BATCH) {
        let len = (end - at).min(BATCH);
        self.nearest_opaque(at, len, &scan, &mut batch);
        let blocks = batch
          .id
          .iter()
          .zip(&batch.distance)
          .take(len.div_ceil(LANES));
        for (block, (id, distance)) in blocks.enumerate() {
          let first = at + block * LANES;
          let len = (at + len - first).min(LANES);
          if rivals.is_empty() {
            sink.block(first, len, id, distance);
            continue;
          }
          for j in 0..len {
            let rival = (distance[j] as i64, id[j] as usize);
            self.assign_row(palette, guarded, translucent, first + j, Some(rival), sink);
          }
        }
      }
    }
  }

  /// [`Self::assign`] for `rows`, which share one alpha, when the winner depends on it.
  #[inline(always)]
  fn assign_run<S: Sink>(
    &self,
    palette: &PaletteIndex,
    guarded: bool,
    changed: &[u8],
    rows: std::ops::Range<usize>,
    orders: &mut Orders,
    sink: &mut S,
  ) {
    let qa = self.alpha[rows.start];
    let guard = if guarded { qa } else { 0 };
    let (mut has_all, mut has_changed) = (false, false);
    for row in rows {
      let incumbent = sink.incumbent(row);
      let order = if incumbent.is_some() {
        if !std::mem::replace(&mut has_changed, true) {
          orders.changed.rebuild(palette, changed, qa, guard);
        }
        &orders.changed
      } else {
        if !std::mem::replace(&mut has_all, true) {
          orders.all.rebuild(palette, palette.eligible(), qa, guard);
        }
        &orders.all
      };
      self.assign_row(palette, guarded, order, row, incumbent, sink);
    }
  }

  /// Maps `row` to the best of `rival` and the entries of `order`.
  #[inline(always)]
  fn assign_row<S: Sink>(
    &self,
    palette: &PaletteIndex,
    guarded: bool,
    order: &AlphaOrder,
    row: usize,
    rival: Option<(i64, usize)>,
    sink: &mut S,
  ) {
    let (q, qa) = (self.lab(row), self.alpha[row]);
    let id = order.nearest(palette, q, if guarded { qa } else { 0 }, rival);
    let distance = match rival {
      Some((distance, rival)) if rival == id => distance,
      _ => palette.distance(q, qa, id),
    };
    sink.single(row, id, distance);
  }

  /// Nearest candidate of each of the `len <= BATCH` rows from `at` on.
  ///
  /// Candidates are the outer loop and every intermediate lives in memory: that is the shape
  /// LLVM turns into full-width vectors at each feature level (reductions held in locals get
  /// split or transposed).
  #[inline(always)]
  fn nearest_opaque(&self, at: usize, len: usize, candidates: &Scan, batch: &mut Batch) {
    let blocks = len.div_ceil(LANES);
    for block in 0..blocks {
      let widen = |v: &[i16]| -> [u32; LANES] {
        let v: &[i16; LANES] = v[at + block * LANES..][..LANES].try_into().unwrap();
        v.map(|c| c as u32)
      };
      let (l, a, b) = (widen(&self.l), widen(&self.a), widen(&self.b));
      let norm = &mut batch.norm[block];
      for j in 0..LANES {
        norm[j] = (l[j] * l[j] + a[j] * a[j] + b[j] * b[j]).wrapping_mul(1 << SCAN_BITS);
      }
      batch.l[block] = l;
      batch.a[block] = a;
      batch.b[block] = b;
    }
    for (chunk, terms) in candidates.terms[..candidates.len]
      .chunks(SCAN_CHUNK)
      .enumerate()
    {
      batch.packed[..blocks].fill([u32::MAX; LANES]);
      for &[cl, ca, cb, cn] in terms {
        for ((packed, norm), ((l, a), b)) in batch.packed[..blocks]
          .iter_mut()
          .zip(&batch.norm)
          .zip(batch.l.iter().zip(&batch.a).zip(&batch.b))
        {
          for j in 0..LANES {
            let k = l[j]
              .wrapping_mul(cl)
              .wrapping_add(a[j].wrapping_mul(ca))
              .wrapping_add(b[j].wrapping_mul(cb))
              .wrapping_add(norm[j])
              .wrapping_add(cn);
            packed[j] = packed[j].min(k);
          }
        }
      }
      let ids: &[u8; SCAN_CHUNK] = candidates.id[chunk * SCAN_CHUNK..][..SCAN_CHUNK]
        .try_into()
        .unwrap();
      let best = batch.distance.iter_mut().zip(&mut batch.id);
      for (packed, (distance, id)) in batch.packed[..blocks].iter().zip(best) {
        for j in 0..LANES {
          // Strictly closer: a tie keeps the earlier chunk, i.e. the lower index.
          if chunk == 0 || packed[j] >> SCAN_BITS < distance[j] {
            distance[j] = packed[j] >> SCAN_BITS;
            id[j] = ids[packed[j] as usize % SCAN_CHUNK];
          }
        }
      }
    }
  }
}

/// Scratch orders of [`EntrySet::assign_run`]: all eligible entries, and the changed ones.
struct Orders {
  all: AlphaOrder,
  changed: AlphaOrder,
}

/// Rows [`EntrySet::nearest_opaque`] handles at once.
const BATCH: usize = 64;

/// Scratch space and result of [`EntrySet::nearest_opaque`].
struct Batch {
  l: [[u32; LANES]; BATCH / LANES],
  a: [[u32; LANES]; BATCH / LANES],
  b: [[u32; LANES]; BATCH / LANES],
  norm: [[u32; LANES]; BATCH / LANES],
  packed: [[u32; LANES]; BATCH / LANES],
  /// Squared Oklab distance to the nearest candidate, and its palette index.
  distance: [[u32; LANES]; BATCH / LANES],
  id: [[u8; LANES]; BATCH / LANES],
}

impl Batch {
  const fn empty() -> Self {
    const ZERO: [[u32; LANES]; BATCH / LANES] = [[0; LANES]; BATCH / LANES];
    Batch {
      l: ZERO,
      a: ZERO,
      b: ZERO,
      norm: ZERO,
      packed: ZERO,
      distance: ZERO,
      id: [[0; LANES]; BATCH / LANES],
    }
  }
}

/// Position bits [`EntrySet::nearest_opaque`] packs below a distance: a squared Oklab
/// distance is below 2^28, so `distance << 4 | position` fills a `u32` exactly and one
/// minimum finds the nearest candidate and, on ties, the first one.
const SCAN_BITS: u32 = 4;
const SCAN_CHUNK: usize = 1 << SCAN_BITS;
const _: () = assert!(crate::lab::MAX_OKLAB_DIST_SQ < 1 << (32 - SCAN_BITS));

/// [`Candidates`] of one fine cube in the form [`EntrySet::nearest_opaque`] scans.
struct Scan {
  len: usize,
  /// With `s = 2^SCAN_BITS`: `-2s·(l, a, b)` and `s·(l² + a² + b²) + position % s`, modulo
  /// 2^32. Then `s·|p|² + p·terms[..3] + terms[3] = s·|p - c|² + position % s`, whose true
  /// value fits a `u32`, so evaluating it modulo 2^32 is exact.
  terms: [[u32; 4]; MAX_PALETTE],
  id: [u8; MAX_PALETTE],
}

impl Scan {
  const fn empty() -> Self {
    Scan {
      len: 0,
      terms: [[0; 4]; MAX_PALETTE],
      id: [0; MAX_PALETTE],
    }
  }

  #[inline(always)]
  fn load(&mut self, from: &Candidates) {
    let len = from.len.min(MAX_PALETTE);
    self.len = len;
    for i in 0..len {
      let scale = |v: i32| (v as u32).wrapping_mul(2 << SCAN_BITS).wrapping_neg();
      self.terms[i] = [
        scale(from.l[i]),
        scale(from.a[i]),
        scale(from.b[i]),
        (from.norm[i] as u32).wrapping_mul(1 << SCAN_BITS) + (i % SCAN_CHUNK) as u32,
      ];
      self.id[i] = from.id[i];
    }
  }
}

/// What an assignment knows about a fine cube.
#[derive(Clone, Copy)]
struct CubeState {
  /// Includes the winner of every row.
  candidates: IdSet,
  /// The opaque entry nearest the centre.
  nearest: u8,
}

impl CubeState {
  const UNKNOWN: Self = CubeState {
    candidates: IdSet::ALL,
    nearest: 0,
  };
}

/// Receives the assignments [`EntrySet::assign`] finds, and may know some of them already.
trait Sink {
  /// The palette entries that differ from the palette the sink's previous assignment is for.
  fn changed(&self) -> IdSet {
    IdSet::ALL
  }
  /// If no entry that could win in fine cube `cube` (by position) has changed, the one that is
  /// nearest its centre. A row of the cube then keeps its assignment unless one of
  /// [`Self::changed`] is nearer now.
  fn unaffected(&self, _cube: usize) -> Option<u8> {
    None
  }
  /// The rows of fine cube `cube` are about to be assigned.
  fn enter(&mut self, _cube: usize, _state: CubeState) {}
  /// The previous assignment of `row` and its `pdist`, if that entry has not changed. Any
  /// better one is then among [`Self::changed`].
  fn incumbent(&self, _row: usize) -> Option<(i64, usize)> {
    None
  }
  /// Rows `at .. at + len` (`len <= LANES`, all opaque) map to the OPAQUE entries `id` at
  /// squared Oklab distance `distance`, which is their `pdist`.
  fn block(&mut self, at: usize, len: usize, id: &[u8; LANES], distance: &[u32; LANES]);
  /// Row `row` maps to entry `id` at the given `pdist`.
  fn single(&mut self, row: usize, id: usize, distance: i64);
}

/// Integer moments of one cluster: `Σ w·(l, a, b)`, `Σ w·α`, `Σ w` and the cluster's share
/// `Σ w·pdist(entry, centroid)` of the k-means objective.
#[derive(Clone, Copy, Default)]
pub(super) struct Moments {
  pub(super) lab: [u64; 3],
  pub(super) alpha: u64,
  pub(super) weight: u64,
  pub(super) sse: u64,
}

impl Moments {
  #[inline(always)]
  fn combine(&mut self, other: &Moments, f: impl Fn(u64, u64) -> u64) {
    for (sum, v) in self.lab.iter_mut().zip(other.lab) {
      *sum = f(*sum, v);
    }
    self.alpha = f(self.alpha, other.alpha);
    self.weight = f(self.weight, other.weight);
    self.sse = f(self.sse, other.sse);
  }

  #[inline(always)]
  fn add(&mut self, other: &Moments) {
    self.combine(other, u64::wrapping_add);
  }

  #[inline(always)]
  fn subtract(&mut self, other: &Moments) {
    self.combine(other, u64::wrapping_sub);
  }
}

/// `Σ w·(l, a, b)`, `Σ w`, and `Σ w·(l² + a² + b²)` over the opaque rows of a cluster.
#[derive(Clone, Copy, Default)]
struct OpaqueSums {
  first: [u64; 4],
  second: u64,
}

/// K-means state: a weighted [`EntrySet`] and its assignment to the last palette it was
/// [assigned](Clusters::assign) to.
///
/// A pass touches only what the palette change can have affected. Rows of a fine cube are
/// revisited only if an entry that could win there, before or now, has changed; translucent
/// rows are compared only with the changed entries unless they lost their own.
///
/// All sums are integers, so they are updated incrementally too: an entry that keeps its
/// cluster contributes nothing to a pass, and the squared error of opaque pairs follows from
/// the moments (`Σ w|x-c|² = Σ w|x|² - 2c·Σ w·x + |c|²·Σ w`) instead of being summed per
/// entry. `u64` is ample: `Σ w` is at most the pixel count, `|x|² < 2^30` and
/// `pdist < 2^31`, so nothing overflows below 2^33 pixels, 32 GiB of RGBA input. The
/// arithmetic wraps, and the squared error is a difference taken modulo 2^64, so in practice
/// it is the SSE itself (`< 2^28` per opaque pixel) that has to fit.
pub(super) struct Clusters<'a> {
  pub(super) set: &'a EntrySet,
  /// The weighted entries, in the order the set was built from.
  pub(super) entries: &'a [ColorCount],
  /// Entry weights in row order.
  weight: Vec<u64>,
  /// Palette the state below belongs to; empty before the first [`Clusters::assign`].
  palette: Vec<RGBA8>,
  pub(super) labs: Vec<OkLab>,
  /// Cluster of every row.
  cluster: Vec<u8>,
  opaque: Vec<OpaqueSums>,
  /// Everything `opaque` cannot express: the moments of translucent rows, and the squared
  /// error of opaque rows assigned to a translucent centroid (as `sse` only).
  other: Vec<Moments>,
  /// `pdist` of every row that counts towards `other`.
  distance: Vec<u32>,
  /// One state per fine cube. It may be from an earlier pass than the last: a cube is passed
  /// over only while the winners it had then still stand.
  cubes: Vec<CubeState>,
}

impl<'a> Clusters<'a> {
  pub(super) fn new(set: &'a EntrySet, entries: &'a [ColorCount]) -> Self {
    Clusters {
      weight: set.weights(entries),
      set,
      entries,
      palette: Vec::new(),
      labs: Vec::new(),
      cluster: vec![0; set.len + LANES],
      opaque: Vec::new(),
      other: Vec::new(),
      distance: vec![0; set.len],
      cubes: vec![CubeState::UNKNOWN; set.cubes.len()],
    }
  }

  /// Assigns every entry to its nearest `palette` entry under the clustering metric. A no-op
  /// when the state already belongs to that palette.
  pub(super) fn assign(&mut self, palette: &[RGBA8]) {
    if self.palette == palette {
      return;
    }
    let index = PaletteIndex::new(palette);
    // The previous assignment is a valid starting point for any palette of the same size.
    let fresh = self.palette.len() != palette.len();
    if fresh {
      self.opaque.clear();
      self.opaque.resize(palette.len(), OpaqueSums::default());
      self.other.clear();
      self.other.resize(palette.len(), Moments::default());
    }
    // Without a previous palette every index has changed, those beyond the new one included:
    // `cluster` may still hold them.
    let (mut changed, mut was_translucent) = (IdSet::ALL, IdSet::default());
    if !fresh {
      let pairs = || (0..=u8::MAX).zip(self.palette.iter().zip(palette));
      changed = pairs()
        .filter(|(_, (a, b))| a != b)
        .map(|(i, _)| i)
        .collect();
      was_translucent = pairs()
        .filter(|(_, (a, _))| a.a != 255)
        .map(|(i, _)| i)
        .collect();
    }
    let mut sink = ClusterSink {
      set: self.set,
      palette,
      weight: &self.weight,
      cluster: &mut self.cluster,
      opaque: &mut self.opaque,
      other: &mut self.other,
      distance: &mut self.distance,
      cubes: &mut self.cubes,
      fresh,
      changed,
      was_translucent,
      mixed: true,
    };
    assign_clusters(self.set, &index, &mut sink);
    if index.opaque.len == 0 {
      // The rows were not visited cube by cube.
      self.cubes.fill(CubeState::UNKNOWN);
    }
    self.palette.clear();
    self.palette.extend_from_slice(palette);
    self.labs = index.labs;
  }

  /// Moments of cluster `i`.
  pub(super) fn moments(&self, i: usize) -> Moments {
    let OpaqueSums { first, second } = self.opaque[i];
    let mut m = self.other[i];
    let [l, a, b, weight] = first;
    if self.palette[i].a == 255 {
      let c = self.labs[i];
      let dot = (c.l as u64)
        .wrapping_mul(l)
        .wrapping_add((c.a as u64).wrapping_mul(a))
        .wrapping_add((c.b as u64).wrapping_mul(b));
      let norm = (c.l * c.l + c.a * c.a + c.b * c.b) as u64;
      let sse = second
        .wrapping_sub(dot.wrapping_mul(2))
        .wrapping_add(norm.wrapping_mul(weight));
      m.sse = m.sse.wrapping_add(sse);
    }
    for (sum, v) in m.lab.iter_mut().zip([l, a, b]) {
      *sum += v;
    }
    m.alpha += 255 * weight;
    m.weight += weight;
    m
  }

  /// The k-means objective `Σ w·pdist(entry, nearest entry)` of the assigned palette.
  pub(super) fn objective(&self) -> u128 {
    (0..self.palette.len())
      .map(|i| self.moments(i).sse as u128)
      .sum()
  }

  /// Calls `f(lab, alpha, weight, position in entries)` for every member of cluster `i`.
  pub(super) fn for_members(&self, i: usize, mut f: impl FnMut(OkLab, u8, u64, usize)) {
    for (row, _) in self.cluster[..self.set.len]
      .iter()
      .enumerate()
      .filter(|&(_, &c)| c as usize == i)
    {
      f(
        self.set.lab(row),
        self.set.alpha[row],
        self.weight[row],
        self.set.order[row] as usize,
      );
    }
  }
}

struct ClusterSink<'a> {
  set: &'a EntrySet,
  palette: &'a [RGBA8],
  weight: &'a [u64],
  cluster: &'a mut [u8],
  opaque: &'a mut [OpaqueSums],
  other: &'a mut [Moments],
  distance: &'a mut [u32],
  cubes: &'a mut [CubeState],
  /// There is no previous assignment.
  fresh: bool,
  /// Entries that differ from the previous palette.
  changed: IdSet,
  /// Entries that were not fully opaque in the previous palette.
  was_translucent: IdSet,
  /// A row of the current cube may have been assigned to one of `was_translucent`.
  mixed: bool,
}

impl ClusterSink<'_> {
  /// Moves opaque row `row` into cluster `id`.
  #[inline(always)]
  fn reassign(&mut self, row: usize, id: usize) {
    let lab = self.set.lab(row);
    let w = self.weight[row];
    let v = [lab.l as u64, lab.a as u64, lab.b as u64, 1].map(|c| c.wrapping_mul(w));
    let second = w.wrapping_mul((lab.l * lab.l + lab.a * lab.a + lab.b * lab.b) as u64);
    let previous = std::mem::replace(&mut self.cluster[row], id as u8) as usize;
    if !self.fresh {
      let from = &mut self.opaque[previous];
      for (sum, v) in from.first.iter_mut().zip(v) {
        *sum = sum.wrapping_sub(v);
      }
      from.second = from.second.wrapping_sub(second);
    }
    let to = &mut self.opaque[id];
    for (sum, v) in to.first.iter_mut().zip(v) {
      *sum = sum.wrapping_add(v);
    }
    to.second = to.second.wrapping_add(second);
  }

  /// What `row` contributes to `other` when its `pdist` is `distance`.
  #[inline(always)]
  fn contribution(&self, row: usize, distance: u32) -> Moments {
    let w = self.weight[row];
    let mut m = Moments {
      sse: w.wrapping_mul(distance as u64),
      ..Moments::default()
    };
    if row >= self.set.opaque {
      let lab = self.set.lab(row);
      m.lab = [lab.l, lab.a, lab.b].map(|c| (c as u64).wrapping_mul(w));
      m.alpha = (self.set.alpha[row] as u64).wrapping_mul(w);
      m.weight = w;
    }
    m
  }
}

impl Sink for ClusterSink<'_> {
  #[inline(always)]
  fn changed(&self) -> IdSet {
    self.changed
  }

  #[inline(always)]
  fn unaffected(&self, cube: usize) -> Option<u8> {
    let state = &self.cubes[cube];
    (!state.candidates.intersects(&self.changed)).then_some(state.nearest)
  }

  #[inline(always)]
  fn enter(&mut self, cube: usize, state: CubeState) {
    let previous = std::mem::replace(&mut self.cubes[cube], state);
    self.mixed = previous.candidates.intersects(&self.was_translucent);
  }

  #[inline(always)]
  fn incumbent(&self, row: usize) -> Option<(i64, usize)> {
    let id = self.cluster[row];
    // Opaque pairs have no distance on record.
    let recorded = row >= self.set.opaque || self.was_translucent.contains(id);
    (recorded && !self.changed.contains(id)).then(|| (self.distance[row] as i64, id as usize))
  }

  #[inline(always)]
  fn block(&mut self, at: usize, len: usize, id: &[u8; LANES], distance: &[u32; LANES]) {
    if self.mixed && !self.fresh {
      for j in 0..len {
        self.single(at + j, id[j] as usize, distance[j] as i64);
      }
      return;
    }
    // Byte `j` is non-zero when row `at + j` changes its cluster.
    let mut changed = if self.fresh {
      u64::MAX
    } else {
      let previous: &[u8; LANES] = self.cluster[at..][..LANES].try_into().unwrap();
      u64::from_le_bytes(*previous) ^ u64::from_le_bytes(*id)
    };
    changed &= u64::MAX >> (64 - 8 * len);
    while changed != 0 {
      let j = changed.trailing_zeros() as usize / 8;
      changed &= !(0xff << (8 * j));
      self.reassign(at + j, id[j] as usize);
    }
  }

  #[inline(always)]
  fn single(&mut self, row: usize, id: usize, distance: i64) {
    let distance = distance as u32;
    let opaque = row < self.set.opaque;
    let previous = self.cluster[row];
    if !self.fresh && (!opaque || self.was_translucent.contains(previous)) {
      if previous as usize == id
        && self.distance[row] == distance
        && !self.changed.contains(previous)
      {
        return;
      }
      let m = self.contribution(row, self.distance[row]);
      self.other[previous as usize].subtract(&m);
    }
    if opaque {
      if self.fresh || previous as usize != id {
        self.reassign(row, id);
      }
      // `Clusters::moments` derives the error of opaque pairs from the sums.
      if self.palette[id].a == 255 {
        return;
      }
    }
    self.cluster[row] = id as u8;
    self.distance[row] = distance;
    let m = self.contribution(row, distance);
    self.other[id].add(&m);
  }
}

/// Writes the distance of every entry to its nearest palette entry, in entry order.
struct DistanceSink<'a> {
  order: &'a [u32],
  out: &'a mut [u64],
}

impl Sink for DistanceSink<'_> {
  #[inline(always)]
  fn block(&mut self, at: usize, len: usize, _id: &[u8; LANES], distance: &[u32; LANES]) {
    for (&i, &d) in self.order[at..at + len].iter().zip(distance) {
      self.out[i as usize] = d as u64;
    }
  }

  #[inline(always)]
  fn single(&mut self, row: usize, _id: usize, distance: i64) {
    self.out[self.order[row] as usize] = distance as u64;
  }
}

/// Writes the palette index of every entry, in entry order, and sums `Σ weight·pdist`.
struct RemapSink<'a> {
  order: &'a [u32],
  entries: &'a [ColorCount],
  out: &'a mut [u8],
  error: u128,
}

impl Sink for RemapSink<'_> {
  #[inline(always)]
  fn block(&mut self, at: usize, len: usize, id: &[u8; LANES], distance: &[u32; LANES]) {
    for ((&i, &id), &d) in self.order[at..at + len].iter().zip(id).zip(distance) {
      self.out[i as usize] = id;
      self.error += self.entries[i as usize].count as u128 * d as u128;
    }
  }

  #[inline(always)]
  fn single(&mut self, row: usize, id: usize, distance: i64) {
    let i = self.order[row] as usize;
    self.out[i] = id as u8;
    self.error += self.entries[i].count as u128 * distance as u128;
  }
}

#[inline(always)]
fn assign_clusters_impl(set: &EntrySet, palette: &PaletteIndex, sink: &mut ClusterSink) {
  set.assign(palette, false, sink);
}

#[inline(always)]
fn assign_distances_impl(set: &EntrySet, palette: &PaletteIndex, sink: &mut DistanceSink) {
  set.assign(palette, false, sink);
}

#[inline(always)]
fn assign_remap_impl(set: &EntrySet, palette: &PaletteIndex, sink: &mut RemapSink) {
  set.assign(palette, true, sink);
}

multiversion! {
  fn assign_clusters(set: &EntrySet, palette: &PaletteIndex, sink: &mut ClusterSink)
    = assign_clusters_impl;
}
multiversion! {
  fn assign_distances(set: &EntrySet, palette: &PaletteIndex, sink: &mut DistanceSink)
    = assign_distances_impl;
}
multiversion! {
  fn assign_remap(set: &EntrySet, palette: &PaletteIndex, sink: &mut RemapSink)
    = assign_remap_impl;
}

impl EntrySet {
  /// Distance (`pdist`) of every entry to the nearest color of `palette`, in entry order.
  pub(super) fn distances(&self, palette: &[RGBA8]) -> Vec<u64> {
    let mut out = vec![0; self.len];
    let mut sink = DistanceSink {
      order: &self.order,
      out: &mut out,
    };
    assign_distances(self, &PaletteIndex::new(palette), &mut sink);
    out
  }

  /// The palette index both final remaps emit for every entry's color (the guarded argmin),
  /// in entry order, and the population-weighted error `Σ count·pdist` of that mapping.
  pub(super) fn remap(&self, entries: &[ColorCount], palette: &[RGBA8]) -> (Vec<u8>, u128) {
    debug_assert_eq!(entries.len(), self.len);
    let mut out = vec![0; self.len];
    let mut sink = RemapSink {
      order: &self.order,
      entries,
      out: &mut out,
      error: 0,
    };
    assign_remap(self, &PaletteIndex::new(palette), &mut sink);
    let error = sink.error;
    (out, error)
  }
}

/// Up to [`LANES`] candidates of a fine cube, one cache line. Unused lanes repeat the first
/// candidate.
#[derive(Clone, Copy)]
#[repr(C, align(64))]
struct Block {
  l: [i16; LANES],
  a: [i16; LANES],
  b: [i16; LANES],
  id: [u8; LANES],
}

/// Nearest-entry queries in arbitrary order, for the dither: its targets depend on the
/// accumulated error, so they cannot be grouped up front the way [`EntrySet`] groups the
/// histogram. The candidate lists of the cubes the targets fall into are built on first use.
pub(super) struct NearestGrid<'a> {
  palette: &'a PaletteIndex,
  coarse: Vec<Option<Box<Candidates>>>,
  /// Per fine cube: 0 until built, then [`Self::MIXED`] or `first block << 8 | block count`.
  cubes: Vec<u32>,
  blocks: Vec<Block>,
  /// Scratch list of the cube being built.
  fine: Candidates,
  /// Direct-mapped cache of opaque targets, `rgb << 8 | palette index`. Dithered targets
  /// repeat a lot, and a hit saves the Oklab conversion as well as the search.
  memo: Vec<u32>,
  /// The palette by distance from each target alpha that occurred.
  orders: Vec<Option<Box<AlphaOrder>>>,
}

/// [`Block`] lookups pack `distance << 3 | lane` into an `i32`.
const _: () = assert!(crate::lab::MAX_OKLAB_DIST_SQ < 1 << 28 && LANES == 8);

impl<'a> NearestGrid<'a> {
  /// The cube's candidates cannot be limited to opaque entries.
  const MIXED: u32 = u32::MAX;
  const MEMO_BITS: u32 = 13;

  pub(super) fn new(palette: &'a PaletteIndex) -> Self {
    // A slot must never appear to hold a color it was not given. Color 0 hashes to slot 0,
    // so it is an impossible key everywhere else; slot 0 gets another impossible one.
    let mut memo = vec![0; 1 << Self::MEMO_BITS];
    debug_assert!(Self::memo_slot(0) == 0 && Self::memo_slot(1) != 0);
    memo[0] = 1 << 8;
    NearestGrid {
      palette,
      coarse: Vec::new(),
      cubes: vec![0; 1 << (3 * FINE_AXIS_BITS)],
      blocks: Vec::new(),
      fine: Candidates::empty(),
      memo,
      orders: Vec::new(),
    }
  }

  #[inline(always)]
  fn memo_slot(rgb: u32) -> usize {
    (rgb.wrapping_mul(0x9E37_79B1) >> (32 - Self::MEMO_BITS)) as usize
  }

  /// The final-remap argmin for a visible source pixel: the entry nearest `want` with the
  /// transparent slot excluded and the visibility guard keyed on the source alpha `guard`.
  #[inline(always)]
  pub(super) fn nearest(&mut self, want: RGBA8, guard: u8) -> usize {
    if want.a == 255 {
      let rgb = (want.r as u32) << 16 | (want.g as u32) << 8 | want.b as u32;
      let slot = Self::memo_slot(rgb) & (self.memo.len() - 1);
      let cached = self.memo[slot];
      if cached >> 8 == rgb {
        return (cached & 0xff) as usize;
      }
      let q = rgb_to_oklab(want.r, want.g, want.b);
      if let Some(id) = self.nearest_opaque(q) {
        self.memo[slot] = rgb << 8 | id;
        return id as usize;
      }
    }
    self.nearest_by_alpha(want, guard)
  }

  /// The winner among the opaque entries, or `None` if a translucent one might win.
  #[inline(always)]
  fn nearest_opaque(&mut self, q: OkLab) -> Option<u32> {
    let key = cube_key(q);
    let mut cube = self.cubes[key as usize & (self.cubes.len() - 1)];
    if cube == 0 {
      cube = self.build(key);
    }
    if cube == Self::MIXED {
      return None;
    }
    let first = (cube >> 8) as usize;
    let blocks = &self.blocks[first..first + (cube & 0xff) as usize];
    let mut best = i32::MAX;
    let mut best_id = 0;
    for block in blocks {
      let mut packed = [0i32; LANES];
      for (j, packed) in packed.iter_mut().enumerate() {
        let dl = block.l[j] as i32 - q.l;
        let da = block.a[j] as i32 - q.a;
        let db = block.b[j] as i32 - q.b;
        *packed = (dl * dl + da * da + db * db) << 3 | j as i32;
      }
      let min = packed.into_iter().fold(i32::MAX, i32::min);
      // Compare distances only: on a tie the earlier block holds the lower index.
      if min >> 3 < best {
        best = min >> 3;
        best_id = block.id[(min & 7) as usize] as u32;
      }
    }
    Some(best_id)
  }

  /// Builds the candidate list of fine cube `key`.
  #[inline(never)]
  fn build(&mut self, key: u32) -> u32 {
    let cube = self.build_blocks(key);
    self.cubes[key as usize] = cube;
    cube
  }

  fn build_blocks(&mut self, key: u32) -> u32 {
    if self.palette.opaque.len == 0 {
      return Self::MIXED;
    }
    let (coarse_lo, fine_lo) = cube_corners(key);
    if self.coarse.is_empty() {
      self.coarse.resize_with(1 << 12, || None);
    }
    let coarse = self.coarse[(key >> 6) as usize].get_or_insert_with(|| {
      let mut list = Box::new(Candidates::empty());
      narrow(&self.palette.opaque, coarse_lo, 1 << COARSE_BITS, &mut list);
      list
    });
    let fine = &mut self.fine;
    let nearest = coarse.id[narrow(coarse, fine_lo, 1 << FINE_BITS, fine)];
    let nearest = self.palette.labs[nearest as usize];
    let rivals = self
      .palette
      .translucent_rivals(nearest, fine_lo, 1 << FINE_BITS);
    if !rivals.is_empty() {
      return Self::MIXED;
    }
    let first = self.blocks.len();
    for at in (0..fine.len).step_by(LANES) {
      let lanes = |v: &[i32; MAX_PALETTE]| std::array::from_fn(|j| v[at + j] as i16);
      self.blocks.push(Block {
        l: lanes(&fine.l),
        a: lanes(&fine.a),
        b: lanes(&fine.b),
        id: std::array::from_fn(|j| fine.id[at + j]),
      });
    }
    // At most 2^18 cubes of at most 32 blocks: `first` always fits its 24 bits unless the
    // lists are pathologically long; such a cube simply uses the general search.
    if first >= 1 << 23 {
      self.blocks.truncate(first);
      return Self::MIXED;
    }
    (first << 8 | (self.blocks.len() - first)) as u32
  }

  /// The general search, for targets or cubes that involve translucency.
  #[inline(always)]
  fn nearest_by_alpha(&mut self, want: RGBA8, guard: u8) -> usize {
    if self.orders.is_empty() {
      self.orders.resize_with(256, || None);
    }
    let order = self.orders[want.a as usize].get_or_insert_with(|| {
      let mut order = Box::new(AlphaOrder::empty());
      order.rebuild(self.palette, self.palette.eligible(), want.a, want.a);
      order
    });
    let q = rgb_to_oklab(want.r, want.g, want.b);
    order.nearest(self.palette, q, guard, None)
  }
}

#[inline(always)]
fn narrow_impl(from: &Candidates, lo: [i32; 3], side: i32, out: &mut Candidates) -> usize {
  from.narrow(lo, side, out)
}

multiversion! {
  /// [`Candidates::narrow`] for callers outside a multiversioned loop.
  fn narrow(from: &Candidates, lo: [i32; 3], side: i32, out: &mut Candidates) -> usize
    = narrow_impl;
}

#[cfg(test)]
mod tests {
  use super::super::{Lcg, nearest_oklab};
  use super::*;
  use crate::quantize_simd::test_override::for_each_level;

  struct Rng(Lcg);
  impl Rng {
    fn below(&mut self, n: u64) -> u64 {
      (self.0.next_u64() >> 16) % n
    }
    fn byte(&mut self) -> u8 {
      self.below(256) as u8
    }
    /// A color near `around`, so that many candidates compete and distances tie.
    fn jitter(&mut self, around: RGBA8, spread: u64, a: u8) -> RGBA8 {
      let mut channel = |v: u8| v.saturating_add(self.below(spread) as u8);
      RGBA8 {
        r: channel(around.r),
        g: channel(around.g),
        b: channel(around.b),
        a,
      }
    }
  }

  /// Palettes that stress different paths: spread out, crowded into a few cubes (lists longer
  /// than one [`SCAN_CHUNK`]), duplicated entries, and every alpha mix.
  fn palettes(rng: &mut Rng) -> Vec<Vec<RGBA8>> {
    let mut out = Vec::new();
    for len in [1, 2, 7, 8, 9, 40, 255, 256] {
      for alpha in 0..5 {
        for spread in [6, 40, 256] {
          let around = RGBA8::new(rng.byte() / 2, rng.byte() / 2, rng.byte() / 2, 255);
          let mut palette: Vec<RGBA8> = (0..len)
            .map(|i| {
              let a = match alpha {
                0 => 255,
                1 => 255 - (rng.below(4) as u8),
                2 => rng.byte(),
                3 => 1 + (rng.below(200) as u8),
                _ => [0, 255][(i > 0) as usize],
              };
              rng.jitter(around, spread, a)
            })
            .collect();
          if len > 8 {
            palette[len - 1] = palette[3];
          }
          out.push(palette);
        }
      }
    }
    out
  }

  /// Distinct visible colors in packed order around the palette's own colors.
  fn entries(rng: &mut Rng, palette: &[RGBA8]) -> Vec<ColorCount> {
    let mut colors: Vec<RGBA8> = (0..500)
      .map(|i| {
        let near = palette[rng.below(palette.len() as u64) as usize];
        let a = if i % 3 == 0 { rng.byte().max(1) } else { 255 };
        rng.jitter(near, if i % 2 == 0 { 9 } else { 200 }, a)
      })
      .collect();
    colors.sort_by_key(|&c| super::super::packed(c));
    colors.dedup();
    colors
      .into_iter()
      .map(|color| ColorCount {
        color,
        count: 1 + rng.below(1000),
      })
      .collect()
  }

  fn lab_of(c: RGBA8) -> OkLab {
    rgb_to_oklab(c.r, c.g, c.b)
  }

  /// `(index, pdist)` of the exhaustive scan.
  fn reference(palette: &[RGBA8], c: RGBA8, guard: u8) -> (usize, u64) {
    let labs = palette_oklabs(palette);
    let alpha: Vec<u8> = palette.iter().map(|p| p.a).collect();
    let q = lab_of(c);
    let i = nearest_oklab(&labs, &alpha, q, c.a, true, guard);
    (i, pdist_oklab(q, c.a, labs[i], alpha[i]) as u64)
  }

  #[test]
  fn batch_assignment_matches_exhaustive_scan() {
    let mut rng = Rng(Lcg(0x1DE4));
    for palette in palettes(&mut rng) {
      let entries = entries(&mut rng, &palette);
      let expected: Vec<_> = entries
        .iter()
        .map(|e| {
          (
            reference(&palette, e.color, e.color.a),
            reference(&palette, e.color, 0).1,
          )
        })
        .collect();
      let error: u128 = entries
        .iter()
        .zip(&expected)
        .map(|(e, x)| e.count as u128 * x.0.1 as u128)
        .sum();
      for_each_level(|level| {
        let set = EntrySet::new(&entries);
        let (index, sum) = set.remap(&entries, &palette);
        let distances = set.distances(&palette);
        for (i, ((guarded, _), distance)) in expected.iter().enumerate() {
          let c = entries[i].color;
          assert_eq!(index[i] as usize, *guarded, "{level:?} {c:?} {palette:?}");
          assert_eq!(distances[i], *distance, "{level:?} {c:?} {palette:?}");
        }
        assert_eq!(sum, error, "{level:?}");
      });
    }
  }

  /// The incremental state after any sequence of palettes equals one computed from scratch.
  #[test]
  fn cluster_moments_match_direct_sums() {
    let mut rng = Rng(Lcg(0xC1_05));
    for mut palette in palettes(&mut rng) {
      let entries = entries(&mut rng, &palette);
      let set = EntrySet::new(&entries);
      let mut clusters = Clusters::new(&set, &entries);
      for step in 0..8 {
        clusters.assign(&palette);
        let mut expected = vec![Moments::default(); palette.len()];
        let mut members = vec![Vec::new(); palette.len()];
        for (at, e) in entries.iter().enumerate() {
          let (i, d) = reference(&palette, e.color, 0);
          let (lab, m) = (lab_of(e.color), &mut expected[i]);
          for (sum, c) in m.lab.iter_mut().zip([lab.l, lab.a, lab.b]) {
            *sum += e.count * c as u64;
          }
          m.alpha += e.count * e.color.a as u64;
          m.weight += e.count;
          m.sse += e.count * d;
          members[i].push(at);
        }
        for (i, want) in expected.iter().enumerate() {
          let got = clusters.moments(i);
          assert_eq!(got.lab, want.lab, "step {step} cluster {i} {palette:?}");
          assert_eq!(got.alpha, want.alpha, "step {step} cluster {i}");
          assert_eq!(got.weight, want.weight, "step {step} cluster {i}");
          assert_eq!(got.sse, want.sse, "step {step} cluster {i} {palette:?}");
          let mut seen = Vec::new();
          clusters.for_members(i, |lab, alpha, weight, at| {
            let e = &entries[at];
            assert_eq!((lab, alpha, weight), (lab_of(e.color), e.color.a, e.count));
            seen.push(at);
          });
          seen.sort_unstable();
          assert_eq!(seen, members[i], "step {step} cluster {i}");
        }
        let objective: u128 = expected.iter().map(|m| m.sse as u128).sum();
        assert_eq!(clusters.objective(), objective, "step {step}");

        // Move many entries, one or none (sometimes across the opaque/translucent line), and
        // change the palette size on the way. `assign` only revisits what a change affects.
        for _ in 0..[1 + palette.len() / 4, 1, 0][step % 3] {
          let i = rng.below(palette.len() as u64) as usize;
          let a = if rng.below(4) == 0 {
            rng.byte()
          } else {
            palette[i].a
          };
          palette[i] = rng.jitter(palette[i], 12, a);
        }
        if step == 2 && palette.len() > 1 {
          palette.pop();
        }
        if step == 5 && palette.len() < 256 {
          palette.push(RGBA8::new(rng.byte(), rng.byte(), rng.byte(), 255));
        }
      }
    }
  }

  /// The dither's queries: any target against any guard alpha, repeated so that the memo and
  /// the lazily built cubes are hit as well as filled.
  #[test]
  fn grid_matches_exhaustive_scan() {
    let mut rng = Rng(Lcg(0x94_1D));
    for palette in palettes(&mut rng) {
      let mut queries: Vec<(RGBA8, u8)> = (0..300)
        .map(|i| {
          let near = palette[rng.below(palette.len() as u64) as usize];
          let a = [255, 255, rng.byte(), near.a][i % 4];
          let want = rng.jitter(near, [5, 60, 256][i % 3], a);
          (want, [want.a, 255, rng.byte()][i / 4 % 3])
        })
        .collect();
      queries.extend([
        (RGBA8::new(0, 0, 0, 255), 255),
        (RGBA8::new(0, 0, 1, 255), 255),
      ]);
      let expected: Vec<usize> = queries
        .iter()
        .map(|&(want, guard)| reference(&palette, want, guard).0)
        .collect();
      let index = PaletteIndex::new(&palette);
      for_each_level(|level| {
        let mut grid = NearestGrid::new(&index);
        for round in 0..2 {
          for (&(want, guard), &expected) in queries.iter().zip(&expected) {
            assert_eq!(
              grid.nearest(want, guard),
              expected,
              "{level:?} round {round} {want:?} guard {guard} {palette:?}"
            );
          }
        }
      });
    }
  }
}
