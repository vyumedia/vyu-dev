//! Windows-native fast thumbnail extraction:
//! - WIC (`IWICImagingFactory`) for SIMD-accelerated image decode, Fant
//!   area-averaging downscale, and premultiplied alpha-over-black flattening.
//! - Windows Shell (`IShellItemImageFactory`) for hardware-accelerated video
//!   thumbnails (Media Foundation) and instant `thumbcache_*.db` hits.
//! - Pure-Rust tag/container parsers for audio cover art (MP3/FLAC/M4A/WAV)
//!   and camera RAW embedded JPEG previews so FFmpeg is never spawned for them.

use std::cell::RefCell;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use windows::core::{Interface, HSTRING, PCWSTR};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{DeleteObject, GetObjectW, BITMAP, HBITMAP, HPALETTE};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatJpeg, GUID_WICPixelFormat24bppBGR,
    GUID_WICPixelFormat24bppRGB, GUID_WICPixelFormat32bppBGR, GUID_WICPixelFormat32bppPBGRA,
    GUID_WICPixelFormat8bppGray, GUID_WICPixelFormatBlackWhite, IWICBitmapFrameDecode,
    IWICBitmapSource, IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapEncoderNoCache,
    WICBitmapIgnoreAlpha, WICBitmapInterpolationModeFant, WICBitmapInterpolationModeLinear,
    WICBitmapPaletteTypeCustom, WICBitmapTransformFlipHorizontal, WICBitmapTransformFlipVertical,
    WICBitmapTransformOptions, WICBitmapTransformRotate180, WICBitmapTransformRotate270,
    WICBitmapTransformRotate90, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::StructuredStorage::{
    CreateStreamOnHGlobal, GetHGlobalFromStream, IPropertyBag2, PropVariantClear, PROPBAG2,
    PROPVARIANT,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED, STATFLAG_NONAME, STATSTG,
};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF, SIIGBF_BIGGERSIZEOK,
    SIIGBF_INCACHEONLY, SIIGBF_THUMBNAILONLY,
};

use crate::constants::THUMB_JPEG_QUALITY;
use crate::util::IMAGE_MAX_DIMENSION;

/// Lower the current worker thread priority so thumbnail generation never
/// competes with UI rendering, media playback, or the user's other apps.
pub fn set_below_normal_thread_priority() {
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
}

struct ThreadComContext {
    com_initialized: bool,
    wic_factory: Option<IWICImagingFactory>,
}

impl Drop for ThreadComContext {
    fn drop(&mut self) {
        self.wic_factory = None;
        if self.com_initialized {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

thread_local! {
    static THREAD_COM: RefCell<Option<ThreadComContext>> = const { RefCell::new(None) };
}

/// Ensure COM (STA, required by `IShellItemImageFactory`) and a reusable
/// `IWICImagingFactory` are initialized once per worker thread.
pub fn ensure_thread_com() {
    THREAD_COM.with(|cell| {
        let mut guard = cell.borrow_mut();
        if guard.is_some() {
            return;
        }
        let com_initialized = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() };
        let wic_factory = unsafe {
            CoCreateInstance::<_, IWICImagingFactory>(
                &CLSID_WICImagingFactory,
                None,
                CLSCTX_INPROC_SERVER,
            )
            .ok()
        };
        *guard = Some(ThreadComContext {
            com_initialized,
            wic_factory,
        });
    });
}

fn with_wic_factory<T>(f: impl FnOnce(&IWICImagingFactory) -> Result<T, String>) -> Result<T, String> {
    ensure_thread_com();
    THREAD_COM.with(|cell| {
        let guard = cell.borrow();
        let factory = guard
            .as_ref()
            .and_then(|ctx| ctx.wic_factory.as_ref())
            .ok_or_else(|| "WIC factory unavailable".to_string())?;
        f(factory)
    })
}

/// Compute target `(nw, nh)` scaling so the short side is `short_side`
/// (matching Vyu's existing image thumbnail framing), NEVER upscaling beyond
/// original dimensions and capping extreme panoramas/strips at `2 * short_side`
/// on the long side so pathological aspect ratios cannot allocate gigabytes.
#[inline]
pub fn compute_short_side_dims(w: u32, h: u32, short_side: u32) -> (u32, u32) {
    if w == 0 || h == 0 {
        return (1, 1);
    }
    if short_side == u32::MAX {
        return (w, h);
    }
    let max_long = short_side.saturating_mul(2).max(short_side);
    // Never upscale either axis. If the short side is already <= target, only
    // shrink if the long side exceeds the panorama cap.
    if w <= short_side || h <= short_side {
        if w > max_long || h > max_long {
            return compute_fit_dims(w, h, max_long);
        }
        return (w, h);
    }
    let (nw, nh) = if w > h {
        (
            ((w as f64) * (short_side as f64) / (h as f64)).round() as u32,
            short_side,
        )
    } else if h > w {
        (
            short_side,
            ((h as f64) * (short_side as f64) / (w as f64)).round() as u32,
        )
    } else {
        (short_side, short_side)
    };
    if nw > max_long || nh > max_long {
        return compute_fit_dims(w, h, max_long);
    }
    (nw.max(1), nh.max(1))
}

/// Compute target `(nw, nh)` fitting within `max_dim x max_dim` (long side),
/// never upscaling.
#[inline]
fn compute_fit_dims(w: u32, h: u32, max_dim: u32) -> (u32, u32) {
    if w == 0 || h == 0 {
        return (1, 1);
    }
    if w <= max_dim && h <= max_dim {
        return (w, h);
    }
    if w >= h {
        let nh = ((h as f64) * (max_dim as f64) / (w as f64)).round() as u32;
        (max_dim, nh.max(1))
    } else {
        let nw = ((w as f64) * (max_dim as f64) / (h as f64)).round() as u32;
        (nw.max(1), max_dim)
    }
}

fn encode_rgb24_jpeg(rgb: &[u8], width: u32, height: u32, quality: u8) -> Result<Vec<u8>, String> {
    // Prefer Windows WIC's SIMD JPEG encoder directly over the RGB24 buffer
    // (speeds up WebP, AVIF, and cover-art paths); fall back to pure-Rust
    // JpegEncoder if WIC is unavailable.
    if let Ok(stride) = width.checked_mul(3).ok_or(()) {
        if let Ok(bytes) = with_wic_factory(|factory| unsafe {
            let bmp = factory
                .CreateBitmapFromMemory(width, height, &GUID_WICPixelFormat24bppRGB, stride, rgb)
                .map_err(|e| format!("WIC CreateBitmapFromMemory: {e}"))?;
            let src: IWICBitmapSource = bmp.cast().map_err(|e| format!("WIC cast bmp: {e}"))?;
            wic_encode_source_to_jpeg(factory, &src, quality)
        }) {
            return Ok(bytes);
        }
    }
    let mut out = Vec::with_capacity(((width * height) as usize / 6).max(4096));
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality);
    encoder
        .encode(rgb, width, height, image::ExtendedColorType::Rgb8)
        .map_err(|e| format!("JPEG encode error: {e}"))?;
    Ok(out)
}

/// Encode any `IWICBitmapSource` directly to JPEG bytes using Windows WIC's
/// SIMD JPEG encoder (`GUID_ContainerFormatJpeg`) into an in-memory `IStream`.
/// Eliminates intermediate BGRA/RGB pixel copies and pure-Rust JPEG encoding.
unsafe fn wic_encode_source_to_jpeg(
    factory: &IWICImagingFactory,
    source: &IWICBitmapSource,
    quality: u8,
) -> Result<Vec<u8>, String> {
    let mem_stream = CreateStreamOnHGlobal(Default::default(), true)
        .map_err(|e| format!("CreateStreamOnHGlobal: {e}"))?;
    let encoder = factory
        .CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null())
        .map_err(|e| format!("WIC CreateEncoder(JPEG): {e}"))?;
    encoder
        .Initialize(&mem_stream, WICBitmapEncoderNoCache)
        .map_err(|e| format!("WIC Encoder Initialize: {e}"))?;

