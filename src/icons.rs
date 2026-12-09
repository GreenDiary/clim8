use crate::http;
use crate::models::WeatherSnapshot;
use crate::settings;
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap, ID2D1RenderTarget, D2D1_BITMAP_PROPERTIES,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnLoad,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};

pub const SETTINGS_ICON_LOCATION: &[u8] = include_bytes!("../assets/icons/settings-location.png");
pub const SETTINGS_ICON_TEMP: &[u8] = include_bytes!("../assets/icons/settings-temperature.png");
pub const SETTINGS_ICON_STARTUP: &[u8] =
    include_bytes!("../assets/icons/settings-start-with-windows.png");
pub const SETTINGS_ICON_REFRESH: &[u8] =
    include_bytes!("../assets/icons/settings-refresh-weather.png");

pub fn icon_cache_dir() -> PathBuf {
    settings::app_data_dir().join("icon-cache")
}

pub fn create_wic_factory() -> Option<IWICImagingFactory> {
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok() }
}

fn icon_slug(icon_base_uri: &str) -> Option<String> {
    let trimmed = icon_base_uri.trim();
    if trimmed.is_empty() {
        return None;
    }
    let slug = trimmed.rsplit('/').next()?.trim();
    let safe: String = slug
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    if safe.is_empty() {
        None
    } else {
        Some(safe)
    }
}

pub fn cache_path_for_uri(icon_base_uri: &str, dark_mode: bool) -> Option<PathBuf> {
    let safe = icon_slug(icon_base_uri)?;
    let suffix = if dark_mode { "_dark" } else { "_light" };
    Some(icon_cache_dir().join(format!("{safe}{suffix}.png")))
}

fn is_night_moon_icon(icon_base_uri: &str, is_night: bool) -> bool {
    let lower = icon_base_uri.trim_end_matches('/').to_ascii_lowercase();
    is_night
        || lower.contains("night")
        || lower.ends_with("/clear")
        || lower.ends_with("/mostly_clear")
        || lower.ends_with("/partly_clear")
}

/// Ensures every Google Weather icon referenced in `snapshot` is downloaded
/// once (both dark and light variants) and cached under `%LOCALAPPDATA%\Clim8\icon-cache\`.
pub fn prefetch_snapshot_icons(snapshot: &WeatherSnapshot) {
    let mut uris = HashSet::new();
    if !snapshot.current.icon_base_uri.is_empty() {
        uris.insert(snapshot.current.icon_base_uri.clone());
    }
    for d in &snapshot.days {
        if !d.icon_base_uri.is_empty() {
            uris.insert(d.icon_base_uri.clone());
        }
    }

    let _ = fs::create_dir_all(icon_cache_dir());

    for base_uri in uris {
        let base = base_uri.trim_end_matches('/');
        for dark_mode in [true, false] {
            let Some(path) = cache_path_for_uri(base, dark_mode) else {
                continue;
            };
            if path.exists() {
                continue;
            }
            let url = if dark_mode {
                format!("{base}_dark.png")
            } else {
                format!("{base}.png")
            };
            let bytes = http::get_bytes(&url, &[])
                .or_else(|_| http::get_bytes(&format!("{base}.png"), &[]));
            if let Ok(png_bytes) = bytes {
                let tmp = path.with_extension("png.tmp");
                if fs::write(&tmp, png_bytes).is_ok() {
                    let _ = fs::rename(&tmp, &path);
                }
            }
        }
    }
}

/// Decodes raw PNG bytes into a Direct2D `ID2D1Bitmap` using a reusable WIC factory.
pub fn load_png_bitmap(
    wic: &IWICImagingFactory,
    target: &ID2D1RenderTarget,
    png_bytes: &[u8],
) -> Option<ID2D1Bitmap> {
    load_png_bitmap_internal(wic, target, png_bytes, false)
}

