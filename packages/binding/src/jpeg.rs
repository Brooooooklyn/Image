use std::io::Cursor;

use napi::bindgen_prelude::*;
use napi_derive::napi;

#[napi(object)]
#[derive(Default)]
pub struct JpegCompressOptions {
  /// Output quality, default is 100 (lossless)
  pub quality: Option<u32>,
  /// If true, it will use MozJPEG’s scan optimization. Makes progressive image files smaller.
  /// Default is `true`
  pub optimize_scans: Option<bool>,
}

#[napi]
pub fn compress_jpeg_sync<'env>(
  env: Env,
  input: &'env [u8],
  options: Option<JpegCompressOptions>,
) -> Result<BufferSlice<'env>> {
  let options = options.unwrap_or_default();
  let quality = options.quality.unwrap_or(100);
  if quality != 100 {
    let img =
      image::load_from_memory_with_format(input, image::ImageFormat::Jpeg).map_err(|err| {
        Error::new(
          Status::InvalidArg,
          format!("Load input jpeg image failed {err}"),
        )
      })?;
    let mut dest = Cursor::new(Vec::with_capacity(input.len()));
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut dest, quality as u8);
    encoder.encode_image(&img).map_err(|err| {
      Error::new(
        Status::GenericFailure,
        format!("Encode image from input jpeg failed {err}"),
      )
    })?;
    return BufferSlice::from_data(&env, dest.into_inner());
  }
  let (buf, outsize, de_c_info, compress_c_info) = unsafe { moz_jpeg_compress(input, &options) }?;
  unsafe {
    BufferSlice::from_external(
      &env,
      buf,
      outsize,
      (de_c_info, compress_c_info, buf),
      |_, (mut input, mut output, buf)| {
        mozjpeg_sys::jpeg_destroy_decompress(&mut input);
        mozjpeg_sys::jpeg_destroy_compress(&mut output);
        libc::free(buf as *mut std::ffi::c_void);
      },
    )
  }
}

/// Initial output-buffer size for [`OwnedMemDest`]; matches libjpeg's
/// `OUTPUT_BUF_SIZE`. Only a starting guess — [`OwnedMemDest`] doubles it on demand.
const MEM_DEST_INIT_SIZE: usize = 4096;

/// Destination manager that keeps the JPEG output buffer owned by this crate.
///
/// `jpeg_mem_dest`'s buffer cannot be freed by the caller after a mid-write error:
/// libjpeg's `empty_mem_output_buffer` frees the original buffer on the first growth
/// and the final pointer is only written back by `term_destination`, which runs on
/// the success path only. Growing the buffer here instead makes every exit path of
/// [`moz_jpeg_compress`] — including the libjpeg error unwind — unambiguous.
#[repr(C)]
struct OwnedMemDest {
  /// Must stay the first field: `jpeg_compress_struct.dest` points at it.
  mgr: mozjpeg_sys::jpeg_destination_mgr,
  buffer: *mut u8,
  capacity: usize,
  outbuffer: *mut *mut u8,
  outsize: *mut usize,
}

unsafe extern "C-unwind" fn owned_mem_dest_init(_cinfo: &mut mozjpeg_sys::jpeg_compress_struct) {
  // The buffer is pre-allocated by `create_owned_mem_dest`; nothing to do.
}

unsafe extern "C-unwind" fn owned_mem_dest_empty(
  cinfo: &mut mozjpeg_sys::jpeg_compress_struct,
) -> mozjpeg_sys::boolean {
  let state = unsafe { &mut *(cinfo.dest as *mut OwnedMemDest) };
  // The current buffer already holds every byte emitted so far, the prefix
  // copied in from the previous buffer included.
  let used = state.capacity - state.mgr.free_in_buffer;
  let new_capacity = state.capacity * 2;
  let new_buffer = unsafe { libc::malloc(new_capacity) as *mut u8 };
  if new_buffer.is_null() {
    // Same contract as libjpeg's own empty_mem_output_buffer: fail through the
    // error exit, which unwinds into `moz_jpeg_compress`'s catch_unwind.
    if let Some(error_exit) = unsafe { (&*cinfo.common.err).error_exit } {
      unsafe { error_exit(&mut cinfo.common) };
    }
    return 0;
  }
  unsafe {
    std::ptr::copy_nonoverlapping(state.buffer, new_buffer, used);
    libc::free(state.buffer as *mut libc::c_void);
  }
  state.buffer = new_buffer;
  state.capacity = new_capacity;
  state.mgr.next_output_byte = unsafe { new_buffer.add(used) };
  state.mgr.free_in_buffer = new_capacity - used;
  1
}

