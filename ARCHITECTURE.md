# Clim8 Architecture & Engineering Reference (`v2.2.2`)

This document describes the complete architecture, runtime invariants, API budgeting, Win32/Direct2D rendering pipeline, location resolution system, auto-updater state machine, and CI/CD release process of **Clim8 for Windows**. It is intended as the authoritative technical guide for maintaining and extending the application without regressing its footprint (~300 KB binary, ~5–6 MB active RAM, zero external runtimes).

---

## 1. Design Goals & Hard Invariants

1. **Zero-bloat native Windows stack**: Pure Rust (`edition = "2021"`) targeting `x86_64-pc-windows-msvc` with `#![windows_subsystem = "windows"]`. No Electron, WebView2, Qt, GTK, OpenSSL, or `reqwest`/`tokio` runtime.
2. **Minimal dependency surface**: Only 4 runtime crates (`serde`, `serde_json`, `time`, `windows = "0.58"`) plus `winres` at build time. All HTTPS, TLS, proxy detection, PNG decoding, text shaping, Wi-Fi scanning, and geolocation are delegated to built-in Windows OS libraries.
3. **Aggressive binary & memory hygiene**:
   - Release profile: `opt-level = "z"`, `lto = "fat"`, `codegen-units = 1`, `panic = "abort"`, `strip = "symbols"`.
   - Active working set trimming via `SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX)` and `CoFreeUnusedLibraries()` when idle or after background operations finish.
4. **Zero idle weather polling**: When the weather card is closed (tray idle), all weather timers are destroyed (`KillTimer`) and **0 weather API calls** are made.
5. **Zero embedded secrets**: No API keys, tokens, or personal data ever exist in source code, binaries, or repository history.

---

## 2. Repository & Module Map

```text
clim8/
├── Cargo.toml                        # Crate metadata, exact Win32/WinRT feature list, size-optimized release profile
├── build.rs                          # Embeds clim8.ico, version metadata, and PerMonitorV2 DPI manifest via winres
├── .github/workflows/release.yml     # Tag-guard CI, x86_64-pc-windows-msvc build, NSIS installer, SHA256SUMS.txt, Release
├── installer/clim8.nsi               # Per-user NSIS installer (%LOCALAPPDATA%\Programs\Clim8) + API key setup page
├── assets/
│   ├── clim8.ico                     # App & tray icon (Win32 resource ID 1)
│   ├── icons/settings-*.png          # 4 Settings row icons embedded at compile time via include_bytes!
│   └── screenshots/                  # README visual assets (metadata-stripped PNGs)
└── src/
    ├── main.rs                       # Entry point, single-instance mutex, hidden message host, AppController state machine
    ├── models.rs                     # AppSettings, WeatherSnapshot, CurrentConditions, DailyForecast, unit conversions
    ├── settings.rs                   # Atomic JSON persistence (%LOCALAPPDATA%\Clim8\settings.json via .json.tmp rename)
    ├── http.rs                       # Native WinHTTP HTTPS GET/POST client with automatic proxy & response size cap
    ├── weather.rs                    # Google Weather API client (currentConditions + 7-day forecast split caching)
    ├── location.rs                   # Manual geocoding (Geocoding API v4 + Nominatim) & auto-location (WinRT + Wi-Fi)
    ├── icons.rs                      # Google Weather PNG disk cache + WIC decode + blue-purple night moon tinting
    ├── tray.rs                       # Win32 Shell_NotifyIconW tray icon + Explorer TaskbarCreated recovery
    ├── startup.rs                    # HKCU\...\Run registry toggle launching `"Clim8.exe" --background`
    ├── updater.rs                    # GitHub Releases auto-updater, pure-Rust FIPS 180-4 SHA-256, atomic rename-swap
    └── ui/
        ├── mod.rs                    # LayeredSurface (GDI DIB + Direct2D DC target), ThemePalette, DirectWrite helpers
        ├── weather_card.rs           # 350×444 DIP frameless weather card, drag-to-move, unit/location click zones
        ├── settings_card.rs          # 320×324 (368 editing) DIP Settings card + inline Direct2D manual location bar
        └── tray_menu.rs              # 118×114 DIP dark/light popup menu (Open clim8 / Settings / Quit)
```

---

## 3. Process Lifecycle & Threading Model

