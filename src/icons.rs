use crate::http;
use crate::models::WeatherSnapshot;
use crate::settings;
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use windows::Win32::Graphics::Direct2D::{ID2D1Bitmap, ID2D1RenderTarget};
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

/// Converts a Google Weather `iconBaseUri` (e.g. `https://maps.gstatic.com/weather/v1/partly_cloudy`)
/// into a safe local cache filename for its dark-mode PNG (`partly_cloudy_dark.png`).
pub fn cache_path_for_uri(icon_base_uri: &str) -> Option<PathBuf> {
    let trimmed = icon_base_uri.trim();
    if trimmed.is_empty() {
        return None;
    }
    let slug = trimmed.rsplit('/').next()?.trim();
    if slug.is_empty() {
        return None;
    }
    let safe: String = slug
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    if safe.is_empty() {
        return None;
    }
    Some(icon_cache_dir().join(format!("{safe}_dark.png")))
}

/// Ensures every Google Weather dark-mode icon referenced in `snapshot` is downloaded
/// once and cached on disk under `%LOCALAPPDATA%\Clim8\icon-cache\`.
pub fn prefetch_snapshot_icons(snapshot: &WeatherSnapshot) {
    let mut uris = HashSet::new();
    if !snapshot.current.icon_base_uri.is_empty() {
        uris.insert(snapshot.current.icon_base_uri.clone());
    }
    for h in &snapshot.hours {
        if !h.icon_base_uri.is_empty() {
            uris.insert(h.icon_base_uri.clone());
        }
    }
    for d in &snapshot.days {
        if !d.icon_base_uri.is_empty() {
            uris.insert(d.icon_base_uri.clone());
        }
    }

    let _ = fs::create_dir_all(icon_cache_dir());

    for base_uri in uris {
        let Some(path) = cache_path_for_uri(&base_uri) else {
            continue;
        };
        if path.exists() {
            continue;
        }
        // Official Google Weather dark-mode icon URI: `{iconBaseUri}_dark.png`
        let dark_url = format!("{}_dark.png", base_uri.trim_end_matches('/'));
        let bytes = http::get_bytes(&dark_url, &[])
            .or_else(|_| http::get_bytes(&format!("{}.png", base_uri.trim_end_matches('/')), &[]));
        if let Ok(png_bytes) = bytes {
            let tmp = path.with_extension("png.tmp");
            if fs::write(&tmp, png_bytes).is_ok() {
                let _ = fs::rename(&tmp, &path);
            }
        }
    }
}

/// Decodes raw PNG bytes into a Direct2D `ID2D1Bitmap` using Windows Imaging Component (WIC).
pub fn load_png_bitmap(target: &ID2D1RenderTarget, png_bytes: &[u8]) -> Option<ID2D1Bitmap> {
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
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
        target.CreateBitmapFromWicBitmap(&converter, None).ok()
    }
}

pub fn load_cached_weather_icon(
    target: &ID2D1RenderTarget,
    icon_base_uri: &str,
) -> Option<ID2D1Bitmap> {
    let path = cache_path_for_uri(icon_base_uri)?;
    let bytes = fs::read(path).ok()?;
    load_png_bitmap(target, &bytes)
}
