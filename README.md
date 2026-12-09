# clim8 for Windows (`v2.1.4`)

An ultra-lightweight native Windows system-tray weather card written in **Rust** (`Win32` + `Direct2D` + `DirectWrite` + `WIC` + `WinHTTP` + `WinRT Geolocation`), powered by the [Google Weather API](https://developers.google.com/maps/documentation/weather).

Zero external runtimes, zero WebView/Chromium overhead, and a self-contained footprint of **~290 KB** using **~5.3 MB RAM** while active.

## Screenshots

| Weather Card (Dark) | Settings Panel | Tray Menu |
| :---: | :---: | :---: |
| ![Clim8 Weather Card](assets/screenshots/weather-card.png) | ![Clim8 Settings Panel](assets/screenshots/clim8-settings.png) | ![Clim8 Tray Menu](assets/screenshots/tray-menu.png) |

### Verified Resource Footprint

| Active RAM & CPU (Task Manager) | Packaged Size |
| :---: | :---: |
| ![Clim8 Task Manager RAM](assets/screenshots/task-manager-ram.png) | ![Clim8 Packaged Size](assets/screenshots/binary-size.png) |

| Metric | v1.0 (C# / .NET 10 WPF) | v2.1.x (Native Rust) |
| --- | --- | --- |
| **Active RAM** | 50–60 MB | **~5.3 MB** |
| **Idle CPU** | 0% | **0%** |
| **Packaged Size** | ~200 MB installed (55 MB installer) | **~290 KB** |
| **API Calls / Refresh** | 3 calls | **1 call** normal (2 calls once / 12h) |

## Quick Install (Windows x64)

Download **`Clim8-Setup-v2.1.4.exe`** (or the standalone portable **`Clim8.exe`**) from the [Releases](https://github.com/GreenDiary/clim8/releases) page. No runtime needs to be installed and no administrator privileges are required.

- **Install location**: `%LOCALAPPDATA%\Programs\Clim8` with a Start Menu shortcut and optional Desktop shortcut.
- **API key page**: Paste your Google Weather API key during setup to save it to your Windows account as `CLIM8_GOOGLE_WEATHER_API_KEY`.
- **Silent install**: Run `Clim8-Setup-v2.1.4.exe /S`.
- **Clean upgrades & uninstall**: Automatically stops any running tray instance before upgrading or uninstalling, removes the Windows startup entry on uninstall, and asks before deleting `%LOCALAPPDATA%\Clim8`.

## API Key Setup

Clim8 never stores or embeds an API key in source code or release binaries. It reads `CLIM8_GOOGLE_WEATHER_API_KEY` from your Windows user environment and sends it via Google's `x-goog-api-key` header.

To set or update the key manually in PowerShell (then restart Clim8):

```powershell
[Environment]::SetEnvironmentVariable('CLIM8_GOOGLE_WEATHER_API_KEY', 'YOUR_API_KEY', 'User')
```

Restrict your key to the **Weather API** in Google Cloud Console.

## Controls, Location & Refresh Behavior

- **Single-click tray icon**: Opens the weather card.
- **Right-click or double-click tray icon**: Opens the compact **Open clim8 / Settings / Quit** menu.
- **Drag background**: Moves the weather card and remembers its position.
- **Click temperature / condition** (e.g., `23°C Sunny`): Toggles between **°C** and **°F**.
- **Click city name**: Refreshes weather immediately.
- **Settings panel**: Refresh device location, switch temperature units, toggle **Dark / Light mode**, toggle **Start with Windows**, or trigger a manual refresh.
- **Location name**: Uses Windows Geolocation (`CivicAddress`) with automatic reverse-geocoding fallback so the card displays your real city name.
- **Smart caching & zero idle polling**:
  - **Tray idle (card closed)**: Releases Direct2D/DirectWrite factories, calls `CoFreeUnusedLibraries`, and trims the working set—zero background API polling.
  - **On open**: Uses cached weather from `%LOCALAPPDATA%\Clim8\settings.json` with **0 API calls** if under **10 minutes** old; refreshes automatically if stale.
  - **While open**: Refreshes `currentConditions:lookup` every **15 minutes** (**1 API call**), and reuses `forecast/days:lookup` (7-day forecast + sunrise/sunset) for **12 hours** (or until the local calendar date or location changes).
  - **Google Weather icons**: Downloads official dark/light PNG icons once into `%LOCALAPPDATA%\Clim8\icon-cache\` and caches decoded Direct2D bitmaps per open window with Google/Pixel Weather's blue-purple crescent moon tint for nighttime skies.

## Building from Source

Requires the Rust stable toolchain targeting `x86_64-pc-windows-msvc`:

```powershell
cargo build --release --target x86_64-pc-windows-msvc
```

The stripped, LTO-optimized executable is built at `target\x86_64-pc-windows-msvc\release\Clim8.exe`. Pushing a `v*` tag triggers `.github/workflows/release.yml` to compile `Clim8.exe`, build the NSIS installer, and publish a GitHub Release automatically.

## Changelog

### `v2.1.4`
- **Split API caching (~1 API call per refresh)**: Normal refreshes (10-minute cache on open, 15-minute timer while open) now call only `currentConditions:lookup` (1 API call), while `forecast/days:lookup` (7-day forecast + sunrise/sunset) is cached for **12 hours** and automatically refreshed whenever 12 hours pass, the local date rolls over past midnight, or your location changes.

### `v2.1.3`
- **Fixed close-and-reopen RAM jump (24 MB → ~5–6 MB)**:
  - Switched `LayeredSurface` from `D2D1_RENDER_TARGET_TYPE_DEFAULT` to `D2D1_RENDER_TARGET_TYPE_SOFTWARE` so Direct2D never loads GPU/D3D11 driver contexts for the static weather card.
  - Stopped destroying and recreating `ID2D1Factory`/`IDWriteFactory` on every close/reopen (avoiding Direct2D/DirectWrite heap churn).
  - Released `IWICImagingFactory` immediately after icon decoding instead of holding it open per window.
  - Trimmed the Windows working set right after initial card, settings, and tray menu paint so cached reopens (`< 10 min`) stay flat at ~5–6 MB instead of holding ~24 MB of startup pages.

### `v2.1.2`
- **Glanceable temperature hierarchy**: Enlarged the current temperature (`29px` Bold) and placed it first beside a smaller weather condition label (`14.5px`) so peripheral vision catches the temperature immediately.
- **Long-text auto-fit & ellipsis safeguards**: Added automatic font-size stepping (`14.5 → 13.0 → 11.5px`) plus single-line DirectWrite ellipsis (`…`) trimming for long weather descriptions and long city names (on both the weather card and Settings panel).
- **Flat long-term RAM (fixed 5 MB → 25 MB creep)**:
  - Reused a single per-window `LayeredSurface` (GDI DIB + `ID2D1DCRenderTarget`), a single `IWICImagingFactory`, and cached `ID2D1Bitmap` icons across hover/click repaints instead of reallocating and re-decoding 8 PNGs from disk on every mouse move.
  - Fixed a GDI `HICON` handle leak by registering window classes once via `std::sync::Once`.
  - Lazily initialized and released `ID2D1Factory` / `IDWriteFactory` when tray-idle and invoked `CoFreeUnusedLibraries()` + working-set trim after background weather/location refreshes.

### `v2.1.1`
- **Tighter text-fitted hover pills**: Dynamically measured `Clear 16°C` and location hit/hover regions using DirectWrite (`IDWriteTextLayout::GetMetrics`) to eliminate excess right-side padding.
- **Compact tray menu**: Cropped the tray context popup to `118×114` DIP with snug padding sized cleanly for its three actions.
- **Tighter Wind metric alignment**: Dynamically positioned the `Wind:` label right beside its speed value.
- **Blue-purple moon fix**: Expanded nighttime icon detection to handle Google Weather's `/clear` slug and `isDaytime: false` flag so clear-night moons always render in Pixel/Google Weather's blue-purple gradient.
- **Clean upgrades**: Updated `installer/clim8.nsi` to stop any running `Clim8.exe` instance automatically before installing an update.
- **Repository polish**: Added verified `v2.1.1` UI, Task Manager RAM (`5.3 MB`), and binary size (`290 KB`) screenshots to `README.md`.

### `v2.1.0`
- **Modern weather card redesign**: Rebuilt the card layout with a rounded hero surface, sunrise/daylight/sunset pill (`sunEvents`), `Rain: XX%` pill, `Humidity` & `Wind` row, and a 7-day vertical capsule forecast (`Today` + next 6 days).
- **Light & Dark mode**: Added a live **Dark mode** toggle in Settings that themes the weather card, settings panel, and tray menu and persists `IsDarkMode` in `settings.json`.
- **33% fewer API calls**: Replaced the 3-endpoint fetch with 2 concurrent calls (`currentConditions:lookup` + 7-day `forecast/days:lookup`).
- **Blue-purple night moon tinting**: Added native in-memory WIC pixel tinting to match Pixel/Google Weather's blue-purple moon style without bundling third-party icon packs.
- **Single-run GitHub Actions releases**: Scoped `.github/workflows/release.yml` to `v*` tags and `workflow_dispatch` with automatic NSIS setup.

### `v2.0.0`
- **Full C#/.NET → Rust migration**: Rewrote Clim8 from scratch using native Win32, Direct2D, DirectWrite, WIC, WinHTTP, and WinRT Geolocation—dropping active RAM from 50–60 MB to ~5 MB and packaged size from ~200 MB to under 1 MB.
- **Official Google Weather icons**: Replaced all 83 legacy `ammap.com` SVG/PNG assets with on-demand `iconBaseUri` caching in `%LOCALAPPDATA%\Clim8\icon-cache\`.
- **Real city name detection**: Resolved actual city names via Windows `CivicAddress` + reverse-geocoding fallback instead of static `Current location`.
- **Asset & code cleanup**: Compressed `clim8.ico` from 362 KB to ~33 KB, embedded the 4 tiny settings PNGs directly inside the executable, removed all duplicate SVGs and C#/XAML files, and added Per-Monitor DPI v2 support.

### `v1.0.0`
- Initial C# / .NET 10 WPF + WinForms release with dark forecast card, settings panel, tray menu, and Google Weather API integration.