### 3.1 Startup & Single-Instance Guard (`src/main.rs`)
1. Parses CLI flags:
   - `--background`: Starts silently in the system tray without opening the weather card (used by Windows startup and silent post-update relaunches).
   - `--restarted`: Signals a post-update relaunch; `acquire_single_instance_mutex(true)` retries up to 20 times (100 ms apart = 2 s max) while the previous process finishes releasing `Local\GreenDiary_Clim8_SingleInstance`.
2. Calls `updater::cleanup_stale_files()` to delete any leftover `.old`, `.new`, or `.tmp` sidecars next to `Clim8.exe`.
3. Initializes COM on the UI thread with `COINIT_APARTMENTTHREADED` (`STA`).
4. Loads `%LOCALAPPDATA%\Clim8\settings.json`; on first run, enables Windows startup (`HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Clim8`).
5. Registers `TaskbarCreated` (`RegisterWindowMessageW`) so the tray icon automatically re-registers if `explorer.exe` restarts.
6. Creates a hidden top-level tool window (`Clim8MessageHostClass`) that owns `AppController` in `GWLP_USERDATA` and runs the single Win32 message loop (`GetMessageW` -> `TranslateMessage` -> `DispatchMessageW`).

### 3.2 Background Work & Thread Safety
- All UI rendering and state mutations live exclusively on the main STA thread.
- Blocking network/sensor tasks (`location::get_current_location`, `location::geocode_query`, `weather::fetch_weather`, `updater::check_and_stage_update`) run on short-lived `std::thread::spawn` workers.
- Worker threads communicate results back to `AppController` via `Arc<Mutex<Option<...>>>` + `PostMessageW(host_hwnd, WM_APP + N, ...)`.
- `location::get_current_location` initializes its own `COINIT_MULTITHREADED` (`MTA`) COM apartment via RAII `ComGuard` because WinRT `Geolocator` async `.get()` must not block on an STA apartment.

### 3.3 Custom Win32 Message Map (`WM_APP`)
| Message | Offset | Sender -> Receiver | Purpose |
| :--- | :--- | :--- | :--- |
| `WM_TRAY_ICON` | `WM_APP + 1` | Shell -> Host | Tray single-click (debounced via `GetDoubleClickTime().max(300)`), double-click, right-click |
| `WM_CMD_OPEN_WEATHER` | `WM_APP + 10` | Tray Menu -> Host | Open weather card |
| `WM_CMD_OPEN_SETTINGS` | `WM_APP + 11` | Tray Menu -> Host | Open Settings panel |
| `WM_CMD_QUIT` | `WM_APP + 12` | Tray Menu -> Host | Clean shutdown (applies staged update on disk without relaunching) |
| `WM_MENU_CLOSED` | `WM_APP + 13` | Tray Menu -> Host | Clear `menu_hwnd`, trim working set if idle |
| `WM_SETTINGS_REFRESH_LOCATION` | `WM_APP + 20` | Settings (`Auto`) -> Host | Switch back to automatic device location & refresh |
| `WM_SETTINGS_TOGGLE_UNITS` | `WM_APP + 21` | Settings -> Host | Toggle °C / °F |
| `WM_SETTINGS_TOGGLE_STARTUP` | `WM_APP + 22` | Settings -> Host | Toggle `HKCU\...\Run` entry |
| `WM_SETTINGS_REFRESH_WEATHER` | `WM_APP + 23` | Settings -> Host | Close Settings, open weather card, force weather refresh |
| `WM_SETTINGS_CLOSED` | `WM_APP + 24` | Settings -> Host | Clear `settings_hwnd`, trim working set if idle |
| `WM_SETTINGS_TOGGLE_THEME` | `WM_APP + 25` | Settings -> Host | Toggle Dark / Light palette |
| `WM_SETTINGS_SET_CUSTOM_LOCATION` | `WM_APP + 26` | Settings (`Set`/Enter) -> Host | Pull query from `PENDING_LOCATION_QUERY` and run `geocode_query` |
| `WM_CARD_TOGGLE_UNITS` | `WM_APP + 30` | Weather Card -> Host | Click temp/condition to toggle °C / °F |
| `WM_CARD_REFRESH_LOCATION` | `WM_APP + 31` | Weather Card -> Host | Click city name: refresh weather if pinned, or pinpoint auto-detect if auto |
| `WM_CARD_CLOSED` | `WM_APP + 32` | Weather Card -> Host | Save card position, clear `weather_hwnd`, apply staged update if idle |
| `WM_CARD_TIMER_TICK` | `WM_APP + 33` | Weather Card -> Host | 15-minute open-card refresh tick |
| `WM_LOCATION_DONE` | `WM_APP + 40` | Worker -> Host | Deliver `LocationCompletion` (guarded by `location_request_id`) |
| `WM_WEATHER_DONE` | `WM_APP + 41` | Worker -> Host | Deliver `(WeatherSnapshot, daily_fetched)` |
| `WM_UPDATE_DONE` | `WM_APP + 42` | Worker -> Host | Deliver `UpdateOutcome` (`UpToDate` / `Staged` / `Failed`) |

