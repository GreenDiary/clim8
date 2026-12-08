# clim8 for Windows (`v2.0.0` — Native Rust)

An ultra-lightweight native Windows desktop weather card built in **Rust (Win32 + Direct2D + DirectWrite + WIC + WinHTTP)** featuring a dark rounded forecast card, a matching settings panel, a rounded system tray menu, and the latest **Google Weather dark-mode icons** powered by the [Google Weather API](https://developers.google.com/maps/documentation/weather).

## What Changed in v2.0 (C#/.NET → Rust)

- **Ultra-low RAM**: ~2–4 MB idle in the system tray and ~10–16 MB active while the weather card is open (down from 50–60 MB in .NET/WPF).
- **Tiny footprint**: Single self-contained `Clim8.exe` (~2–3.5 MB, down from ~200 MB installed / 55 MB installer).
- **Latest Google Weather icons**: Automatically fetches and caches official dark-mode icons (`iconBaseUri + _dark.png`) directly from Google Weather in `%LOCALAPPDATA%\Clim8\icon-cache\`.
- **Real location name**: Uses Windows Geolocation (`CivicAddress`) with automatic reverse-geocoding fallback so the card shows your actual city name instead of `Current location`.
- **Improved readability**: Weather card typography increased by 2–3 px across all labels and temperatures.
- **Zero asset bloat**: Removed all 83 legacy `ammap.com` icon files and duplicate SVGs, compressed `clim8.ico` from 362 KB to ~33 KB, and embedded the 4 tiny settings icons directly inside the binary.

## Screenshots

| Weather Forecast Card | Settings Panel |
| :---: | :---: |
| ![Clim8 Weather Card](assets/screenshots/weather-card.png) | ![Clim8 Settings Panel](assets/screenshots/clim8-settings.png) |

## Quick Install (Windows x64)

Download `Clim8-Setup-v2.0.0.exe` (or the portable `Clim8.exe`) from the **Releases** page. No runtime needs to be installed and no admin rights are required.

- **Install location**: `%LOCALAPPDATA%\Programs\Clim8`
- **API key**: Paste your Google Weather API key on the installer's API key page, or set it in PowerShell:
  ```powershell
  [Environment]::SetEnvironmentVariable('CLIM8_GOOGLE_WEATHER_API_KEY', 'YOUR_API_KEY', 'User')
  ```
- **Silent install**: `Clim8-Setup-v2.0.0.exe /S`

## Building from Source (or GitHub Actions)

```powershell
cargo build --release --target x86_64-pc-windows-msvc
```

The release binary is output at `target\x86_64-pc-windows-msvc\release\Clim8.exe`. Pushing to `main` or tagging `v*` automatically builds both `Clim8.exe` and the NSIS installer via `.github/workflows/release.yml`.