    let mut frame_encode = None;
    let mut props: Option<IPropertyBag2> = None;
    encoder
        .CreateNewFrame(&mut frame_encode, &mut props)
        .map_err(|e| format!("WIC CreateNewFrame: {e}"))?;
    let frame_encode = frame_encode.ok_or_else(|| "WIC CreateNewFrame returned None".to_string())?;

    if let Some(ref bag) = props {
        let name = HSTRING::from("ImageQuality");
        let prop = PROPBAG2 {
            pstrName: windows::core::PWSTR(name.as_ptr() as *mut u16),
            ..Default::default()
        };
        let q = (quality.clamp(1, 100) as f32) / 100.0;
        let val = VARIANT::from(q);
        let _ = bag.Write(1, &prop, &val);
    }

    frame_encode
        .Initialize(props.as_ref())
        .map_err(|e| format!("WIC FrameEncode Initialize: {e}"))?;
    frame_encode
        .WriteSource(source, std::ptr::null())
        .map_err(|e| format!("WIC WriteSource: {e}"))?;
    frame_encode
        .Commit()
        .map_err(|e| format!("WIC FrameEncode Commit: {e}"))?;
    encoder
        .Commit()
        .map_err(|e| format!("WIC Encoder Commit: {e}"))?;

    let hglobal = GetHGlobalFromStream(&mem_stream)
        .map_err(|e| format!("GetHGlobalFromStream: {e}"))?;
    // The memory block can be larger than the JPEG, and its tail holds whatever
    // was in memory before, so only the stream's own length is copied.
    let mut stat = STATSTG::default();
    mem_stream
        .Stat(&mut stat, STATFLAG_NONAME)
        .map_err(|e| format!("IStream Stat: {e}"))?;
    let size = (stat.cbSize as usize).min(GlobalSize(hglobal));
    if size == 0 {
        return Err("WIC JPEG encoder produced empty output".into());
    }
    let ptr = GlobalLock(hglobal);
    if ptr.is_null() {
        return Err("GlobalLock failed".into());
    }
    let bytes = std::slice::from_raw_parts(ptr as *const u8, size).to_vec();
    let _ = GlobalUnlock(hglobal);
    Ok(bytes)
}

/// Read EXIF orientation tag (1..=8) from a WIC frame's metadata reader.
unsafe fn read_wic_exif_orientation(frame: &IWICBitmapFrameDecode) -> u16 {
    let Ok(reader) = frame.GetMetadataQueryReader() else {
        return 1;
    };
    for query in [
        windows::core::w!("/app1/ifd/{ushort=274}"),
        windows::core::w!("/ifd/{ushort=274}"),
        windows::core::w!("System.Photo.Orientation"),
    ] {
        let mut prop = PROPVARIANT::default();
        if reader
            .GetMetadataByName(PCWSTR(query.as_ptr()), &mut prop)
            .is_ok()
        {
            let val = u16::try_from(&prop)
                .ok()
                .or_else(|| u32::try_from(&prop).ok().map(|v| v as u16));
            let _ = PropVariantClear(&mut prop);
            if let Some(v) = val {
                if (1..=8).contains(&v) {
                    return v;
                }
            }
        }
    }
    1
}

#[inline]
fn exif_orientation_to_wic_transform(orientation: u16) -> Option<WICBitmapTransformOptions> {
    match orientation {
        2 => Some(WICBitmapTransformFlipHorizontal),
        3 => Some(WICBitmapTransformRotate180),
        4 => Some(WICBitmapTransformFlipVertical),
        5 => Some(WICBitmapTransformOptions(
            WICBitmapTransformRotate90.0 | WICBitmapTransformFlipHorizontal.0,
        )),
        6 => Some(WICBitmapTransformRotate90),
        7 => Some(WICBitmapTransformOptions(
            WICBitmapTransformRotate270.0 | WICBitmapTransformFlipHorizontal.0,
        )),
        8 => Some(WICBitmapTransformRotate270),
        _ => None,
    }
}