unsafe extern "C-unwind" fn owned_mem_dest_term(cinfo: &mut mozjpeg_sys::jpeg_compress_struct) {
  unsafe {
    let state = &mut *(cinfo.dest as *mut OwnedMemDest);
    *state.outbuffer = state.buffer;
    *state.outsize = state.capacity - state.mgr.free_in_buffer;
  }
}

/// # Safety
///
/// Returns a heap allocation the caller must `Box::from_raw` (or free via
/// [`OwnedMemDest`]'s buffer); the manager writes the final buffer pointer and
/// length through `outbuffer`/`outsize` from `term_destination`.
unsafe fn create_owned_mem_dest(
  outbuffer: *mut *mut u8,
  outsize: *mut usize,
) -> *mut OwnedMemDest {
  let buffer = unsafe { libc::malloc(MEM_DEST_INIT_SIZE) as *mut u8 };
  if buffer.is_null() {
    panic!("out of memory allocating JPEG output buffer");
  }
  Box::into_raw(Box::new(OwnedMemDest {
    mgr: mozjpeg_sys::jpeg_destination_mgr {
      next_output_byte: buffer,
      free_in_buffer: MEM_DEST_INIT_SIZE,
      init_destination: Some(owned_mem_dest_init),
      empty_output_buffer: Some(owned_mem_dest_empty),
      term_destination: Some(owned_mem_dest_term),
    },
    buffer,
    capacity: MEM_DEST_INIT_SIZE,
    outbuffer,
    outsize,
  }))
}

/// # Safety
///
/// The output buffer from `mozjpeg` is checked by V8 while converting it into Node.js Buffer.
unsafe fn moz_jpeg_compress(
  input: &[u8],
  opts: &JpegCompressOptions,
) -> Result<(
  *mut u8,
  usize,
  mozjpeg_sys::jpeg_decompress_struct,
  mozjpeg_sys::jpeg_compress_struct,
)> {
  // Hoisted out of the closure so the error path below can release whatever the
  // closure allocated before libjpeg's error exit unwound out of it.
  let mut de_c_info: mozjpeg_sys::jpeg_decompress_struct = unsafe { std::mem::zeroed() };
  let mut compress_c_info: mozjpeg_sys::jpeg_compress_struct = unsafe { std::mem::zeroed() };
  let mut err_handler = unsafe { create_error_handler() };
  let mut dest_state: *mut OwnedMemDest = std::ptr::null_mut();
  let mut buf: *mut u8 = std::ptr::null_mut();
  let mut outsize = 0usize;

  let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
    de_c_info.common.err = &mut err_handler;
    mozjpeg_sys::jpeg_create_decompress(&mut de_c_info);
    let input_buf = input;
    #[cfg(any(target_os = "windows", target_arch = "arm", target_arch = "wasm32"))]
    mozjpeg_sys::jpeg_mem_src(&mut de_c_info, input_buf.as_ptr(), input_buf.len() as u32);
    #[cfg(not(any(target_os = "windows", target_arch = "arm", target_arch = "wasm32")))]
    mozjpeg_sys::jpeg_mem_src(&mut de_c_info, input_buf.as_ptr(), input_buf.len() as u64);
    compress_c_info.optimize_coding = 1;
    compress_c_info.common.err = &mut err_handler;
    mozjpeg_sys::jpeg_create_compress(&mut compress_c_info);
    mozjpeg_sys::jpeg_read_header(&mut de_c_info, 1);
    let src_coef_arrays = mozjpeg_sys::jpeg_read_coefficients(&mut de_c_info);
    mozjpeg_sys::jpeg_copy_critical_parameters(&de_c_info, &mut compress_c_info);
    if opts.optimize_scans.unwrap_or(true) {
      mozjpeg_sys::jpeg_c_set_bool_param(
        &mut compress_c_info,
        mozjpeg_sys::J_BOOLEAN_PARAM::JBOOLEAN_OPTIMIZE_SCANS,
        1,
      );
    }
    mozjpeg_sys::jpeg_c_set_int_param(
      &mut compress_c_info,
      mozjpeg_sys::J_INT_PARAM::JINT_DC_SCAN_OPT_MODE,
      0,
    );
    dest_state = create_owned_mem_dest(&mut buf, &mut outsize);
    compress_c_info.dest = dest_state as *mut mozjpeg_sys::jpeg_destination_mgr;
    mozjpeg_sys::jpeg_write_coefficients(&mut compress_c_info, src_coef_arrays);
    mozjpeg_sys::jpeg_finish_compress(&mut compress_c_info);
    // term_destination has written the final buffer pointer/length back through
    // `buf`/`outsize`; the manager struct itself is no longer reachable once the
    // closure ends. `compress_c_info.dest` dangles from here on, but nothing
    // dereferences it again: the BufferSlice finalizer only destroys the memory
    // managers and frees `buf`.
    drop(Box::from_raw(dest_state));
    dest_state = std::ptr::null_mut();
    mozjpeg_sys::jpeg_finish_decompress(&mut de_c_info);
  }));

  match result {
    Ok(()) => Ok((buf, outsize, de_c_info, compress_c_info)),
    Err(err) => {
      // Release everything the closure allocated before the unwind: the owned
      // output buffer (if the destination manager was created) and both memory
      // managers. `jpeg_destroy` only touches `cinfo->mem`, so it stays safe even
      // though `err_handler`'s stack frame is gone; the buffer is ours alone, so
      // freeing it here cannot double-free anything libjpeg still references.
      unsafe {
        if !dest_state.is_null() {
          let state = &*dest_state;
          libc::free(state.buffer as *mut libc::c_void);
          drop(Box::from_raw(dest_state));
        }
        mozjpeg_sys::jpeg_destroy_decompress(&mut de_c_info);
        mozjpeg_sys::jpeg_destroy_compress(&mut compress_c_info);
      }
      Err(Error::new(
        Status::GenericFailure,
        format!("Compress JPEG failed {err:?}"),
      ))
    }
  }
}

