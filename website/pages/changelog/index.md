---
title: 'Changelog'
---

# @napi-rs/image

## [@napi-rs/image@1.16.1](https://github.com/Brooooooklyn/Image/releases/tag/%40napi-rs/image%401.16.1)

12/8/2026

**Full Changelog**: [https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.16.0...@napi-rs/image@1.16.1](https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.16.0...@napi-rs/image@1.16.1)

## [@napi-rs/image@1.16.0](https://github.com/Brooooooklyn/Image/releases/tag/%40napi-rs/image%401.16.0)

10/27/2026

**Full Changelog**: [https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.15.0...@napi-rs/image@1.16.0](https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.15.0...@napi-rs/image@1.16.0)

## [@napi-rs/image@1.15.0](https://github.com/Brooooooklyn/Image/releases/tag/%40napi-rs/image%401.15.0)

9/17/2026

## What's Changed
* chore: bump up @napi-rs/image-wasm32-wasi version to v1.14.0 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/222
* feat(transformer): add composite() with sharp blend modes, gravity, tiling (#138) by [@Brooooooklyn](https://github.com/Brooooooklyn) in https://github.com/Brooooooklyn/Image/pull/223
* chore: bump up all non-major dependencies to v4.3.2 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/224
* fix(playground): accept SVG input by [@Brooooooklyn](https://github.com/Brooooooklyn) in https://github.com/Brooooooklyn/Image/pull/225
* chore: bump up actions/checkout action to v7 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/228
* chore: bump up all non-major dependencies to v0.10.1 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/226
* chore: bump up all non-major dependencies to v0.10.4 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/229
* chore: bump up electron version to v43 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/227
* chore: bump up all non-major dependencies to v0.10.5 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/230
* chore: bump up all non-major dependencies to v0.10.8 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/231
* chore: bump up all non-major dependencies by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/232
* chore: bump up @napi-rs/cli version to v3.7.3 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/234
* chore: bump up typescript version to v7 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/233
* chore: bump up actions/setup-node action to v7 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/236
* chore: bump up debian Docker tag to bullseye-20260713 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/235
* chore: bump up all non-major dependencies to v4.3.3 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/237
* chore: bump up @napi-rs/cli version to v3.7.4 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/238
* chore: upgrade @napi-rs/cli to 3.8.3 by [@Brooooooklyn](https://github.com/Brooooooklyn) in https://github.com/Brooooooklyn/Image/pull/243
* chore: bump up chalk version to v6 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/239
* chore: bump up all non-major dependencies by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/240
* chore: bump up CodSpeedHQ/action action to v5 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/241
* chore: bump up lerna version to v10 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/242
* chore: bump up electron version to v44 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/245
* chore: bump up all non-major dependencies by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/244
* chore: bump up cmake version to v4 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/247
* perf(quantize): ~1.5-2x faster quantizer + Oklab/Ostromoukhov quality pass, SIMD verified on x86/ARM by [@Brooooooklyn](https://github.com/Brooooooklyn) in https://github.com/Brooooooklyn/Image/pull/249
* chore: bump up @napi-rs/cli version to v3.10.3 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/248


**Full Changelog**: [https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.14.0...@napi-rs/image@1.15.0](https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.14.0...@napi-rs/image@1.15.0)

## [@napi-rs/image@1.14.0](https://github.com/Brooooooklyn/Image/releases/tag/%40napi-rs/image%401.14.0)

6/26/2026

## Highlights

### 🖼️ Native HEIC on macOS and Windows
This release adds native HEIC decode/encode on **both** macOS (Apple ImageIO, #214) and Windows (WIC, #221) — using each OS's built-in codec. No bundled HEVC codec, so zero added license or patent-pool exposure. Note: the Windows backend is 8-bit, opaque-only, and exposes a Lossless mode.

### 🎚️ `opacity(factor)` transformer
New `opacity(factor)` scales the alpha channel by a factor, making whole-image transparency adjustments a one-liner (#42).

### 🧭 SVG fixes
- SVG content now scales to fill the upscaled raster instead of leaving padding (#159).
- `metadata()` now reflects pending transforms, and the SVG format reports as `"svg"` (#158).

## What's Changed
* chore: bump up all non-major dependencies by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/213
* feat(heic): macOS-native HEIC decode + encode via Apple ImageIO by [@Brooooooklyn](https://github.com/Brooooooklyn) in https://github.com/Brooooooklyn/Image/pull/214
* fix(svg): scale SVG content to fill the upscaled raster (#159) by [@Brooooooklyn](https://github.com/Brooooooklyn) in https://github.com/Brooooooklyn/Image/pull/215
* chore: bump up Rust crate criterion to v5 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/216
* fix(transformer): metadata() reflects pending transforms; SVG format "svg" (#158) by [@Brooooooklyn](https://github.com/Brooooooklyn) in https://github.com/Brooooooklyn/Image/pull/218
* chore: bump up actions/cache action to v6 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/217
* chore: bump up all non-major dependencies by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/219
* feat(transformer): add opacity(factor) to scale the alpha channel (#42) by [@Brooooooklyn](https://github.com/Brooooooklyn) in https://github.com/Brooooooklyn/Image/pull/220
* feat(heic): Windows WIC backend for HEIC decode/encode by [@Brooooooklyn](https://github.com/Brooooooklyn) in https://github.com/Brooooooklyn/Image/pull/221


**Full Changelog**: [https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.13.0...@napi-rs/image@1.14.0](https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.13.0...@napi-rs/image@1.14.0)


## [@napi-rs/image@1.13.0](https://github.com/Brooooooklyn/Image/releases/tag/%40napi-rs/image%401.13.0)

6/22/2026

## What's Changed
* feat(website): migrate to Void + editorial/technical redesign by [@Brooooooklyn](https://github.com/Brooooooklyn) in https://github.com/Brooooooklyn/Image/pull/202
* chore: bump up buffer version to v6 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/203
* feat(website): OG image redesign — warm-dark/rust + browser/WASM by [@Brooooooklyn](https://github.com/Brooooooklyn) in https://github.com/Brooooooklyn/Image/pull/204
* chore: bump up actions/checkout action to v7 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/205
* fix: `detect_gamma_from_png_info()` by [@tobynguyen27](https://github.com/tobynguyen27) in https://github.com/Brooooooklyn/Image/pull/207
* feat(png): clean-room MIT pngQuantize, drop GPL imagequant by [@Brooooooklyn](https://github.com/Brooooooklyn) in https://github.com/Brooooooklyn/Image/pull/208
* perf(binding): runtime-dispatched 4-lane SIMD for the pngQuantize nearest-palette argmin by [@Brooooooklyn](https://github.com/Brooooooklyn) in https://github.com/Brooooooklyn/Image/pull/211
* docs: pngQuantize research & implementation history by [@Brooooooklyn](https://github.com/Brooooooklyn) in https://github.com/Brooooooklyn/Image/pull/212

## New Contributors
* [@tobynguyen27](https://github.com/tobynguyen27) made their first contribution in https://github.com/Brooooooklyn/Image/pull/207

**Full Changelog**: [https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.12.1...@napi-rs/image@1.13.0](https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.12.1...@napi-rs/image@1.13.0)

## [@napi-rs/image@1.12.1](https://github.com/Brooooooklyn/Image/releases/tag/%40napi-rs/image%401.12.1)

6/16/2026

## What's Changed
* chore: bump up cross-platform-actions/action action to v0.31.0 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/173
* chore: bump up actions/cache action to v5 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/171
* chore: bump up GitHub Artifact Actions (major) by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/172
* chore: bump up cross-platform-actions/action action to v0.32.0 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/174
* chore: bump up Rust crate resvg to 0.46 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/175
* chore: bump up electron version to v40 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/177
* chore: bump up Rust crate fast_image_resize to v6 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/176
* chore: bump up Rust crate resvg to 0.47 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/178
* chore: bump up ava version to v7 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/180
* chore: bump up GitHub Artifact Actions (major) by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/179
* chore: bump up docker/setup-qemu-action action to v4 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/181
* chore: bump up electron version to v41 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/182
* chore: bump up Yarn to v4.13.0 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/183
* chore: bump up typescript version to v6 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/184
* chore: bump up debian Docker tag to bullseye-20260316 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/185
* chore: bump up debian Docker tag to bullseye-20260406 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/186
* chore: bump up cross-platform-actions/action action to v1 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/187
* ci: upgrade Node.js to 24 and Zig to 0.16.0 in CI by [@Brooooooklyn](https://github.com/Brooooooklyn) in https://github.com/Brooooooklyn/Image/pull/189
* chore: bump up Yarn to v4.14.0 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/188
* chore: bump up Yarn to v4.14.1 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/190
* chore: bump up debian Docker tag to bullseye-20260421 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/191
* chore: bump up ava version to v8 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/192
* chore: bump up @napi-rs/canvas version to v1 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/193
* chore: bump up electron version to v42 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/194
* chore: bump up debian Docker tag to bullseye-20260505 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/195
* chore: bump up cross-platform-actions/action action to v1.1.0 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/196
* fix: correct swapped EXIF orientation rotations (#199) by [@Brooooooklyn](https://github.com/Brooooooklyn) in https://github.com/Brooooooklyn/Image/pull/200
* chore: bump up all non-major dependencies by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/198
* chore: bump up npm-run-all2 version to v9 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/197
* fix(wasm): rebuild against emnapi 1.11.1 + 16MB stack so threaded codecs work in browser by [@Brooooooklyn](https://github.com/Brooooooklyn) in https://github.com/Brooooooklyn/Image/pull/201


**Full Changelog**: [https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.12.0...@napi-rs/image@1.12.1](https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.12.0...@napi-rs/image@1.12.1)

## [@napi-rs/image@1.12.0](https://github.com/Brooooooklyn/Image/releases/tag/%40napi-rs/image%401.12.0)

12/8/2025

## What's Changed
* ci: npm trusted publisher by [@Brooooooklyn](https://github.com/Brooooooklyn) in https://github.com/Brooooooklyn/Image/pull/145
* chore: bump up actions/checkout action to v5 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/146
* fix: webp build by [@Brooooooklyn](https://github.com/Brooooooklyn) in https://github.com/Brooooooklyn/Image/pull/147
* chore: bump up Yarn to v4.9.3 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/149
* chore: bump up Yarn to v4.9.4 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/150
* feat(png): add automatic gamma detection from PNG metadata for color-accurate quantization by [@Copilot](https://github.com/Copilot) in https://github.com/Brooooooklyn/Image/pull/152
* chore: bump up electron version to v38 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/154
* chore(website): fix links to unoptimized images by [@styfle](https://github.com/styfle) in https://github.com/Brooooooklyn/Image/pull/156
* Fix typo in /docs/index.mdx by [@aervxa](https://github.com/aervxa) in https://github.com/Brooooooklyn/Image/pull/161
* chore: bump up all non-major dependencies by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/153
* chore: bump up GitHub Artifact Actions (major) by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/163
* chore: bump up actions/setup-node action to v6 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/160
* chore: bump up actions/checkout action to v6 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/167
* chore: bump up lerna version to v9 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/157
* build: disable avx512 for Linux musl x86_64 by [@Brooooooklyn](https://github.com/Brooooooklyn) in https://github.com/Brooooooklyn/Image/pull/169
* chore: bump up electron version to v39 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/164
* chore: bump up node version to v24 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/166
* chore: bump up Rust crate oxipng to v10 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/168
* chore: upgrade all deps by [@Brooooooklyn](https://github.com/Brooooooklyn) in https://github.com/Brooooooklyn/Image/pull/170

## New Contributors
* [@Copilot](https://github.com/Copilot) made their first contribution in https://github.com/Brooooooklyn/Image/pull/152
* [@styfle](https://github.com/styfle) made their first contribution in https://github.com/Brooooooklyn/Image/pull/156
* [@aervxa](https://github.com/aervxa) made their first contribution in https://github.com/Brooooooklyn/Image/pull/161

**Full Changelog**: [https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.11.2...@napi-rs/image@1.12.0](https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.11.2...@napi-rs/image@1.12.0)

## [@napi-rs/image@1.11.2](https://github.com/Brooooooklyn/Image/releases/tag/%40napi-rs/image%401.11.2)

8/9/2025

## What's Changed
* chore: bump up actions/download-artifact action to v5 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/144
* chore: bump up Rust crate libwebp-sys to 0.13 by @renovate[bot] in https://github.com/Brooooooklyn/Image/pull/143


**Full Changelog**: [https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.11.1...@napi-rs/image@1.11.2](https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.11.1...@napi-rs/image@1.11.2)

## [@napi-rs/image@1.11.1](https://github.com/Brooooooklyn/Image/releases/tag/%40napi-rs/image%401.11.1)

7/25/2025

## What's Changed
* ci: upgrade wasi-sdk to v25 by [@Brooooooklyn](https://github.com/Brooooooklyn) in https://github.com/Brooooooklyn/Image/pull/139
* chore: upgrade to NAPI-RS 3.0 stable by [@Brooooooklyn](https://github.com/Brooooooklyn) in https://github.com/Brooooooklyn/Image/pull/142


**Full Changelog**: [https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.11.0...@napi-rs/image@1.11.1](https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.11.0...@napi-rs/image@1.11.1)

## [@napi-rs/image@1.11.0](https://github.com/Brooooooklyn/Image/releases/tag/%40napi-rs/image%401.11.0)

7/7/2025

## What's Changed
* feat: metadataSync by [@vsn4ik](https://github.com/vsn4ik) in https://github.com/Brooooooklyn/Image/pull/137

## New Contributors
* [@vsn4ik](https://github.com/vsn4ik) made their first contribution in https://github.com/Brooooooklyn/Image/pull/137

**Full Changelog**: [https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.10.0...@napi-rs/image@1.11.0](https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.10.0...@napi-rs/image@1.11.0)

## [@napi-rs/image@1.10.0](https://github.com/Brooooooklyn/Image/releases/tag/%40napi-rs/image%401.10.0)

6/28/2025

## What's Changed

### Add aarch64-pc-windows-msvc target

* feat: upgrade all deps by [@Brooooooklyn](https://github.com/Brooooooklyn) in https://github.com/Brooooooklyn/Image/pull/132
* chore(image): use slice rather than Uint8Array by [@Brooooooklyn](https://github.com/Brooooooklyn) in https://github.com/Brooooooklyn/Image/pull/134


**Full Changelog**: [https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.9.2...@napi-rs/image@1.10.0](https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.9.2...@napi-rs/image@1.10.0)

## [@napi-rs/image@1.9.2](https://github.com/Brooooooklyn/Image/releases/tag/%40napi-rs/image%401.9.2)

4/20/2024

## What's Changed
* chore: remove libdeflater patch by [@Brooooooklyn](https://github.com/Brooooooklyn) in https://github.com/Brooooooklyn/Image/pull/89
* chore: bump up Yarn to v4.1.1 by [@renovate](https://github.com/renovate) in https://github.com/Brooooooklyn/Image/pull/90
* chore: bump up electron version to v30 by [@renovate](https://github.com/renovate) in https://github.com/Brooooooklyn/Image/pull/92
* chore: bump up all non-major dependencies by [@renovate](https://github.com/renovate) in https://github.com/Brooooooklyn/Image/pull/91
* chore: bump up @napi-rs/wasm-runtime version to ^0.2.0 by [@renovate](https://github.com/renovate) in https://github.com/Brooooooklyn/Image/pull/93
* refactor: use `no-const-enum` by [@kyranet](https://github.com/kyranet) in https://github.com/Brooooooklyn/Image/pull/94

## New Contributors
* [@kyranet](https://github.com/kyranet) made their first contribution in https://github.com/Brooooooklyn/Image/pull/94

**Full Changelog**: [https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.9.1...@napi-rs/image@1.9.2](https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.9.1...@napi-rs/image@1.9.2)

## [@napi-rs/image@1.9.1](https://github.com/Brooooooklyn/Image/releases/tag/%40napi-rs/image%401.9.1)

2/22/2024

## What's Changed
* chore: bump up electron version to v29 by [@renovate](https://github.com/renovate) in https://github.com/Brooooooklyn/Image/pull/87
* fix(image): wasm fallback logic in js-binding file by [@Brooooooklyn](https://github.com/Brooooooklyn) in https://github.com/Brooooooklyn/Image/pull/88


**Full Changelog**: [https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.9.0...@napi-rs/image@1.9.1](https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.9.0...@napi-rs/image@1.9.1)

## [@napi-rs/image@1.9.0](https://github.com/Brooooooklyn/Image/releases/tag/%40napi-rs/image%401.9.0)

2/19/2024

## What's Changed
* docs: update examples and site by [@Brooooooklyn](https://github.com/Brooooooklyn) in https://github.com/Brooooooklyn/Image/pull/85
* feat: upgrade resvg by [@Brooooooklyn](https://github.com/Brooooooklyn) in https://github.com/Brooooooklyn/Image/pull/86


**Full Changelog**: [https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.8.0...@napi-rs/image@1.9.0](https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.8.0...@napi-rs/image@1.9.0)

## [@napi-rs/image@1.8.0](https://github.com/Brooooooklyn/Image/releases/tag/%40napi-rs/image%401.8.0)

2/14/2024

## What's Changed
* chore: bump up all non-major dependencies by [@renovate](https://github.com/renovate) in https://github.com/Brooooooklyn/Image/pull/66
* chore: upgrade dependencies and CI template by [@Brooooooklyn](https://github.com/Brooooooklyn) in https://github.com/Brooooooklyn/Image/pull/73
* chore: Replace npm-run-all version with npm-run-all2 ^5.0.0 by [@renovate](https://github.com/renovate) in https://github.com/Brooooooklyn/Image/pull/80
* chore: bump up npm-run-all2 version to v6 by [@renovate](https://github.com/renovate) in https://github.com/Brooooooklyn/Image/pull/82
* feat: add wasm build by [@Brooooooklyn](https://github.com/Brooooooklyn) in https://github.com/Brooooooklyn/Image/pull/81


**Full Changelog**: [https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.7.0...@napi-rs/image@1.8.0](https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.7.0...@napi-rs/image@1.8.0)

## [@napi-rs/image@1.7.0](https://github.com/Brooooooklyn/Image/releases/tag/%40napi-rs/image%401.7.0)

9/27/2023

## 🚨Security update for CVE-2023-4863 
- https://github.com/advisories/GHSA-j7hp-h8jx-5ppr
- https://blog.isosceles.com/the-webp-0day/

## What's Changed
* feat: upgrade dependencies by [@Brooooooklyn](https://github.com/Brooooooklyn) in https://github.com/Brooooooklyn/Image/pull/50
* chore: bump up electron version to v26 by [@renovate](https://github.com/renovate) in https://github.com/Brooooooklyn/Image/pull/58
* chore: bump up Yarn to v3.6.2 by [@renovate](https://github.com/renovate) in https://github.com/Brooooooklyn/Image/pull/59
* chore: bump up Yarn to v3.6.3 by [@renovate](https://github.com/renovate) in https://github.com/Brooooooklyn/Image/pull/60
* chore: bump up actions/checkout action to v4 by [@renovate](https://github.com/renovate) in https://github.com/Brooooooklyn/Image/pull/62
* chore: bump up docker/setup-qemu-action action to v3 by [@renovate](https://github.com/renovate) in https://github.com/Brooooooklyn/Image/pull/63
* chore: bump up Rust crate mozjpeg-sys to v2 by [@renovate](https://github.com/renovate) in https://github.com/Brooooooklyn/Image/pull/61
* chore: upgrade dependencies by [@Brooooooklyn](https://github.com/Brooooooklyn) in https://github.com/Brooooooklyn/Image/pull/64

## New Contributors
* [@renovate](https://github.com/renovate) made their first contribution in https://github.com/Brooooooklyn/Image/pull/58

**Full Changelog**: [https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.6.1...@napi-rs/image@1.7.0](https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.6.1...@napi-rs/image@1.7.0)

## [@napi-rs/image@1.6.1](https://github.com/Brooooooklyn/Image/releases/tag/%40napi-rs/image%401.6.1)

3/12/2023

## What's Changed
* chore: bump Nextra to 2.2.16 by [@liby](https://github.com/liby) in https://github.com/Brooooooklyn/Image/pull/45
* docs: improve changelog parser by [@liby](https://github.com/liby) in https://github.com/Brooooooklyn/Image/pull/46
* fix(docs): typo correction by [@ggallon](https://github.com/ggallon) in https://github.com/Brooooooklyn/Image/pull/47
* perf(image): lazy load fontdb Database by [@Brooooooklyn](https://github.com/Brooooooklyn) in https://github.com/Brooooooklyn/Image/pull/49

## New Contributors
* [@ggallon](https://github.com/ggallon) made their first contribution in https://github.com/Brooooooklyn/Image/pull/47

**Full Changelog**: [https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.6.0...@napi-rs/image@1.6.1](https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.6.0...@napi-rs/image@1.6.1)

## [@napi-rs/image@1.6.0](https://github.com/Brooooooklyn/Image/releases/tag/%40napi-rs/image%401.6.0)

2/27/2023

## What's Changed
* change Buffer to Uint8Array in fromRgbaPixels by [@KhafraDev](https://github.com/KhafraDev) in https://github.com/Brooooooklyn/Image/pull/41
* feat(image): support Transformer from SVG by [@liby](https://github.com/liby) in https://github.com/Brooooooklyn/Image/pull/44

## New Contributors
* [@KhafraDev](https://github.com/KhafraDev) made their first contribution in https://github.com/Brooooooklyn/Image/pull/41

**Full Changelog**: [https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.5.1...@napi-rs/image@1.6.0](https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.5.1...@napi-rs/image@1.6.0)

## [@napi-rs/image@1.5.1](https://github.com/Brooooooklyn/Image/releases/tag/%40napi-rs/image%401.5.1)

1/29/2023

## [1.5.1](https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.5.0...@napi-rs/image@1.5.1) (2023-01-29)


### Bug Fixes

* **image:** update napi to fix electron create Buffer issues ([#39](https://github.com/Brooooooklyn/Image/issues/39)) ([e710222](https://github.com/Brooooooklyn/Image/commit/e7102224d67e390e0f897aea21a8da375676479d))





## [@napi-rs/image@1.5.0](https://github.com/Brooooooklyn/Image/releases/tag/%40napi-rs/image%401.5.0)

1/16/2023

## Core updates

### Fast Resize
Powered by https://github.com/Cykooz/fast_image_resize

**Performance**
#### x86_64 (AVX2)

```
OS:  Windows 11 x86_64
Kernel: 10.0.22621
CPU: AMD Ryzen 9 5950X (32) @ 3.400GHz
Memory: 2535MiB / 32055MiB
```

```
sharp resize: 415.966ms
@napi-rs/image resize: 529.884ms
fast resize: 316.731ms
```

#### ARM64 (NEON)

```
OS: macOS 13.1 22C65 arm64
Host: MacBookPro18,2
Kernel: 22.2.0
CPU: Apple M1 Max
Memory: 8915MiB / 65536MiB
```

```
sharp resize: 616.549ms
@napi-rs/image resize: 525.776ms
fast resize: 431.185ms
```

```js
const output = await new Transformer(NASA).fastResize({
  width: 1024,
  filter: FastResizeFilter.Lanczos3,
}).png()
```

We are keeping the `resize` API because the `ResizeFilter` algorithm is different between the `fast_image_resize` and `image` crates.

### overlay
```js
writeFileSync(
  'output-overlay-png.png',
  await new Transformer(PNG).overlay(PNG, 200, 200).png()
)
```

![image](https://user-images.githubusercontent.com/3468483/212720571-b8fa3a6e-e9a9-44b3-b80f-b765f09d2ce3.png)


## What's Changed
* chore: add issue form templates by [@liby](https://github.com/liby) in https://github.com/Brooooooklyn/Image/pull/32
* feat(image): implement `overlay` by [@liby](https://github.com/liby) in https://github.com/Brooooooklyn/Image/pull/33
* feat(image): provide fast resize method by [@Brooooooklyn](https://github.com/Brooooooklyn) in https://github.com/Brooooooklyn/Image/pull/34
* perf(image): make overlay lazy by [@Brooooooklyn](https://github.com/Brooooooklyn) in https://github.com/Brooooooklyn/Image/pull/35

## New Contributors
* [@liby](https://github.com/liby) made their first contribution in https://github.com/Brooooooklyn/Image/pull/32

**Full Changelog**: [https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.4.4...@napi-rs/image@1.5.0](https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.4.4...@napi-rs/image@1.5.0)

## [@napi-rs/image@1.4.4](https://github.com/Brooooooklyn/Image/releases/tag/%40napi-rs/image%401.4.4)

1/3/2023

## What's Changed
* chore(image): fix android build by [@Brooooooklyn](https://github.com/Brooooooklyn) in https://github.com/Brooooooklyn/Image/pull/30


**Full Changelog**: [https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.4.3...@napi-rs/image@1.4.4](https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.4.3...@napi-rs/image@1.4.4)

## [@napi-rs/image@1.4.3](https://github.com/Brooooooklyn/Image/releases/tag/%40napi-rs/image%401.4.3)

1/3/2023

## What's Changed
* Update oxipng by [@Brooooooklyn](https://github.com/Brooooooklyn) in https://github.com/Brooooooklyn/Image/pull/29


**Full Changelog**: [https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.4.2...@napi-rs/image@1.4.3](https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.4.2...@napi-rs/image@1.4.3)

## [@napi-rs/image@1.4.2](https://github.com/Brooooooklyn/Image/releases/tag/%40napi-rs/image%401.4.2)

12/20/2022

## [1.4.2](https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.4.1...@napi-rs/image@1.4.2) (2022-12-20)


### Bug Fixes

* **binding:** early return when input images are optimized ([#28](https://github.com/Brooooooklyn/Image/issues/28)) ([b695642](https://github.com/Brooooooklyn/Image/commit/b695642560e5aa43741e6a166119aa7b6d55145f))





## [@napi-rs/image@1.4.1](https://github.com/Brooooooklyn/Image/releases/tag/%40napi-rs/image%401.4.1)

10/7/2022

## [1.4.1](https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.4.0...@napi-rs/image@1.4.1) (2022-10-07)

**Note:** Version bump only for package @napi-rs/image





## [@napi-rs/image@1.4.0](https://github.com/Brooooooklyn/Image/releases/tag/%40napi-rs/image%401.4.0)

8/23/2022

# [1.4.0](https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.3.0...@napi-rs/image@1.4.0) (2022-08-23)


### Features

* **image:** upgrade libwebp to 0.7 ([#22](https://github.com/Brooooooklyn/Image/issues/22)) ([d3cde1c](https://github.com/Brooooooklyn/Image/commit/d3cde1c0e22bbd2b0e42ce604dcc668b6e364eb7))





## [@napi-rs/image@1.3.0](https://github.com/Brooooooklyn/Image/releases/tag/%40napi-rs/image%401.3.0)

5/18/2022

# [1.3.0](https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.2.0...@napi-rs/image@1.3.0) (2022-05-18)


### Features

* **image:** implement rawPixels and rawPixelsSync ([43e3938](https://github.com/Brooooooklyn/Image/commit/43e393860029cd3668aabf4d4362f8048faf4a6b))





## [@napi-rs/image@1.2.0](https://github.com/Brooooooklyn/Image/releases/tag/%40napi-rs/image%401.2.0)

5/2/2022

# [1.2.0](https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.1.2...@napi-rs/image@1.2.0) (2022-05-02)


### Features

* **image:** implement crop ([8bccc89](https://github.com/Brooooooklyn/Image/commit/8bccc89f54ede29897e156c01ce024ce9f13143b))
* **image:** support decode avif and webp ([#18](https://github.com/Brooooooklyn/Image/issues/18)) ([2813560](https://github.com/Brooooooklyn/Image/commit/2813560b9240c143d2c62fbea48d08918a9556af))





## [@napi-rs/image@1.1.2](https://github.com/Brooooooklyn/Image/releases/tag/%40napi-rs/image%401.1.2)

4/22/2022

## [1.1.2](https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.1.1...@napi-rs/image@1.1.2) (2022-04-22)


### Bug Fixes

* **image:** manipulate image has no effect ([e224c25](https://github.com/Brooooooklyn/Image/commit/e224c259d709bba704549ca34fa7851da41a6a3d))
* **image:** webp encode LumaA8 and Luma8 ([2473680](https://github.com/Brooooooklyn/Image/commit/24736809eaa38237bd618b5860b12ae0ebe91bd6))





## [@napi-rs/image@1.1.1](https://github.com/Brooooooklyn/Image/releases/tag/%40napi-rs/image%401.1.1)

4/21/2022

## [1.1.1](https://github.com/Brooooooklyn/Image/compare/@napi-rs/image@1.1.0...@napi-rs/image@1.1.1) (2022-04-21)


### Bug Fixes

* **binding:** resize options and jpeg compress implementation ([b23c53b](https://github.com/Brooooooklyn/Image/commit/b23c53bf1085ef16b345a995fe130144dcf16a8f))





## [@napi-rs/image@1.1.0](https://github.com/Brooooooklyn/Image/releases/tag/%40napi-rs/image%401.1.0)

4/19/2022

# 1.1.0 (2022-04-19)


### Features

* async Transformer class ([#9](https://github.com/Brooooooklyn/Image/issues/9)) ([7cd00d4](https://github.com/Brooooooklyn/Image/commit/7cd00d41814fb4a683c8b26762bbea558ebb87e2))
* **image:** implement png_quantize ([66f5e0f](https://github.com/Brooooooklyn/Image/commit/66f5e0f2ef1e8c692c87963f63994e030203cf14))
* **image:** implement svg_min ([5b916b3](https://github.com/Brooooooklyn/Image/commit/5b916b3c3cb93582eb0cbfccdf6a14e2d4deea65))
* **image:** support more operations on Transformer ([af8ed99](https://github.com/Brooooooklyn/Image/commit/af8ed994b74a3c8493bd5597b490ac636574c8a2))
* **image:** support Transformer from raw rgba pixels ([8d49a8c](https://github.com/Brooooooklyn/Image/commit/8d49a8c4d3e5e04f0c9ff66a07a1620d01241d67))
* support avif ([81fc73a](https://github.com/Brooooooklyn/Image/commit/81fc73a7ec3632160fbf17264ff7ec9306c08710))
* support webp ([e90ecdc](https://github.com/Brooooooklyn/Image/commit/e90ecdc4b97630a390982e5420790390891ade7c))
* transform into monorepo ([#3](https://github.com/Brooooooklyn/Image/issues/3)) ([d0de72e](https://github.com/Brooooooklyn/Image/commit/d0de72e2a884476878f49539c8bf4e85a7e1b2d1))




