use crate::http;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use windows::core::w;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ,
};

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

const RELEASES_API_URL: &str = "https://api.github.com/repos/GreenDiary/clim8/releases/latest";
const TARGET_ASSET_NAME: &str = "Clim8.exe";
const CHECKSUM_ASSET_NAME: &str = "SHA256SUMS.txt";
const MIN_BINARY_BYTES: usize = 64 * 1024;
const MAX_BINARY_BYTES: usize = 25 * 1024 * 1024;

#[derive(Debug)]
pub enum UpdateOutcome {
    UpToDate,
    Staged {
        version: String,
        staged_path: PathBuf,
    },
    Failed {
        rate_limited: bool,
    },
}

fn parse_semver(raw: &str) -> Option<(u32, u32, u32)> {
    let clean = raw.trim().trim_start_matches(['v', 'V']);
    let core = clean.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next()?.parse::<u32>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u32>().ok()?;
    Some((major, minor, patch))
}

fn sidecar_path(exe_path: &Path, ext_suffix: &str) -> PathBuf {
    let mut os = exe_path.as_os_str().to_os_string();
    os.push(ext_suffix);
    PathBuf::from(os)
}

/// Removes leftover `.old`, `.new`, and `.tmp` binary files next to the running executable.
/// Called at startup so interrupted or completed updates leave zero disk clutter.
pub fn cleanup_stale_files() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    for suffix in [".old", ".new", ".tmp"] {
        let p = sidecar_path(&exe, suffix);
        if p.exists() {
            let _ = fs::remove_file(&p);
        }
    }
}

/// Checks GitHub Releases (`GreenDiary/clim8`) for a newer release tag, downloads `Clim8.exe`,
/// verifies PE header + SHA-256 checksum (when `SHA256SUMS.txt` is published), and stages it
/// next to the running executable as `Clim8.exe.new`.
pub fn check_and_stage_update() -> UpdateOutcome {
    let Ok(exe_path) = std::env::current_exe() else {
        return UpdateOutcome::Failed {
            rate_limited: false,
        };
    };
    let Some(current_ver) = parse_semver(CURRENT_VERSION) else {
        return UpdateOutcome::UpToDate;
    };

    // Quick writability pre-check before touching the network (handles read-only install dirs).
    let probe_path = sidecar_path(&exe_path, ".tmp");
    if fs::write(&probe_path, b"").is_err() {
        return UpdateOutcome::Failed {
            rate_limited: false,
        };
    }
    let _ = fs::remove_file(&probe_path);

    let api_bytes = match http::get_bytes(
        RELEASES_API_URL,
        &[
            ("Accept", "application/vnd.github+json"),
            ("X-GitHub-Api-Version", "2022-11-28"),
        ],
    ) {
        Ok(b) => b,
        Err(err) => {
            let rate_limited = err.contains("HTTP 403") || err.contains("HTTP 429");
            return UpdateOutcome::Failed { rate_limited };
        }
    };

    let Ok(root) = serde_json::from_slice::<Value>(&api_bytes) else {
        return UpdateOutcome::Failed {
            rate_limited: false,
        };
    };

    if root.get("draft").and_then(|v| v.as_bool()).unwrap_or(false)
        || root
            .get("prerelease")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    {
        return UpdateOutcome::UpToDate;
    }

    let Some(tag_name) = root.get("tag_name").and_then(|v| v.as_str()) else {
        return UpdateOutcome::UpToDate;
    };
    let Some(remote_ver) = parse_semver(tag_name) else {
        return UpdateOutcome::UpToDate;
    };
    if remote_ver <= current_ver {
        return UpdateOutcome::UpToDate;
    }

    let Some(assets) = root.get("assets").and_then(|v| v.as_array()) else {
        return UpdateOutcome::Failed {
            rate_limited: false,
        };
    };

    let mut exe_url: Option<String> = None;
    let mut sums_url: Option<String> = None;
    for asset in assets {
        let name = asset.get("name").and_then(|v| v.as_str()).unwrap_or("");
        let url = asset
            .get("browser_download_url")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if url.is_empty() {
            continue;
        }
        if name.eq_ignore_ascii_case(TARGET_ASSET_NAME) {
            exe_url = Some(url.to_string());
        } else if name.eq_ignore_ascii_case(CHECKSUM_ASSET_NAME) {
            sums_url = Some(url.to_string());
        }
    }

    let Some(download_url) = exe_url else {
        return UpdateOutcome::Failed {
            rate_limited: false,
        };
    };

    let Ok(bin_bytes) = http::get_bytes_with_limit(
        &download_url,
        &[("Accept", "application/octet-stream")],
        MAX_BINARY_BYTES,
        45_000,
    ) else {
        return UpdateOutcome::Failed {
            rate_limited: false,
        };
    };

    // Sanity check: minimum size and valid Windows PE "MZ" header.
    if bin_bytes.len() < MIN_BINARY_BYTES || &bin_bytes[..2] != b"MZ" {
        return UpdateOutcome::Failed {
            rate_limited: false,
        };
    }

    // If the release publishes SHA256SUMS.txt, require an exact hash match.
    if let Some(checksum_url) = sums_url {
        let Ok(sums_bytes) = http::get_bytes(&checksum_url, &[("Accept", "text/plain")]) else {
            return UpdateOutcome::Failed {
                rate_limited: false,
            };
        };
        let Ok(sums_text) = std::str::from_utf8(&sums_bytes) else {
            return UpdateOutcome::Failed {
                rate_limited: false,
            };
        };
        if let Some(expected_hash) = extract_expected_sha256(sums_text, TARGET_ASSET_NAME) {
            let actual_hash = sha256_hex(&bin_bytes);
            if !actual_hash.eq_ignore_ascii_case(&expected_hash) {
                return UpdateOutcome::Failed {
                    rate_limited: false,
                };
            }
        }
    }

    let staged_path = sidecar_path(&exe_path, ".new");
    let _ = fs::remove_file(&staged_path);
    if fs::write(&staged_path, &bin_bytes).is_err() {
        let _ = fs::remove_file(&staged_path);
        return UpdateOutcome::Failed {
            rate_limited: false,
        };
    }

    let clean_version = format!("{}.{}.{}", remote_ver.0, remote_ver.1, remote_ver.2);
    UpdateOutcome::Staged {
        version: clean_version,
        staged_path,
    }
}