unsafe fn create_error_handler() -> mozjpeg_sys::jpeg_error_mgr {
  unsafe {
    let mut err: mozjpeg_sys::jpeg_error_mgr = std::mem::zeroed();
    mozjpeg_sys::jpeg_std_error(&mut err);
    err.error_exit = Some(unwind_error_exit);
    err.emit_message = Some(silence_message);
    err
  }
}

unsafe extern "C-unwind" fn unwind_error_exit(cinfo: &mut mozjpeg_sys::jpeg_common_struct) {
  let message = unsafe {
    let err = cinfo.err.as_ref().unwrap();
    match err.format_message {
      Some(fmt) => {
        let buffer = std::mem::zeroed();
        fmt(cinfo, &buffer);
        let len = buffer.iter().take_while(|&&c| c != 0).count();
        String::from_utf8_lossy(&buffer[..len]).into()
      }
      None => format!("libjpeg error: {}", err.msg_code),
    }
  };
  std::panic::resume_unwind(Box::new(message))
}

unsafe extern "C-unwind" fn silence_message(
  _cinfo: &mut mozjpeg_sys::jpeg_common_struct,
  _level: std::os::raw::c_int,
) {
}

pub struct ThreadsafeMozjpegCompressOutput {
  buf: *mut u8,
  len: usize,
  de_c_info: mozjpeg_sys::jpeg_decompress_struct,
  compress_c_info: mozjpeg_sys::jpeg_compress_struct,
}

unsafe impl Send for ThreadsafeMozjpegCompressOutput {}

pub struct CompressJpegTask {
  options: JpegCompressOptions,
  input: Uint8Array,
}

pub enum JpegOptimizeOutput {
  Lossless(Box<ThreadsafeMozjpegCompressOutput>),
  Lossy(Vec<u8>),
}

#[napi]
impl Task for CompressJpegTask {
  type Output = JpegOptimizeOutput;
  type JsValue = Buffer;

