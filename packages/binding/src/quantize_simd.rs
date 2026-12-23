//! Runtime SIMD dispatch for the quantizer's hot loops.
//!
//! The loops themselves are ordinary safe Rust over fixed-size lane arrays, written for the
//! autovectorizer (`quantize/index.rs`, `quantize/cut.rs`, `quantize/histogram.rs`, and the
//! dither in `quantize.rs`). [`multiversion!`] compiles such a body once per x86-64 feature
//! level and picks the best one at run time. The speed of the quantizer comes mostly from
//! doing less work, so one body per loop replaces a hand-written kernel per instruction set.
//!
//! # Determinism is SACRED
//!
//! The encoded PNG must stay **byte-identical** across x86_64 / aarch64 / wasm32 and
//! run-to-run. Every level runs the same source, so only the choice of instructions differs:
//! integer lanes are exact, and `f32`/`f64` lanes execute the same IEEE-754 operations in the
//! same order (Rust neither reorders float arithmetic nor contracts `a * b + c`).
//! `every_simd_level_produces_the_same_output` is the gate.
//!
//! # Never panic
//!
//! A `#[target_feature]` copy is ONLY ever reached through [`detect`], which gates on
//! `is_x86_feature_detected!`. A host lacking the feature takes the baseline copy, so no
//! illegal instruction can execute — but this holds ONLY because the distributed builds are
//! not compiled with a static `+avx2`/`+sse4.1` floor: `is_x86_feature_detected!`
//! short-circuits on `cfg!(target_feature)` (std_detect), so a static floor would fold the
//! probe to a compile-time `true` and run that copy unconditionally — SIGILL on a host that
//! lacks it. Keep those floors out of `.cargo/config.toml` for distributed x86_64 targets
//! (see the note there). The `IMAGE_QUANTIZE_SCALAR=1` escape hatch (and the test-only
//! thread-local override) force the baseline copy to prove the fallback.

use std::sync::OnceLock;

/// Instruction-set level a [`multiversion!`] body runs at.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SimdLevel {
  /// The compile target's own baseline: SSE2 on x86-64, NEON on aarch64 (mandatory there)
  /// and, through `.cargo/config.toml`, simd128 on wasm32 and AVX2 on i686-pc-windows-msvc.
  Baseline,
  /// Older Intel Macs and pre-Haswell servers. Adds the 32-bit lane multiply and min/max the
  /// integer loops are made of.
  #[cfg(target_arch = "x86_64")]
  Sse41,
  #[cfg(target_arch = "x86_64")]
  Avx2,
}

/// Selects the level for this host, honouring the `IMAGE_QUANTIZE_SCALAR` escape hatch and
/// (in tests) a thread-local override. Cheap — the std macro caches the feature probe and a
/// `OnceLock` the env read — but still meant to be called per pass, not per pixel.
#[inline]
pub(crate) fn detect() -> SimdLevel {
  #[cfg(test)]
  if let Some(forced) = test_override::get() {
    return forced;
  }
  if force_baseline() {
    return SimdLevel::Baseline;
  }
  #[cfg(target_arch = "x86_64")]
  {
    if std::is_x86_feature_detected!("avx2") {
      return SimdLevel::Avx2;
    }
    if std::is_x86_feature_detected!("sse4.1") {
      return SimdLevel::Sse41;
    }
  }
  SimdLevel::Baseline
}

/// Declares a function whose portable body is compiled once per x86-64 feature level and
/// picked at run time by [`detect`]. On every other architecture it is compiled once, with
/// the target's own baseline.
///
/// The body, and every helper that should run at the same level, must be
/// `#[inline(always)]`: a function LLVM leaves out of line (closures included) is compiled
/// for the baseline, whoever calls it.
macro_rules! multiversion {
  (
    $(#[$meta:meta])*
    $vis:vis fn $name:ident($($arg:ident: $ty:ty),* $(,)?) $(-> $ret:ty)? = $body:path;
  ) => {
    $(#[$meta])*
    $vis fn $name($($arg: $ty),*) $(-> $ret)? {
      #[cfg(target_arch = "x86_64")]
      {
        use $crate::quantize_simd::SimdLevel;
        #[target_feature(enable = "avx2")]
        fn avx2($($arg: $ty),*) $(-> $ret)? {
          $body($($arg),*)
        }
        #[target_feature(enable = "sse4.1")]
        fn sse41($($arg: $ty),*) $(-> $ret)? {
          $body($($arg),*)
        }
        match $crate::quantize_simd::detect() {
          // SAFETY: `detect` reports a level only when the CPU supports it.
          SimdLevel::Avx2 => return unsafe { avx2($($arg),*) },
          // SAFETY: as above.
          SimdLevel::Sse41 => return unsafe { sse41($($arg),*) },
          SimdLevel::Baseline => {}
        }
      }
      $body($($arg),*)
    }
  };
}
pub(crate) use multiversion;

/// `true` when `IMAGE_QUANTIZE_SCALAR` is set to a truthy value (`1`/`true`/`yes`). Read
/// once per process. A production escape hatch: forces the baseline code on any host, so a
/// suspected SIMD mismatch can be ruled out without a rebuild.
fn force_baseline() -> bool {
  static FORCE: OnceLock<bool> = OnceLock::new();
  *FORCE.get_or_init(|| {
    std::env::var("IMAGE_QUANTIZE_SCALAR")
      .map(|v| matches!(v.trim(), "1" | "true" | "yes"))
      .unwrap_or(false)
  })
}

/// Thread-local [`detect`] override. Only sound with a level this host supports; tests get
/// theirs from [`test_override::supported_levels`].
#[cfg(test)]
pub(crate) mod test_override {
  use super::SimdLevel;
  use std::cell::Cell;

  thread_local! {
    static OVERRIDE: Cell<Option<SimdLevel>> = const { Cell::new(None) };
  }

  pub(crate) fn get() -> Option<SimdLevel> {
    OVERRIDE.with(|c| c.get())
  }

  /// Every level this host can execute.
  pub(crate) fn supported_levels() -> Vec<SimdLevel> {
    [
      (SimdLevel::Baseline, true),
      #[cfg(target_arch = "x86_64")]
      (SimdLevel::Sse41, std::is_x86_feature_detected!("sse4.1")),
      #[cfg(target_arch = "x86_64")]
      (SimdLevel::Avx2, std::is_x86_feature_detected!("avx2")),
    ]
    .into_iter()
    .filter_map(|(level, supported)| supported.then_some(level))
    .collect()
  }

  /// Runs `f` once per [`supported_levels`], with [`super::detect`] forced to it.
  pub(crate) fn for_each_level(mut f: impl FnMut(SimdLevel)) {
    let previous = get();
    for level in supported_levels() {
      OVERRIDE.with(|c| c.set(Some(level)));
      f(level);
    }
    OVERRIDE.with(|c| c.set(previous));
  }
}