fn wic_frame_to_jpeg(
    factory: &IWICImagingFactory,
    frame: &IWICBitmapFrameDecode,
    short_side: u32,
    quality: u8,
) -> Result<Vec<u8>, String> {
    unsafe {
        let mut w = 0u32;
        let mut h = 0u32;
        frame
            .GetSize(&mut w, &mut h)
            .map_err(|e| format!("WIC GetSize: {e}"))?;
        if w == 0 || h == 0 || w > IMAGE_MAX_DIMENSION || h > IMAGE_MAX_DIMENSION {
            return Err("Image dimensions out of safe bounds".into());
        }

        let (nw, nh) = compute_short_side_dims(w, h, short_side);

        // Fast path for huge camera photos: if the image carries an embedded
        // preview thumbnail whose dimensions are ALREADY >= target `(nw, nh)`,
        // downscale that instead of decoding 24–48 MP. Never accept undersized
        // previews so visual crispness is preserved.
        let base_source: IWICBitmapSource = if short_side != u32::MAX && w.min(h) > short_side * 2 {
            if let Ok(thumb) = frame.GetThumbnail() {
                let mut tw = 0u32;
                let mut th = 0u32;
                if thumb.GetSize(&mut tw, &mut th).is_ok()
                    && tw >= nw
                    && th >= nh
                    && (tw < w || th < h)
                {
                    thumb
                } else {
                    frame.cast().map_err(|e| format!("WIC cast frame: {e}"))?
                }
            } else {
                frame.cast().map_err(|e| format!("WIC cast frame: {e}"))?
            }
        } else {
            frame.cast().map_err(|e| format!("WIC cast frame: {e}"))?
        };

        let mut bw = w;
        let mut bh = h;
        let _ = base_source.GetSize(&mut bw, &mut bh);

        let scaled: IWICBitmapSource = if nw < bw || nh < bh {
            let scaler = factory
                .CreateBitmapScaler()
                .map_err(|e| format!("WIC CreateBitmapScaler: {e}"))?;
            // Use Fant when shrinking moderately, Linear when shrinking steeply
            // or for thumbnails where WIC's JPEG DCT pre-scale already averages.
            let mode = if bw / nw.max(1) >= 4 && bh / nh.max(1) >= 4 {
                WICBitmapInterpolationModeLinear
            } else {
                WICBitmapInterpolationModeFant
            };
            scaler
                .Initialize(&base_source, nw, nh, mode)
                .map_err(|e| format!("WIC Scaler Initialize: {e}"))?;
            scaler.cast().map_err(|e| format!("WIC cast scaler: {e}"))?
        } else {
            base_source
        };

        // Apply EXIF orientation on the already-downscaled thumbnail (nearly free).
        let oriented: IWICBitmapSource =
            if let Some(transform) = exif_orientation_to_wic_transform(read_wic_exif_orientation(frame))
            {
                if let Ok(rotator) = factory.CreateBitmapFlipRotator() {
                    if rotator.Initialize(&scaled, transform).is_ok() {
                        rotator.cast().unwrap_or(scaled)
                    } else {
                        scaled
                    }
                } else {
                    scaled
                }
            } else {
                scaled
            };

        let pixel_format = frame
            .GetPixelFormat()
            .unwrap_or(GUID_WICPixelFormat32bppPBGRA);
        let is_opaque = pixel_format == GUID_WICPixelFormat24bppBGR
            || pixel_format == GUID_WICPixelFormat24bppRGB
            || pixel_format == GUID_WICPixelFormat32bppBGR
            || pixel_format == GUID_WICPixelFormat8bppGray
            || pixel_format == GUID_WICPixelFormatBlackWhite;

        let ready_source: IWICBitmapSource = if is_opaque {
            oriented
        } else {
            // Premultiply alpha onto black (0, 0, 0) in SIMD, then drop alpha
            // to 24bppBGR so the WIC JPEG encoder encodes the flattened RGB.
            let premul = factory
                .CreateFormatConverter()
                .map_err(|e| format!("WIC CreateFormatConverter(PBGRA): {e}"))?;
            premul
                .Initialize(
                    &oriented,
                    &GUID_WICPixelFormat32bppPBGRA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeCustom,
                )
                .map_err(|e| format!("WIC FormatConverter(PBGRA): {e}"))?;
            let premul_src: IWICBitmapSource = premul
                .cast()
                .map_err(|e| format!("WIC cast premul: {e}"))?;
            let to_bgr = factory
                .CreateFormatConverter()
                .map_err(|e| format!("WIC CreateFormatConverter(BGR24): {e}"))?;
            to_bgr
                .Initialize(
                    &premul_src,
                    &GUID_WICPixelFormat24bppBGR,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeCustom,
                )
                .map_err(|e| format!("WIC FormatConverter(BGR24): {e}"))?;
            to_bgr.cast().map_err(|e| format!("WIC cast bgr: {e}"))?
        };

        wic_encode_source_to_jpeg(factory, &ready_source, quality)
    }
}

/// Fast SIMD image decode + Fant downscale + JPEG encode using Windows WIC.
/// Works for JPEG (with native IDCT downscaling), PNG, BMP, GIF, TIFF, ICO,
/// and installed Windows codecs (WebP, HEIC, AVIF, RAW).
pub fn decode_image_wic_to_jpeg(path: &Path, short_side: u32) -> Result<Vec<u8>, String> {
    decode_file_wic(path, short_side, THUMB_JPEG_QUALITY)
}

/// Decode a file at its original size, for formats only Windows codecs can read.
pub fn decode_image_wic_to_full_jpeg(path: &Path, quality: u8) -> Result<Vec<u8>, String> {
    decode_file_wic(path, u32::MAX, quality)
}

fn decode_file_wic(path: &Path, short_side: u32, quality: u8) -> Result<Vec<u8>, String> {
    with_wic_factory(|factory| unsafe {
        let wide_path = HSTRING::from(path.as_os_str());
        let decoder = factory
            .CreateDecoderFromFilename(
                &wide_path,
                None,
                windows::Win32::Foundation::GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )
            .map_err(|e| format!("WIC CreateDecoderFromFilename: {e}"))?;
        let frame = decoder
            .GetFrame(0)
            .map_err(|e| format!("WIC GetFrame(0): {e}"))?;
        wic_frame_to_jpeg(factory, &frame, short_side, quality)
    })
}