---

## 4. Weather API & Split-Caching State Machine (`src/weather.rs`, `src/main.rs`)

### 4.1 Endpoints & Auth
- **Current conditions**: `GET https://weather.googleapis.com/v1/currentConditions:lookup?location.latitude={lat}&location.longitude={lon}&unitsSystem={METRIC|IMPERIAL}&languageCode=en`
- **7-day daily forecast + sun events**: `GET https://weather.googleapis.com/v1/forecast/days:lookup?location.latitude={lat}&location.longitude={lon}&unitsSystem={METRIC|IMPERIAL}&languageCode=en&days=7&pageSize=7`
- **Authentication**: Reads `CLIM8_GOOGLE_WEATHER_API_KEY` from process environment first, falling back to live `HKCU\Environment` registry lookup (`RegGetValueW`), and transmits it exclusively via the `x-goog-api-key` HTTP header (never in URLs).

### 4.2 API Call Budget & Caching Rules
| Event | Condition | Weather API Calls | Notes |
| :--- | :--- | :---: | :--- |
| Tray idle (card closed) | Always | **0** | Card timer is destroyed on `WM_NCDESTROY` |
| Card opened | `cached_weather_at < 10 min` AND daily cache valid | **0** | Instant render from `settings.json` |
| Card opened | `cached_weather_at >= 10 min` AND daily cache valid | **1** | Only `currentConditions:lookup` |
| Card open (timer tick) | Every **15 min** (with 15 min attempt cooldown) | **1** | Only `currentConditions:lookup` |
| Daily cache miss | `cached_daily_at >= 12 h`, local date rolled past midnight, `< 7` days, or location moved `> 0.002°` (~200 m) | **2** | Concurrent `currentConditions:lookup` + `forecast/days:lookup` |
| Unit toggle (°C <-> °F) | Always | **0** | Pure local math via `convert_temperature` / `convert_wind_speed` |

### 4.3 Icon Pipeline (`src/icons.rs`)
- Downloads both `_dark.png` and `.png` variants for every `iconBaseUri` in a snapshot once into `%LOCALAPPDATA%\Clim8\icon-cache\`.
- Writes atomically via `.png.tmp` -> rename.
- Decodes via Windows Imaging Component (`WIC`) to `GUID_WICPixelFormat32bppPBGRA`.
- For nighttime moon icons, recolors Google Weather's warm yellow crescent moon pixels in-place to a soft periwinkle-to-indigo gradient (`#BACBFF` -> `#7B78F2`) while preserving white/gray cloud pixels and premultiplied alpha anti-aliasing.

---

## 5. Location Resolution Architecture (`src/location.rs`, `src/main.rs`)

Clim8 supports two mutually exclusive location modes tracked by `AppSettings.is_custom_location`:

### 5.1 Manual Pinned Location (`geocode_query`)
Triggered from **Settings -> Location** (inline Direct2D input bar -> `Set` or `Enter`). Works even if Windows Location Services is disabled.
1. **Tier 1 — Google Geocoding API v4**:
   - `GET https://geocode.googleapis.com/v4/geocode/address/{percent_encoded_query}?languageCode=en` with header `x-goog-api-key: <CLIM8_GOOGLE_WEATHER_API_KEY>`.
   - Compatible with the card-free **Google Maps Demo Key** (100 free calls/day, zero billing) as well as standard Google Cloud keys.
   - Extracts `results[0].location.{latitude, longitude}` and builds a compact `"Locality, Parent"` label from `addressComponents` (`longText` / `shortText`), falling back to the first 2 segments of `formattedAddress`.
