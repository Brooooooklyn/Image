#![deny(clippy::all)]

// The `#[napi]` addon modules are gated behind the default-on `binding` feature so
// the CodSpeed bench can build the quantizer core with `--no-default-features` and
// link ZERO `napi_*` symbols (those are undefined outside Node; the CodSpeed runner
// executes under Valgrind, which binds eagerly and would abort on them otherwise).
// `binding` is in the crate's default features, so the shipped addon is unchanged.
#[cfg(feature = "binding")]
pub mod avif;
#[cfg(feature = "binding")]
mod fast_resize;
#[cfg(feature = "binding")]
pub mod heic;
#[cfg(feature = "binding")]
pub mod jpeg;
// JPEG XL input (decode only) via the pure-Rust `jxl` crate; see `jxl.rs`.
#[cfg(feature = "binding")]
mod jxl;
// PQ/HLG to SDR sRGB for `jxl.rs`, with its SIMD kernels. Its own `jxl_hdr` feature (pure Rust,
// no napi) so the x86_64 and ASan `cargo test --no-default-features` jobs can run its
// kernel==scalar tests; without `binding` nothing outside the tests calls it.
#[cfg(feature = "jxl_hdr")]
#[cfg_attr(not(feature = "binding"), allow(dead_code))]
mod jxl_hdr;
// P3: deterministic fixed-point sRGB->Oklab + Euclidean Oklab distance, wired
// into the quantizer's perceptual color ASSIGNMENT metric (`pdist` in
// `quantize.rs`).
mod lab;
#[cfg(feature = "binding")]
pub mod png;
mod quantize;
// Runtime SIMD dispatch for the quantizer's hot loops. Not behind `binding` (same as
// `quantize`/`lab`) so the `--no-default-features` bench core links it. Every level runs the
// same source, so the output is byte-identical.
mod quantize_simd;
/// Quantizer core, re-exported solely for the `benches/` CodSpeed micro-benchmarks
/// (`benches/quantize.rs`). These names are not part of the addon's public API and
/// may change without notice; nothing in the shipped JS surface depends on them.
#[doc(hidden)]
pub use quantize::{QuantizeConfig, QuantizeOutput, quantize_rgba};
#[cfg(feature = "binding")]
mod resize;
#[cfg(feature = "binding")]
mod svg;
#[cfg(feature = "binding")]
pub mod transformer;
#[cfg(feature = "binding")]
mod utils;
#[cfg(feature = "binding")]
mod webp;