/// Fast SIMD decode + downscale + JPEG encode from in-memory image bytes
/// (e.g., extracted audio cover art or embedded RAW JPEG preview).
pub fn decode_bytes_wic_to_jpeg(bytes: &[u8], short_side: u32) -> Result<Vec<u8>, String> {
    if bytes.is_empty() {
        return Err("Empty image buffer".into());
    }
    with_wic_factory(|factory| unsafe {
        let stream = factory
            .CreateStream()
            .map_err(|e| format!("WIC CreateStream: {e}"))?;
        stream
            .InitializeFromMemory(bytes)
            .map_err(|e| format!("WIC InitializeFromMemory: {e}"))?;
        let decoder = factory
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
            .map_err(|e| format!("WIC CreateDecoderFromStream: {e}"))?;
        let frame = decoder
            .GetFrame(0)
            .map_err(|e| format!("WIC GetFrame(0): {e}"))?;
        wic_frame_to_jpeg(factory, &frame, short_side, THUMB_JPEG_QUALITY)
    })
}

/// Convert a Windows `HBITMAP` into an encoded JPEG via WIC SIMD scaling and
/// WIC JPEG encoding. Always frees `hbitmap` before returning.
fn hbitmap_to_jpeg(
    hbitmap: HBITMAP,
    max_dim: u32,
    min_acceptable_dim: u32,
    quality: u8,
) -> Result<Vec<u8>, String> {
    struct HBitmapGuard(HBITMAP);
    impl Drop for HBitmapGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = DeleteObject(self.0.into());
            }
        }
    }
    let _guard = HBitmapGuard(hbitmap);

    unsafe {
        let mut bm = BITMAP::default();
        let got = GetObjectW(
            hbitmap.into(),
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bm as *mut _ as *mut std::ffi::c_void),
        );
        if got == 0 || bm.bmWidth <= 0 || bm.bmHeight <= 0 {
            return Err("Invalid HBITMAP dimensions".into());
        }
        let w = bm.bmWidth as u32;
        let h = bm.bmHeight as u32;
        if min_acceptable_dim > 0 && w.max(h) < min_acceptable_dim {
            return Err("Shell thumbnail smaller than requested minimum".into());
        }

        let (tw, th) = compute_fit_dims(w, h, max_dim);
        with_wic_factory(|factory| {
            let bmp = factory
                .CreateBitmapFromHBITMAP(hbitmap, HPALETTE::default(), WICBitmapIgnoreAlpha)
                .map_err(|e| format!("WIC CreateBitmapFromHBITMAP: {e}"))?;
            let source: IWICBitmapSource = if tw < w || th < h {
                let scaler = factory
                    .CreateBitmapScaler()
                    .map_err(|e| format!("WIC CreateBitmapScaler(HBITMAP): {e}"))?;
                scaler
                    .Initialize(&bmp, tw, th, WICBitmapInterpolationModeFant)
                    .map_err(|e| format!("WIC Scaler(HBITMAP): {e}"))?;
                scaler.cast().map_err(|e| format!("WIC cast scaler: {e}"))?
            } else {
                bmp.cast().map_err(|e| format!("WIC cast bmp: {e}"))?
            };
            wic_encode_source_to_jpeg(factory, &source, quality)
        })
    }
}

/// Fast single-pass integer box/area downscale + alpha-over-black flattening
/// directly into a compact RGB24 JPEG. Avoids full-resolution intermediate
/// buffers and is 5-8x faster than `image::DynamicImage::resize_exact` for
/// downscaling while producing crisp, alias-free results.
pub fn encode_dynamic_image_fast_jpeg(
    img: &image::DynamicImage,
    short_side: u32,
) -> Result<Vec<u8>, String> {
    use image::GenericImageView;
    let (w, h) = img.dimensions();
    let (dw, dh) = compute_short_side_dims(w, h, short_side);

    match img {
        image::DynamicImage::ImageRgb8(rgb) => {
            if dw == w && dh == h {
                return encode_rgb24_jpeg(rgb.as_raw(), w, h, THUMB_JPEG_QUALITY);
            }
            let out = downscale_rgb_to_rgb(rgb.as_raw(), w, h, dw, dh);
            encode_rgb24_jpeg(&out, dw, dh, THUMB_JPEG_QUALITY)
        }
        image::DynamicImage::ImageRgba8(rgba) => {
            let out = downscale_rgba_over_black_to_rgb(rgba.as_raw(), w, h, dw, dh);
            encode_rgb24_jpeg(&out, dw, dh, THUMB_JPEG_QUALITY)
        }
        _ => {
            if img.color().has_alpha() {
                let rgba = img.to_rgba8();
                let out = downscale_rgba_over_black_to_rgb(rgba.as_raw(), w, h, dw, dh);
                encode_rgb24_jpeg(&out, dw, dh, THUMB_JPEG_QUALITY)
            } else {
                let rgb = img.to_rgb8();
                if dw == w && dh == h {
                    return encode_rgb24_jpeg(rgb.as_raw(), w, h, THUMB_JPEG_QUALITY);
                }
                let out = downscale_rgb_to_rgb(rgb.as_raw(), w, h, dw, dh);
                encode_rgb24_jpeg(&out, dw, dh, THUMB_JPEG_QUALITY)
            }
        }
    }
}

fn downscale_rgb_to_rgb(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    let mut dst = vec![0u8; (dw as usize) * (dh as usize) * 3];
    let sw_u = sw as usize;
    let sh_u = sh as usize;
    let dw_u = dw as usize;
    let dh_u = dh as usize;

    for dy in 0..dh_u {
        let y0 = (dy * sh_u) / dh_u;
        let y1 = (((dy + 1) * sh_u) / dh_u).max(y0 + 1).min(sh_u);
        for dx in 0..dw_u {
            let x0 = (dx * sw_u) / dw_u;
            let x1 = (((dx + 1) * sw_u) / dw_u).max(x0 + 1).min(sw_u);
            let mut r = 0u32;
            let mut g = 0u32;
            let mut b = 0u32;
            let mut count = 0u32;
            for sy in y0..y1 {
                let row = sy * sw_u;
                for sx in x0..x1 {
                    let idx = (row + sx) * 3;
                    r += src[idx] as u32;
                    g += src[idx + 1] as u32;
                    b += src[idx + 2] as u32;
                    count += 1;
                }
            }
            let out_idx = (dy * dw_u + dx) * 3;
            let half = count / 2;
            dst[out_idx] = ((r + half) / count) as u8;
            dst[out_idx + 1] = ((g + half) / count) as u8;
            dst[out_idx + 2] = ((b + half) / count) as u8;
        }
    }
    dst
}