  fn compute(&mut self) -> Result<Self::Output> {
    let quality = self.options.quality.unwrap_or(100);
    if quality != 100 {
      let img = image::load_from_memory_with_format(self.input.as_ref(), image::ImageFormat::Jpeg)
        .map_err(|err| {
          Error::new(
            Status::InvalidArg,
            format!("Load input jpeg image failed {err}"),
          )
        })?;
      let mut dest = Cursor::new(Vec::with_capacity(self.input.len()));
      let mut encoder =
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut dest, quality as u8);
      encoder.encode_image(&img).map_err(|err| {
        Error::new(
          Status::GenericFailure,
          format!("Encode image from input jpeg failed {err}"),
        )
      })?;
      return Ok(JpegOptimizeOutput::Lossy(dest.into_inner()));
    }
    unsafe { moz_jpeg_compress(self.input.as_ref(), &self.options) }.map(
      |(buf, len, de_c_info, compress_c_info)| {
        JpegOptimizeOutput::Lossless(Box::new(ThreadsafeMozjpegCompressOutput {
          buf,
          len,
          de_c_info,
          compress_c_info,
        }))
      },
    )
  }

  fn resolve(&mut self, env: Env, output: Self::Output) -> Result<Self::JsValue> {
    match output {
      JpegOptimizeOutput::Lossless(moz_jpeg_output) => {
        let ThreadsafeMozjpegCompressOutput {
          buf,
          len,
          de_c_info,
          compress_c_info,
        } = *moz_jpeg_output;
        unsafe {
          BufferSlice::from_external(
            &env,
            buf,
            len,
            (de_c_info, compress_c_info, buf),
            |_, (mut input, mut output, buf)| {
              mozjpeg_sys::jpeg_destroy_decompress(&mut input);
              mozjpeg_sys::jpeg_destroy_compress(&mut output);
              libc::free(buf as *mut std::ffi::c_void);
            },
          )
        }
      }
      JpegOptimizeOutput::Lossy(buf) => BufferSlice::from_data(&env, buf),
    }
    .and_then(|slice| slice.into_buffer(&env))
  }
}

#[napi]
pub fn compress_jpeg(
  input: Uint8Array,
  options: Option<JpegCompressOptions>,
  signal: Option<AbortSignal>,
) -> AsyncTask<CompressJpegTask> {
  AsyncTask::with_optional_signal(
    CompressJpegTask {
      input,
      options: options.unwrap_or_default(),
    },
    signal,
  )
}

#[cfg(test)]
mod tests {
  use super::*;

  fn fixture_jpeg() -> Vec<u8> {
    std::fs::read(concat!(
      env!("CARGO_MANIFEST_DIR"),
      "/__test__/orientation/orientation_1.jpg"
    ))
    .expect("read the orientation_1.jpg fixture")
  }

  /// Header-only prefix of a valid JPEG, the same truncation the leak report used.
  fn truncated_jpeg(full: &[u8]) -> &[u8] {
    &full[..256.min(full.len())]
  }

  /// libjpeg errors unwind through `resume_unwind`, whose panic-hook output would
  /// flood the log. Silence just the given window and restore the previous hook,
  /// so failures outside the window keep their normal reporting.
  fn silently<T>(f: impl FnOnce() -> T) -> T {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let result = f();
    std::panic::set_hook(previous);
    result
  }

  #[cfg(any(target_os = "linux", target_os = "macos"))]
  fn resident_bytes() -> u64 {
    #[cfg(target_os = "linux")]
    {
      let statm = std::fs::read_to_string("/proc/self/statm").expect("read /proc/self/statm");
      let resident_pages: u64 = statm
        .split_whitespace()
        .nth(1)
        .and_then(|v| v.parse().ok())
        .expect("resident page count");
      resident_pages * unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as u64
    }
    #[cfg(target_os = "macos")]
    {
      let out = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .expect("ps for resident size");
      let rss_kb: u64 = String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .expect("resident size in KiB");
      rss_kb * 1024
    }
  }

  #[test]
  fn malformed_jpeg_returns_err() {
    let full = fixture_jpeg();
    let bad = truncated_jpeg(&full);
    let all_err = silently(|| {
      (0..1000).all(|_| {
        unsafe { moz_jpeg_compress(bad, &JpegCompressOptions::default()) }.is_err()
      })
    });
    assert!(all_err, "every truncated-input call must fail with an error");
  }