/// Atomically swaps the running Windows executable with the verified `staged_path`.
/// Rolls back cleanly if the second rename fails.
pub fn apply_staged_update(staged_path: &Path, new_version: &str) -> Result<PathBuf, String> {
    if !staged_path.exists() {
        return Err("Staged update file missing".into());
    }
    let exe_path =
        std::env::current_exe().map_err(|e| format!("Failed to locate executable: {e}"))?;
    let old_path = sidecar_path(&exe_path, ".old");

    if old_path.exists() {
        let _ = fs::remove_file(&old_path);
    }

    // Windows allows renaming a running executable even though overwriting it is locked.
    fs::rename(&exe_path, &old_path)
        .map_err(|e| format!("Failed to move current binary aside: {e}"))?;

    if let Err(e) = fs::rename(staged_path, &exe_path) {
        // Atomic rollback so the user is never left without Clim8.exe.
        let _ = fs::rename(&old_path, &exe_path);
        let _ = fs::remove_file(staged_path);
        return Err(format!("Failed to install new binary: {e}"));
    }

    sync_uninstall_display_version(new_version);
    Ok(exe_path)
}

/// Spawns the newly swapped executable after the single-instance mutex has been released.
pub fn spawn_updated_instance(exe_path: &Path, background: bool) {
    let mut cmd = Command::new(exe_path);
    cmd.arg("--restarted");
    if background {
        cmd.arg("--background");
    }
    let _ = cmd.spawn();
}

/// Updates the NSIS Uninstall `DisplayVersion` registry value if Clim8 was installed via setup.
fn sync_uninstall_display_version(new_version: &str) {
    unsafe {
        let mut hkey = HKEY::default();
        let st = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Clim8"),
            0,
            KEY_SET_VALUE,
            &mut hkey,
        );
        if st != ERROR_SUCCESS {
            return;
        }
        let wide: Vec<u16> = new_version
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let bytes = std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
        let _ = RegSetValueExW(hkey, w!("DisplayVersion"), 0, REG_SZ, Some(bytes));
        let _ = RegCloseKey(hkey);
    }
}

fn extract_expected_sha256(sums_text: &str, filename: &str) -> Option<String> {
    for line in sums_text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(hash) = parts.next() else {
            continue;
        };
        let Some(name_raw) = parts.next() else {
            continue;
        };
        let name = name_raw
            .trim_start_matches('*')
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(name_raw);
        if name.eq_ignore_ascii_case(filename)
            && hash.len() == 64
            && hash.chars().all(|c| c.is_ascii_hexdigit())
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

/// Compact, zero-dependency FIPS 180-4 SHA-256 implementation for verifying downloaded binaries.
fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(data.len() + 72);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = String::with_capacity(64);
    for word in h {
        use std::fmt::Write;
        let _ = write!(&mut out, "{word:08x}");
    }
    out
}