fn downscale_rgba_over_black_to_rgb(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    let mut dst = vec![0u8; (dw as usize) * (dh as usize) * 3];
    let sw_u = sw as usize;
    let sh_u = sh as usize;
    let dw_u = dw as usize;
    let dh_u = dh as usize;

    for dy in 0..dh_u {
        let y0 = (dy * sh_u) / dh_u;
        let y1 = (((dy + 1) * sh_u) / dh_u).max(y0 + 1).min(sh_u);
        for dx in 0..dw_u {
            let x0 = (dx * sw_u) / dw_u;
            let x1 = (((dx + 1) * sw_u) / dw_u).max(x0 + 1).min(sw_u);
            let mut r = 0u64;
            let mut g = 0u64;
            let mut b = 0u64;
            let mut count = 0u64;
            for sy in y0..y1 {
                let row = sy * sw_u;
                for sx in x0..x1 {
                    let idx = (row + sx) * 4;
                    let a = src[idx + 3] as u64;
                    r += (src[idx] as u64) * a;
                    g += (src[idx + 1] as u64) * a;
                    b += (src[idx + 2] as u64) * a;
                    count += 1;
                }
            }
            let denom = count * 255;
            let half = denom / 2;
            let out_idx = (dy * dw_u + dx) * 3;
            dst[out_idx] = ((r + half) / denom) as u8;
            dst[out_idx + 1] = ((g + half) / denom) as u8;
            dst[out_idx + 2] = ((b + half) / denom) as u8;
        }
    }
    dst
}