2. **Tier 2 — OpenStreetMap Nominatim Fallback**:
   - Triggered automatically if Tier 1 has no key, returns an error, or hits the Demo Key daily limit.
   - `GET https://nominatim.openstreetmap.org/search?format=jsonv2&q={percent_encoded_query}&limit=1&addressdetails=1&accept-language=en`.
   - Zero API key required.
3. **Persistence & Lock**:
   - Saves `latitude`, `longitude`, `city`, `has_device_location = true`, and `is_custom_location = true` in `settings.json`.
   - Clicking the city name on the main weather card while `is_custom_location == true` refreshes weather for the pinned coordinates instead of overwriting the pin with an ISP estimate.

### 5.2 Automatic Device Location (`get_current_location`)
Triggered on first run (when no location is saved) or when clicking **Auto** in Settings (or clicking the city name on the card while in Auto mode).
1. **Tier 1 — High-Accuracy WinRT `Geolocator`**:
   - Runs on an MTA worker thread with `PositionAccuracy::High`, `GetGeopositionAsyncWithAgeAndTimeout(max_age, 15s)`.
2. **Tier 2 — Active Wi-Fi BSSID Triangulation** (when WinRT returns a coarse IP/default fix or accuracy `> 1500 m`):
   - Opens native `Wlanapi` (`WlanOpenHandle` -> `WlanEnumInterfaces`), triggers an active `WlanScan` + 1.6 s settle window, and reads up to 15 strongest BSSIDs via `WlanGetNetworkBssList`.
   - **Tier 2A**: Calls Google Geolocation API (`https://www.googleapis.com/geolocation/v1/geolocate`) if enabled on the user's key.
   - **Tier 2B**: Falls back to free zero-key **BeaconDB** (`https://api.beacondb.net/v1/geolocate`) when `>= 2` BSSIDs are visible.
   - Accepts a Wi-Fi fix only if its reported accuracy is strictly better than WinRT's and `<= 2500 m`.
3. **Tier 3 — Reverse Geocoding**:
   - Calls Nominatim reverse geocoding at `zoom=14` for neighborhood/town granularity, falling back to Windows `CivicAddress`.

### 5.3 Concurrency Race Guard
`AppController.location_request_id: u64` increments on every auto or manual location request. `start_custom_location_lookup` never blocks behind an in-flight auto-detect; `on_location_done` discards any completion whose `request_id` does not match the latest request.

---

## 6. Direct2D Layered Window Rendering (`src/ui/`)

All 3 windows (`weather_card`, `settings_card`, `tray_menu`) are borderless `WS_POPUP` windows with `WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST`.

- **`LayeredSurface` (`src/ui/mod.rs`)**: Allocates a single reusable 32-bit premultiplied BGRA GDI DIB section (`CreateDIBSection`) bound to an `ID2D1DCRenderTarget` (`D2D1_RENDER_TARGET_TYPE_SOFTWARE`) at `96.0 * dpi_scale(hwnd)`. Repaints present via `UpdateLayeredWindow(..., ULW_ALPHA)` with zero per-frame GDI allocation.
- **COM drop order invariant**: Any `ID2D1Bitmap` caches (e.g., `icon_bitmaps` in `settings_card.rs`, `bitmap_cache` in `weather_card.rs`) **must** be declared before `surface: Option<LayeredSurface>` in their state structs (and cleared before recreating `surface`) so bitmaps drop before their owning render target.
- **Inline Direct2D Text Input (`src/ui/settings_card.rs`)**:
  - Standard Win32 child `EDIT` controls do not composite reliably over `WS_EX_LAYERED` `UpdateLayeredWindow` surfaces.
  - Clicking the **Location** row toggles `editing_location`, resizes the Settings window upward by `44.0` DIP (`324` -> `368` DIP, bottom-anchored above the taskbar), calls `SetFocus(hwnd)`, and renders a native Direct2D input field + `Set` + `Auto` pills.
  - Captures printable Unicode input via `WM_CHAR` (max 64 chars, `0x08` Backspace) and `VK_RETURN` / `VK_ESCAPE` via `WM_KEYDOWN`.
  - Passes the submitted query safely to `main.rs` via a `Mutex<Option<String>>` (`PENDING_LOCATION_QUERY`) + `WM_SETTINGS_SET_CUSTOM_LOCATION`.

