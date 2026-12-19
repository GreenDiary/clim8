# clim8 for Windows (`v2.2.2`)

An ultra-lightweight native Windows system-tray weather card written in **Rust** (`Win32` + `Direct2D` + `DirectWrite` + `WIC` + `WinHTTP` + `WinRT Geolocation` + `Native Wi-Fi`), powered by the [Google Weather API](https://developers.google.com/maps/documentation/weather).

Zero external runtimes, zero WebView/Chromium overhead, and a self-contained footprint of **~300 KB** using **~5–6 MB RAM** while active. See [`ARCHITECTURE.md`](ARCHITECTURE.md) for the full technical design, API caching rules, and engineering reference.

## Screenshots

| Weather Card (Dark) | Settings Panel | Tray Menu |
| :---: | :---: | :---: |
| ![Clim8 Weather Card](assets/screenshots/weather-card.png) | ![Clim8 Settings Panel](assets/screenshots/clim8-settings.png) | ![Clim8 Tray Menu](assets/screenshots/tray-menu.png) |

### Verified Resource Footprint

| Active RAM & CPU (Task Manager) | Packaged Size |
| :---: | :---: |
| ![Clim8 Task Manager RAM](assets/screenshots/task-manager-ram.png) | ![Clim8 Packaged Size](assets/screenshots/binary-size.png) |

## Quick Install (Windows x64)

Download **`Clim8-Setup-v2.2.2.exe`** (or the standalone portable **`Clim8.exe`**) from the [Releases](https://github.com/GreenDiary/clim8/releases) page. No runtime or administrator privileges required.

- **Install location**: `%LOCALAPPDATA%\Programs\Clim8` with a Start Menu shortcut and optional Desktop shortcut.
- **API key page**: Paste your Google Weather API key during setup to save it as `CLIM8_GOOGLE_WEATHER_API_KEY` in your Windows user environment.
- **Silent install**: Run `Clim8-Setup-v2.2.2.exe /S`.
- **Automatic updates**: Checks GitHub Releases in the background (every 6 hours), verifies the `SHA256SUMS.txt` checksum and PE header, and atomically swaps `Clim8.exe` when idle or on card close—with automatic rollback if anything fails.
- **Clean upgrades & uninstall**: Automatically stops any running instance before upgrading or uninstalling, removes the Windows startup entry on uninstall, and asks before deleting `%LOCALAPPDATA%\Clim8`.

## API Key Setup

Clim8 never stores or embeds an API key in source code or release binaries. It reads `CLIM8_GOOGLE_WEATHER_API_KEY` from your Windows user environment and sends it via Google's `x-goog-api-key` header.

To set or update the key manually in PowerShell (then restart Clim8):

```powershell
[Environment]::SetEnvironmentVariable('CLIM8_GOOGLE_WEATHER_API_KEY', 'YOUR_API_KEY', 'User')
```

Works out of the box with a card-free **Google Maps Demo Key** (**Weather API** + **Geocoding API v4**), or a standard Google Cloud key restricted to the **Weather API** and **Geocoding API** (plus optional **Geolocation API** for Wi-Fi BSSID triangulation).

## Controls & Refresh Behavior

- **Single-click tray icon**: Opens the weather card.
- **Right-click or double-click tray icon**: Opens the compact **Open clim8 / Settings / Quit** menu.
- **Drag background**: Moves the weather card and remembers its position.
- **Click temperature / condition**: Toggles between **°C** and **°F**.
- **Click location text**: Refreshes weather if you've pinned a custom location, or forces a fresh auto-detect fix (high-accuracy WinRT Geolocation + Wi-Fi BSSID scan) when using automatic location.
- **Settings panel**: Click **Location** to type any city, town, locality, or PIN/postal code (resolved via Google Geocoding API v4 on your existing Maps Demo Key, with a free OpenStreetMap Nominatim fallback) or switch back to **Auto** detection; switch units, toggle **Dark / Light mode**, toggle **Start with Windows**, or trigger a manual weather refresh.
- **Smart split caching & zero idle polling**:
  - **Tray idle (card closed)**: Stops weather polling timers and trims working set—zero background weather API calls.
  - **On open**: Reuses cached weather from `%LOCALAPPDATA%\Clim8\settings.json` with **0 API calls** if under **10 minutes** old.
  - **Normal refresh (every 15 min while open)**: Calls only **`currentConditions:lookup`** (**1 API call**).
  - **Daily forecast & sun events**: Reuses **`forecast/days:lookup`** (7-day forecast + sunrise/sunset) for **12 hours**, refreshing automatically when 12 hours pass, the local date rolls past midnight, or your location shifts by > ~200 m.
  - **Google Weather icons**: Downloads official dark/light PNGs once into `%LOCALAPPDATA%\Clim8\icon-cache\` with native blue-purple crescent moon tinting for nighttime skies.

## Building from Source

Requires the Rust stable toolchain targeting `x86_64-pc-windows-msvc`:

```powershell
cargo build --release --target x86_64-pc-windows-msvc
```

The stripped, LTO-optimized binary is written to `target\x86_64-pc-windows-msvc\release\Clim8.exe`. See [`ARCHITECTURE.md`](ARCHITECTURE.md) for engineering details and [Releases](https://github.com/GreenDiary/clim8/releases) for version history.