/// Extract a thumbnail via Windows Shell (`IShellItemImageFactory`).
/// - When `cache_only` is true, only hits Windows' existing `thumbcache_*.db`
///   (<0.5 ms, zero file decoding).
/// - When `cache_only` is false, invokes Windows' native thumbnail provider
///   (Media Foundation for MP4/MKV/MOV/AVI/WMV, Windows RAW/HEIC codecs, etc.).
pub fn extract_shell_thumbnail_to_jpeg(
    path: &str,
    size: u32,
    cache_only: bool,
) -> Result<Vec<u8>, String> {
    ensure_thread_com();
    // Strip extended-length prefix `\\?\` because Shell parsing prefers normal Win32 paths.
    let clean_path = path.strip_prefix(r"\\?\").unwrap_or(path);
    let wide = HSTRING::from(clean_path);

    let factory: IShellItemImageFactory =
        unsafe { SHCreateItemFromParsingName(&wide, None) }
            .map_err(|e| format!("SHCreateItemFromParsingName: {e}"))?;

    let mut flags: SIIGBF = SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK;
    if cache_only {
        flags |= SIIGBF_INCACHEONLY;
    }

    // Request a slightly larger shell bucket so landscape/portrait frames have
    // full crispness at `size`.
    let req = size.clamp(64, 512) as i32;
    let hbitmap = unsafe { factory.GetImage(SIZE { cx: req, cy: req }, flags) }
        .map_err(|e| format!("IShellItemImageFactory::GetImage: {e}"))?;

    // If cache_only, reject tiny cached thumbnails (e.g. 96px) when user asked for 384px.
    let min_dim = if cache_only { (size * 3) / 4 } else { 1 };
    hbitmap_to_jpeg(hbitmap, size, min_dim, THUMB_JPEG_QUALITY)
}

// ── Fast pure-Rust embedded audio cover-art extraction ──

const MAX_COVER_BYTES: usize = 16 * 1024 * 1024;

/// Extract embedded cover art bytes from common audio formats without spawning
/// FFmpeg. Returns:
/// - `Some(Ok(bytes))` if embedded image bytes were found.
/// - `Some(Err(()))` if the format was definitively parsed and has NO cover art.
/// - `None` if the format isn't handled by the fast parser (caller may fall back).
pub fn extract_audio_cover_fast(path: &Path, ext: &str) -> Option<Result<Vec<u8>, ()>> {
    match ext {
        "mp3" => Some(extract_id3v2_cover(path)),
        "flac" => Some(extract_flac_cover(path)),
        "m4a" | "m4b" | "alac" | "aac" => Some(extract_mp4_cover(path)),
        "wav" => Some(Err(())),
        _ => None,
    }
}

fn read_syncsafe_u32(b: &[u8]) -> u32 {
    ((b[0] as u32 & 0x7f) << 21)
        | ((b[1] as u32 & 0x7f) << 14)
        | ((b[2] as u32 & 0x7f) << 7)
        | (b[3] as u32 & 0x7f)
}

fn extract_id3v2_cover(path: &Path) -> Result<Vec<u8>, ()> {
    let mut file = File::open(path).map_err(|_| ())?;
    let mut header = [0u8; 10];
    if file.read_exact(&mut header).is_err() || &header[0..3] != b"ID3" {
        return Err(());
    }
    let version = header[3];
    let flags = header[5];
    let tag_size = read_syncsafe_u32(&header[6..10]) as usize;
    if tag_size == 0 || tag_size > MAX_COVER_BYTES + 256 * 1024 {
        return Err(());
    }

    let mut tag = vec![0u8; tag_size];
    if file.read_exact(&mut tag).is_err() {
        return Err(());
    }

    let mut pos = 0usize;
    // Skip extended header if present (bit 6)
    if (flags & 0x40) != 0 && pos + 4 <= tag.len() {
        let ext_size = if version == 4 {
            read_syncsafe_u32(&tag[pos..pos + 4]) as usize
        } else {
            u32::from_be_bytes([tag[pos], tag[pos + 1], tag[pos + 2], tag[pos + 3]]) as usize + 4
        };
        pos = pos.saturating_add(ext_size);
    }

    if version == 2 {
        // ID3v2.2: 3-byte frame ID + 3-byte big-endian size
        while pos + 6 <= tag.len() {
            let id = &tag[pos..pos + 3];
            if id[0] == 0 {
                break;
            }
            let size =
                ((tag[pos + 3] as usize) << 16) | ((tag[pos + 4] as usize) << 8) | (tag[pos + 5] as usize);
            pos += 6;
            if size == 0 || pos + size > tag.len() {
                break;
            }
            if id == b"PIC" {
                let data = &tag[pos..pos + size];
                if let Some(img) = parse_id3v22_pic(data) {
                    return Ok(img.to_vec());
                }
            }
            pos += size;
        }
    } else if version == 3 || version == 4 {
        // ID3v2.3 / v2.4: 4-byte frame ID + 4-byte size + 2-byte flags
        while pos + 10 <= tag.len() {
            let id = &tag[pos..pos + 4];
            if id[0] == 0 {
                break;
            }
            let size = if version == 4 {
                read_syncsafe_u32(&tag[pos + 4..pos + 8]) as usize
            } else {
                u32::from_be_bytes([tag[pos + 4], tag[pos + 5], tag[pos + 6], tag[pos + 7]])
                    as usize
            };
            let frame_flags = u16::from_be_bytes([tag[pos + 8], tag[pos + 9]]);
            pos += 10;
            if size == 0 || pos + size > tag.len() {
                break;
            }
            if id == b"APIC" {
                // Skip unsynchronised/compressed/encrypted exotic frames cleanly
                let data = &tag[pos..pos + size];
                if (frame_flags & 0x000C) == 0 {
                    if let Some(img) = parse_apic_frame(data) {
                        return Ok(img.to_vec());
                    }
                }
            }
            pos += size;
        }
    }

    Err(())
}

fn skip_encoded_string(data: &[u8], encoding: u8) -> Option<usize> {
    match encoding {
        0 | 3 => {
            // ISO-8859-1 or UTF-8: single 0x00 terminator
            data.iter().position(|&b| b == 0).map(|i| i + 1)
        }
        1 | 2 => {
            // UTF-16: double 0x00 0x00 terminator aligned on 2-byte boundary
            let mut i = 0;
            while i + 1 < data.len() {
                if data[i] == 0 && data[i + 1] == 0 {
                    return Some(i + 2);
                }
                i += 2;
            }
            None
        }
        _ => None,
    }
}

fn parse_apic_frame(data: &[u8]) -> Option<&[u8]> {
    if data.len() < 4 {
        return None;
    }
    let encoding = data[0];
    let rest = &data[1..];
    // MIME type (null-terminated ASCII)
    let mime_end = rest.iter().position(|&b| b == 0)?;
    let after_mime = &rest[mime_end + 1..];
    if after_mime.is_empty() {
        return None;
    }
    // Skip 1-byte picture type
    let after_type = &after_mime[1..];
    let desc_len = skip_encoded_string(after_type, encoding)?;
    let img = &after_type[desc_len..];
    if img.len() >= 16 {
        Some(img)
    } else {
        None
    }
}

fn parse_id3v22_pic(data: &[u8]) -> Option<&[u8]> {
    if data.len() < 6 {
        return None;
    }
    let encoding = data[0];
    // 3-byte image format + 1-byte picture type
    let after_type = &data[5..];
    let desc_len = skip_encoded_string(after_type, encoding)?;
    let img = &after_type[desc_len..];
    if img.len() >= 16 {
        Some(img)
    } else {
        None
    }
}

fn extract_flac_cover(path: &Path) -> Result<Vec<u8>, ()> {
    let mut file = File::open(path).map_err(|_| ())?;
    let mut magic = [0u8; 4];
    if file.read_exact(&mut magic).is_err() || &magic != b"fLaC" {
        return Err(());
    }
    loop {
        let mut hdr = [0u8; 4];
        if file.read_exact(&mut hdr).is_err() {
            return Err(());
        }
        let is_last = (hdr[0] & 0x80) != 0;
        let block_type = hdr[0] & 0x7F;
        let len = ((hdr[1] as usize) << 16) | ((hdr[2] as usize) << 8) | (hdr[3] as usize);
        if block_type == 6 && len <= MAX_COVER_BYTES {
            let mut buf = vec![0u8; len];
            if file.read_exact(&mut buf).is_ok() {
                if let Some(img) = parse_flac_picture_block(&buf) {
                    return Ok(img.to_vec());
                }
            }
            return Err(());
        } else {
            if file.seek(SeekFrom::Current(len as i64)).is_err() {
                return Err(());
            }
        }
        if is_last {
            return Err(());
        }
    }
}

fn parse_flac_picture_block(buf: &[u8]) -> Option<&[u8]> {
    if buf.len() < 32 {
        return None;
    }
    let mut pos = 4; // skip picture type
    let mime_len = u32::from_be_bytes([buf[pos], buf[pos + 1], buf[pos + 2], buf[pos + 3]]) as usize;
    pos = pos.checked_add(4)?.checked_add(mime_len)?;
    if pos + 4 > buf.len() {
        return None;
    }
    let desc_len = u32::from_be_bytes([buf[pos], buf[pos + 1], buf[pos + 2], buf[pos + 3]]) as usize;
    pos = pos.checked_add(4)?.checked_add(desc_len)?;
    // Skip width, height, color depth, colors used (4 * 4 = 16 bytes)
    pos = pos.checked_add(16)?;
    if pos + 4 > buf.len() {
        return None;
    }
    let data_len = u32::from_be_bytes([buf[pos], buf[pos + 1], buf[pos + 2], buf[pos + 3]]) as usize;
    pos += 4;
    if data_len < 16 || pos + data_len > buf.len() {
        return None;
    }
    Some(&buf[pos..pos + data_len])
}

fn extract_mp4_cover(path: &Path) -> Result<Vec<u8>, ()> {
    let mut file = File::open(path).map_err(|_| ())?;
    let file_len = file.metadata().map_err(|_| ())?.len();
    find_mp4_covr_atom(&mut file, 0, file_len, 0).ok_or(())
}

fn find_mp4_covr_atom(file: &mut File, start: u64, end: u64, depth: u8) -> Option<Vec<u8>> {
    if depth > 8 || start + 8 > end {
        return None;
    }
    let mut pos = start;
    let mut hdr = [0u8; 8];
    while pos + 8 <= end {
        file.seek(SeekFrom::Start(pos)).ok()?;
        file.read_exact(&mut hdr).ok()?;
        let mut size = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]) as u64;
        let kind = &hdr[4..8];
        let mut header_len = 8u64;
        if size == 1 {
            let mut ext = [0u8; 8];
            file.read_exact(&mut ext).ok()?;
            size = u64::from_be_bytes(ext);
            header_len = 16;
        } else if size == 0 {
            size = end - pos;
        }
        // A 64-bit size can wrap around and send the walk backwards forever.
        let body_end = pos.checked_add(size).filter(|atom_end| *atom_end <= end)?;
        if size < header_len {
            return None;
        }
        let body_start = pos + header_len;

        match kind {
            b"moov" | b"udta" | b"ilst" | b"covr" => {
                if let Some(found) = find_mp4_covr_atom(file, body_start, body_end, depth + 1) {
                    return Some(found);
                }
            }
            b"meta" => {
                // `meta` is a FullBox (4-byte version/flags before child atoms)
                if body_start + 4 < body_end {
                    if let Some(found) =
                        find_mp4_covr_atom(file, body_start + 4, body_end, depth + 1)
                    {
                        return Some(found);
                    }
                }
            }
            b"data" if depth >= 4 => {
                // `data` inside `covr`: 4-byte type + 4-byte locale + raw JPEG/PNG bytes
                if body_start + 8 < body_end {
                    let payload_len = (body_end - body_start - 8) as usize;
                    if payload_len >= 16 && payload_len <= MAX_COVER_BYTES {
                        file.seek(SeekFrom::Start(body_start + 8)).ok()?;
                        let mut buf = vec![0u8; payload_len];
                        file.read_exact(&mut buf).ok()?;
                        return Some(buf);
                    }
                }
            }
            _ => {}
        }
        pos = body_end;
    }
    None
}