pub fn load_cached_weather_icon(
    wic: &IWICImagingFactory,
    target: &ID2D1RenderTarget,
    icon_base_uri: &str,
    dark_mode: bool,
    is_night: bool,
) -> Option<ID2D1Bitmap> {
    let path = cache_path_for_uri(icon_base_uri, dark_mode)
        .or_else(|| cache_path_for_uri(icon_base_uri, !dark_mode))?;
    let bytes = fs::read(path).ok()?;
    let tint_moon = is_night_moon_icon(icon_base_uri, is_night);
    load_png_bitmap_internal(wic, target, &bytes, tint_moon)
}

fn load_png_bitmap_internal(
    factory: &IWICImagingFactory,
    target: &ID2D1RenderTarget,
    png_bytes: &[u8],
    recolor_yellow_moon_to_blue_purple: bool,
) -> Option<ID2D1Bitmap> {
    unsafe {
        let stream = factory.CreateStream().ok()?;
        stream.InitializeFromMemory(png_bytes).ok()?;
        let decoder = factory
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad)
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let converter = factory.CreateFormatConverter().ok()?;
        converter
            .Initialize(
                &frame,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .ok()?;

        if !recolor_yellow_moon_to_blue_purple {
            return target.CreateBitmapFromWicBitmap(&converter, None).ok();
        }

        // Google Maps Weather API (`maps.gstatic.com/weather/v1`) serves a yellow crescent moon,
        // whereas Google/Pixel Weather v4 uses a soft blue-purple gradient moon (#B5C8FF -> #7C7EF6).
        // Recolor warm yellow moon pixels in-place while preserving exact anti-aliasing and clouds.
        let mut w: u32 = 0;
        let mut h: u32 = 0;
        converter.GetSize(&mut w, &mut h).ok()?;
        if w == 0 || h == 0 {
            return None;
        }
        let stride = w * 4;
        let mut buf = vec![0u8; (stride * h) as usize];
        converter.CopyPixels(std::ptr::null(), stride, &mut buf).ok()?;

        for y in 0..h {
            let ty = y as f32 / (h.max(1) as f32);
            for x in 0..w {
                let idx = ((y * w + x) * 4) as usize;
                let a = buf[idx + 3];
                if a == 0 {
                    continue;
                }
                let af = a as f32 / 255.0;
                // Unpremultiply BGRA
                let b = (buf[idx] as f32 / af).min(255.0);
                let g = (buf[idx + 1] as f32 / af).min(255.0);
                let r = (buf[idx + 2] as f32 / af).min(255.0);

                // Detect yellow/gold moon pixels (high R & G, low B) without touching white/gray clouds
                if r > 175.0 && g > 130.0 && (r - b) > 70.0 && (g - b) > 45.0 {
                    let tx = x as f32 / (w.max(1) as f32);
                    let t = (0.6 * ty + 0.4 * tx).clamp(0.0, 1.0);
                    // Official Google/Pixel Weather blue-purple moon gradient:
                    // top-left soft periwinkle (#BACBFF) -> bottom-right indigo-violet (#7B78F2)
                    let nr = (186.0 * (1.0 - t) + 123.0 * t).clamp(0.0, 255.0);
                    let ng = (203.0 * (1.0 - t) + 120.0 * t).clamp(0.0, 255.0);
                    let nb = (255.0 * (1.0 - t) + 242.0 * t).clamp(0.0, 255.0);

                    // Re-premultiply BGRA
                    buf[idx] = (nb * af).round().clamp(0.0, 255.0) as u8;
                    buf[idx + 1] = (ng * af).round().clamp(0.0, 255.0) as u8;
                    buf[idx + 2] = (nr * af).round().clamp(0.0, 255.0) as u8;
                }
            }
        }

        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        target
            .CreateBitmap(
                D2D_SIZE_U {
                    width: w,
                    height: h,
                },
                Some(buf.as_ptr() as *const std::ffi::c_void),
                stride,
                &props,
            )
            .ok()
    }
}