  #[cfg(any(target_os = "linux", target_os = "macos"))]
  #[test]
  fn repeated_malformed_jpeg_calls_do_not_grow_rss() {
    // Measure in a child process that runs only this test: under a parallel
    // `cargo test` run, transient allocations from the other tests dominate any
    // process-wide RSS delta and would make this assertion flaky.
    if std::env::var_os("JPEG_LEAK_RSS_CHILD").is_some() {
      let full = fixture_jpeg();
      let bad = truncated_jpeg(&full);
      let start = resident_bytes();
      silently(|| {
        for _ in 0..6000 {
          let _ = unsafe { moz_jpeg_compress(bad, &JpegCompressOptions::default()) };
        }
      });
      println!("RSS_DELTA {}", resident_bytes().saturating_sub(start));
      return;
    }
    let output = std::process::Command::new(std::env::current_exe().expect("current exe"))
      .env("JPEG_LEAK_RSS_CHILD", "1")
      .args([
        "--exact",
        "jpeg::tests::repeated_malformed_jpeg_calls_do_not_grow_rss",
        "--nocapture",
      ])
      .output()
      .expect("spawn the child test process");
    assert!(
      output.status.success(),
      "child test failed: {}",
      String::from_utf8_lossy(&output.stderr)
    );
    let delta: u64 = String::from_utf8_lossy(&output.stdout)
      .lines()
      .find_map(|line| line.strip_prefix("RSS_DELTA "))
      .and_then(|value| value.trim().parse().ok())
      .expect("child process printed its RSS delta");
    // Before the fix the error path leaked ~9.5 KiB per call (Valgrind measured
    // ~57 MiB over 6000 calls), so a 16 MiB bound still catches the regression.
    assert!(
      delta < 16 * 1024 * 1024,
      "RSS grew {delta} bytes over 6000 failed calls"
    );
  }

  #[test]
  fn valid_jpeg_still_transcodes() {
    let full = fixture_jpeg();
    let (buf, outsize, mut de_c_info, mut compress_c_info) =
      unsafe { moz_jpeg_compress(&full, &JpegCompressOptions::default()) }
        .expect("transcoding a valid JPEG must succeed");
    assert!(outsize > 2);
    assert_eq!(unsafe { *buf }, 0xff);
    assert_eq!(unsafe { *buf.add(1) }, 0xd8);
    unsafe {
      mozjpeg_sys::jpeg_destroy_decompress(&mut de_c_info);
      mozjpeg_sys::jpeg_destroy_compress(&mut compress_c_info);
      libc::free(buf as *mut libc::c_void);
    }
  }

  #[test]
  fn transcoded_output_length_matches_the_jpeg_stream() {
    // Synthetic input whose lossless output spans several `OwnedMemDest` growths,
    // so the growth bookkeeping is exercised: the reported length must end
    // exactly at the stream's EOI marker, never past the allocation.
    let rgb = image::RgbImage::from_fn(512, 512, |x, y| {
      image::Rgb([(x * 7 % 256) as u8, (y * 13 % 256) as u8, ((x + y) % 256) as u8])
    });
    let mut cursor = Cursor::new(Vec::new());
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut cursor, 90)
      .encode_image(&image::DynamicImage::ImageRgb8(rgb))
      .expect("encode the synthetic fixture");
    let source = cursor.into_inner();

    let (buf, outsize, mut de_c_info, mut compress_c_info) =
      unsafe { moz_jpeg_compress(&source, &JpegCompressOptions::default()) }
        .expect("transcoding the synthetic fixture must succeed");
    assert!(
      outsize > MEM_DEST_INIT_SIZE,
      "output must span at least one buffer growth, got {outsize} bytes"
    );
    assert_eq!(unsafe { *buf }, 0xff);
    assert_eq!(unsafe { *buf.add(1) }, 0xd8);
    let tail = unsafe { std::slice::from_raw_parts(buf.add(outsize - 2), 2) };
    assert_eq!(tail, [0xff, 0xd9], "reported length must end at the EOI marker");
    unsafe {
      mozjpeg_sys::jpeg_destroy_decompress(&mut de_c_info);
      mozjpeg_sys::jpeg_destroy_compress(&mut compress_c_info);
      libc::free(buf as *mut libc::c_void);
    }
  }
}