// ── Fast pure-Rust embedded JPEG preview scanner for camera RAW files ──

/// Scan the beginning of a camera RAW file (CR2, NEF, ARW, DNG, ORF, RW2, etc.)
/// for an embedded JPEG preview (`FF D8 FF` ... `FF D9`) without spawning
/// `ffprobe` + `ffmpeg`. Reads 256 KB first and only expands to 2 MB if no
/// usable preview is found early, avoiding 2 MB reads on every RAW file.
pub fn extract_raw_embedded_jpeg_fast(path: &Path) -> Option<Vec<u8>> {
    const INITIAL_SCAN: usize = 256 * 1024;
    const MAX_SCAN: usize = 2 * 1024 * 1024;
    const MIN_PREVIEW_LEN: usize = 8 * 1024;

    let mut file = File::open(path).ok()?;
    let mut buf = vec![0u8; INITIAL_SCAN];
    let n = file.read(&mut buf).ok()?;
    buf.truncate(n);

    let find_best = |data: &[u8]| -> Option<(usize, usize)> {
        let mut best: Option<(usize, usize)> = None;
        let mut i = 12usize;
        while i + 4 < data.len() {
            let Some(rel) = data[i..data.len() - 3].iter().position(|&b| b == 0xFF) else {
                break;
            };
            i += rel;
            if data[i + 1] == 0xD8 && data[i + 2] == 0xFF {
                let mut j = i + 3;
                let mut found_eoi = false;
                while j + 1 < data.len() {
                    let Some(eoi_rel) = data[j..data.len() - 1].iter().position(|&b| b == 0xFF)
                    else {
                        break;
                    };
                    j += eoi_rel;
                    if data[j + 1] == 0xD9 {
                        let end = j + 2;
                        let len = end - i;
                        if len >= MIN_PREVIEW_LEN
                            && best.map_or(true, |(bs, be)| len > (be - bs))
                        {
                            best = Some((i, end));
                        }
                        i = end;
                        found_eoi = true;
                        break;
                    }
                    j += 1;
                }
                if !found_eoi {
                    break;
                }
            } else {
                i += 1;
            }
        }
        best
    };

    if let Some((start, end)) = find_best(&buf) {
        return Some(buf[start..end].to_vec());
    }
    if buf.len() < INITIAL_SCAN {
        return None;
    }

    let prev_len = buf.len();
    buf.resize(MAX_SCAN, 0);
    let extra = file.read(&mut buf[prev_len..]).ok()?;
    buf.truncate(prev_len + extra);
    find_best(&buf).map(|(start, end)| buf[start..end].to_vec())
}

