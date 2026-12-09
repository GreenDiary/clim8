# clim8 for Windows (`v2.1.4`)

An ultra-lightweight native Windows system-tray weather card written in **Rust** (`Win32` + `Direct2D` + `DirectWrite` + `WIC` + `WinHTTP` + `WinRT Geolocation`), powered by the [Google Weather API](https://developers.google.com/maps/documentation/weather).

Zero external runtimes, zero WebView/Chromium overhead, and a self-contained footprint of **~290 KB** using **~5–6 MB RAM** while active.

## Screenshots

| Weather Card (Dark) | Settings Panel | Tray Menu |
| :---: | :---: | :---: |
| ![Clim8 Weather Card](assets/screenshots/weather-card.png) | ![Clim8 Settings Panel](assets/screenshots/clim8-settings.png) | ![Clim8 Tray Menu](assets/screenshots/tray-menu.png) |

### Verified Resource Footprint

| Active RAM & CPU (Task Manager) | Packaged Size |
| :---: | :---: |
| ![Clim8 Task Manager RAM](assets/screenshots/task-manager-ram.png) | ![Clim8 Packaged Size](assets/screenshots/binary-size.png) |

| Metric | v1.0 (C# / .NET 10 WPF) | v2.1.4 (Native Rust) |
| --- | --- | --- |
| **Active RAM** | 50–60 MB | **~5–6 MB** |
| **Idle CPU** | 0% | **0%** |
| **Packaged Size** | ~200 MB installed (55 MB installer) | **~290 KB** |
| **API Calls / Refresh** | 3 calls | **1 call** normal (2 calls once / 12h) |

## Quick Install (Windows x64)

Download **`Clim8-Setup-v2.1.4.exe`** (or the standalone portable **`Clim8.exe`**) from the [Releases](https://github.com/GreenDiary/clim8/releases) page. No runtime or administrator privileges required.

- **Install location**: `%LOCALAPPDATA%\Programs\Clim8` with a Start Menu shortcut and optional Desktop shortcut.
- **API key page**: Paste your Google Weather API key during setup to save it as `CLIM8_GOOGLE_WEATHER_API_KEY` in your Windows user environment.
- **Silent install**: Run `Clim8-Setup-v2.1.4.exe /S`.
- **Clean upgrades & uninstall**: Automatically stops any running instance before upgrading or uninstalling, removes the Windows startup entry on uninstall, and asks before deleting `%LOCALAPPDATA%\Clim8`.

## API Key Setup

Clim8 never stores or embeds an API key in source code or release binaries. It reads `CLIM8_GOOGLE_WEATHER_API_KEY` from your Windows user environment and sends it via Google's `x-goog-api-key` header.

To set or update the key manually in PowerShell (then restart Clim8):

```powershell
[Environment]::SetEnvironmentVariable('CLIM8_GOOGLE_WEATHER_API_KEY', 'YOUR_API_KEY', 'User')
```

Restrict your key to the **Weather API** in Google Cloud Console.

## Controls & Refresh Behavior

- **Single-click tray icon**: Opens the weather card.
- **Right-click or double-click tray icon**: Opens the compact **Open clim8 / Settings / Quit** menu.
- **Drag background**: Moves the weather card and remembers its position.
- **Click temperature / condition**: Toggles between **°C** and **°F**.
- **Click city name**: Refreshes weather immediately.
- **Settings panel**: Refresh device location, switch units, toggle **Dark / Light mode**, toggle **Start with Windows**, or trigger a manual refresh.
- **Smart split caching & zero idle polling**:
  - **Tray idle (card closed)**: Stops all timers and trims working set—zero background API calls.
  - **On open**: Reuses cached weather from `%LOCALAPPDATA%\Clim8\settings.json` with **0 API calls** if under **10 minutes** old.
  - **Normal refresh (every 15 min while open)**: Calls only **`currentConditions:lookup`** (**1 API call**).
  - **Daily forecast & sun events**: Reuses **`forecast/days:lookup`** (7-day forecast + sunrise/sunset) for **12 hours**, refreshing automatically when 12 hours pass, the local date rolls past midnight, or your location changes.
  - **Google Weather icons**: Downloads official dark/light PNGs once into `%LOCALAPPDATA%\Clim8\icon-cache\` with native blue-purple crescent moon tinting for nighttime skies.

## Building from Source

Requires the Rust stable toolchain targeting `x86_64-pc-windows-msvc`:

```powershell
cargo build --release --target x86_64-pc-windows-msvc
```

The stripped, LTO-optimized binary is written to `target\x86_64-pc-windows-msvc\release\Clim8.exe`. See [Releases](https://github.com/GreenDiary/clim8/releases) for version history and release notes.