---

## 7. Zero-Bloat Auto-Updater (`src/updater.rs`, `src/main.rs`)

- **Schedule**: Runs 15 seconds after launch (`UPDATE_STARTUP_TIMER_ID`), then every 6 hours (`UPDATE_PERIODIC_TIMER_ID`). Persists `last_update_check_at` in `settings.json` (6-hour cooldown on success or GitHub rate-limit 403/429; 30-minute in-memory retry cooldown on transient offline errors).
- **Verification**:
  1. Pre-checks directory writability with a `.tmp` probe before making network calls.
  2. Queries `https://api.github.com/repos/GreenDiary/clim8/releases/latest` (ignoring drafts/prereleases and comparing semver `major.minor.patch`).
  3. Downloads `Clim8.exe` (capped at `25 MB`, `45 s` receive timeout) and verifies `len >= 64 KB` + Windows PE `"MZ"` header.
  4. Downloads `SHA256SUMS.txt` and requires an exact match against a built-in, zero-dependency FIPS 180-4 SHA-256 implementation (`sha256_hex`).
- **Atomic Apply & Rollback**:
  - Stages verified bytes to `Clim8.exe.new`.
  - Applies immediately when idle (no windows open), or as soon as the user closes the weather card/settings (showing `Update vX.Y.Z ready · applies on close` in the footer while open).
  - Performs Windows' two-step rename swap (`Clim8.exe` -> `Clim8.exe.old`, then `Clim8.exe.new` -> `Clim8.exe`) with automatic rollback if the second rename fails.
  - Updates `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Clim8\DisplayVersion` if installed via NSIS.
  - Releases the single-instance mutex, spawns `"Clim8.exe" --restarted --background`, and posts `PostQuitMessage(0)`. On explicit **Quit**, swaps on disk without relaunching.

---

## 8. Security & Secret Hygiene

- **No hardcoded keys**: `CLIM8_GOOGLE_WEATHER_API_KEY` is read strictly at runtime from the Windows user environment.
- **HTTPS-only transport**: `src/http.rs` rejects any non-`https://` URL and enforces response size caps (`10 MB` default, `25 MB` for updates).
- **Header-based auth**: API keys are passed via `x-goog-api-key` headers, never query strings.
- **Sanitized repository**: `.gitignore` blocks `.env*`, key/cert files, `settings.json`, `icon-cache/`, build outputs (`/target/`, `/dist/`, `*.exe`), and updater sidecars (`*.old`, `*.new`, `*.tmp`). Screenshots are stripped of ancillary PNG metadata chunks.

---

## 9. CI/CD & Release Pipeline (`.github/workflows/release.yml`)

Pushing a version tag (`vX.Y.Z`) triggers `build-windows` on `windows-latest`:
1. **Tag-vs-`Cargo.toml` Guard**: Aborts immediately if `vX.Y.Z` does not match `version = "X.Y.Z"` in `Cargo.toml` (prevents infinite auto-update loops).
2. **Compile**: `cargo build --release --target x86_64-pc-windows-msvc`.
3. **NSIS Installer**: Compiles `installer/clim8.nsi` with `/DVERSION="$ver"` into `dist/Clim8-Setup-vX.Y.Z.exe`.
4. **Checksums**: Generates `dist/SHA256SUMS.txt` (lowercase SHA-256 for both `.exe` artifacts).
5. **GitHub Release**: Publishes `Clim8.exe`, `Clim8-Setup-vX.Y.Z.exe`, and `SHA256SUMS.txt` via `softprops/action-gh-release@v2`.

### Version Bump Checklist for Future Releases
Update the version string in these 4 places so CI, installer, updater, and UI footers stay in sync:
1. `Cargo.toml` -> `version = "X.Y.Z"` (drives `CURRENT_VERSION` in `updater.rs`, both UI footers, `User-Agent`, and `build.rs` manifest)
2. `installer/clim8.nsi` -> `!define VERSION "X.Y.Z"`
3. `.github/workflows/release.yml` -> fallback `$ver` string
4. `README.md` -> heading and installer download filename