/// Detect and crop ugly transparent or uniform solid-color top/bottom letterbox
/// bars commonly baked into embedded audio cover art (e.g. YouTube 16:9 art
/// padded to 1:1 with white/gray/black/transparent bars).
/// Conservative: only trims when top/bottom bands are transparent OR both top
/// and bottom have matching uniform solid bars (>= 6% of height each, <= 35%).
pub fn trim_cover_letterbox_bars(img: &image::DynamicImage) -> image::DynamicImage {
    use image::GenericImageView;
    let (w, h) = img.dimensions();
    if w < 32 || h < 32 {
        return img.clone();
    }

    let rgba = img.to_rgba8();
    let max_trim = ((h as f32) * 0.35) as u32;
    let min_bar = ((h as f32) * 0.06).ceil() as u32;

    // Step 1: check for transparent top/bottom padding first
    let is_row_transparent = |y: u32| -> bool {
        let step = (w / 32).max(1);
        let mut x = 0;
        while x < w {
            if rgba.get_pixel(x, y).0[3] >= 16 {
                return false;
            }
            x += step;
        }
        true
    };

    let mut top = 0u32;
    while top < max_trim && is_row_transparent(top) {
        top += 1;
    }
    let mut bottom = 0u32;
    while bottom < max_trim && is_row_transparent(h - 1 - bottom) {
        bottom += 1;
    }

    if (top >= min_bar || bottom >= min_bar) && h.saturating_sub(top + bottom) >= h / 3 {
        return img.crop_imm(0, top, w, h - top - bottom);
    }

    // Step 2: check for matching uniform solid-color bars on BOTH top and bottom
    let sample_row_uniform = |y: u32| -> Option<[u8; 3]> {
        let p0 = rgba.get_pixel(w / 2, y).0;
        let (r0, g0, b0) = (p0[0] as i16, p0[1] as i16, p0[2] as i16);
        let step = (w / 32).max(1);
        let mut x = 0;
        while x < w {
            let p = rgba.get_pixel(x, y).0;
            if (p[0] as i16 - r0).abs() > 14
                || (p[1] as i16 - g0).abs() > 14
                || (p[2] as i16 - b0).abs() > 14
            {
                return None;
            }
            x += step;
        }
        Some([p0[0], p0[1], p0[2]])
    };

    let top_color = match sample_row_uniform(0) {
        Some(c) => c,
        None => return img.clone(),
    };
    let bot_color = match sample_row_uniform(h - 1) {
        Some(c) => c,
        None => return img.clone(),
    };
    // Both top and bottom bars must match in color
    if (top_color[0] as i16 - bot_color[0] as i16).abs() > 16
        || (top_color[1] as i16 - bot_color[1] as i16).abs() > 16
        || (top_color[2] as i16 - bot_color[2] as i16).abs() > 16
    {
        return img.clone();
    }

    let row_matches_color = |y: u32, ref_c: [u8; 3]| -> bool {
        match sample_row_uniform(y) {
            Some(c) => {
                (c[0] as i16 - ref_c[0] as i16).abs() <= 16
                    && (c[1] as i16 - ref_c[1] as i16).abs() <= 16
                    && (c[2] as i16 - ref_c[2] as i16).abs() <= 16
            }
            None => false,
        }
    };

    let mut t_bar = 0u32;
    while t_bar < max_trim && row_matches_color(t_bar, top_color) {
        t_bar += 1;
    }
    let mut b_bar = 0u32;
    while b_bar < max_trim && row_matches_color(h - 1 - b_bar, bot_color) {
        b_bar += 1;
    }

    if t_bar >= min_bar && b_bar >= min_bar && h.saturating_sub(t_bar + b_bar) >= h / 3 {
        return img.crop_imm(0, t_bar, w, h - t_bar - b_bar);
    }

    img.clone()
}

/// Decode in-memory image bytes via WIC at a bounded intermediate size into
/// RGBA8 so cover-art bar detection never allocates full-resolution buffers.
fn decode_bytes_wic_to_rgba(bytes: &[u8], max_side: u32) -> Result<image::DynamicImage, String> {
    if bytes.is_empty() {
        return Err("Empty image buffer".into());
    }
    with_wic_factory(|factory| unsafe {
        let stream = factory
            .CreateStream()
            .map_err(|e| format!("WIC CreateStream: {e}"))?;
        stream
            .InitializeFromMemory(bytes)
            .map_err(|e| format!("WIC InitializeFromMemory: {e}"))?;
        let decoder = factory
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
            .map_err(|e| format!("WIC CreateDecoderFromStream: {e}"))?;
        let frame = decoder
            .GetFrame(0)
            .map_err(|e| format!("WIC GetFrame(0): {e}"))?;
        let mut w = 0u32;
        let mut h = 0u32;
        frame
            .GetSize(&mut w, &mut h)
            .map_err(|e| format!("WIC GetSize: {e}"))?;
        if w == 0 || h == 0 || w > IMAGE_MAX_DIMENSION || h > IMAGE_MAX_DIMENSION {
            return Err("Cover art dimensions out of safe bounds".into());
        }
        let (nw, nh) = compute_short_side_dims(w, h, max_side);
        let source: IWICBitmapSource = if nw < w || nh < h {
            let scaler = factory
                .CreateBitmapScaler()
                .map_err(|e| format!("WIC CreateBitmapScaler: {e}"))?;
            scaler
                .Initialize(&frame, nw, nh, WICBitmapInterpolationModeFant)
                .map_err(|e| format!("WIC Scaler: {e}"))?;
            scaler.cast().map_err(|e| format!("WIC cast scaler: {e}"))?
        } else {
            frame.cast().map_err(|e| format!("WIC cast frame: {e}"))?
        };
        let converter = factory
            .CreateFormatConverter()
            .map_err(|e| format!("WIC CreateFormatConverter: {e}"))?;
        converter
            .Initialize(
                &source,
                &windows::Win32::Graphics::Imaging::GUID_WICPixelFormat32bppRGBA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .map_err(|e| format!("WIC FormatConverter(RGBA): {e}"))?;
        let stride = nw
            .checked_mul(4)
            .ok_or_else(|| "Stride overflow".to_string())?;
        let len = (stride as usize)
            .checked_mul(nh as usize)
            .ok_or_else(|| "Buffer overflow".to_string())?;
        let mut rgba = vec![0u8; len];
        converter
            .CopyPixels(std::ptr::null(), stride, &mut rgba)
            .map_err(|e| format!("WIC CopyPixels(RGBA): {e}"))?;
        image::RgbaImage::from_raw(nw, nh, rgba)
            .map(image::DynamicImage::ImageRgba8)
            .ok_or_else(|| "Invalid RGBA buffer".into())
    })
}

/// Decode raw cover-art bytes at bounded size via WIC, trim ugly
/// transparent/letterbox bars, flatten alpha over black, and encode as a crisp
/// JPEG (bounded to `max_short_side`).
pub fn clean_cover_art_bytes_to_jpeg(bytes: &[u8], max_short_side: u32) -> Result<Vec<u8>, String> {
    let probe_size = max_short_side.max(512).min(768);
    let decoded = decode_bytes_wic_to_rgba(bytes, probe_size)
        .or_else(|_| crate::util::decode_image_bytes(bytes))?;
    let trimmed = trim_cover_letterbox_bars(&decoded);
    encode_dynamic_image_fast_jpeg(&trimmed, max_short_side)
}
