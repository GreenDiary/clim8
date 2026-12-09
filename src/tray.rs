use windows::core::PCWSTR;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, LoadImageW, HICON, IMAGE_ICON, LR_DEFAULTSIZE, WM_APP,
};

pub const WM_TRAY_ICON: u32 = WM_APP + 1;
pub const TRAY_ICON_ID: u32 = 1;

pub struct TrayIcon {
    hwnd: HWND,
    hicon: HICON,
    added: bool,
}

impl TrayIcon {
    pub fn create(hwnd: HWND) -> Self {
        unsafe {
            let hinst = GetModuleHandleW(None).unwrap_or_default();
            // Load the embedded icon (resource ID 1 set by winres)
            let hicon = LoadImageW(
                hinst,
                PCWSTR(1 as *const u16),
                IMAGE_ICON,
                0,
                0,
                LR_DEFAULTSIZE,
            )
            .map(|h| HICON(h.0))
            .unwrap_or_default();

            let nid = Self::build_nid(hwnd, hicon);
            let added = Shell_NotifyIconW(NIM_ADD, &nid).as_bool();
            Self { hwnd, hicon, added }
        }
    }

    pub fn readd(&mut self) {
        unsafe {
            let nid = Self::build_nid(self.hwnd, self.hicon);
            self.added = Shell_NotifyIconW(NIM_ADD, &nid).as_bool();
        }
    }

    fn build_nid(hwnd: HWND, hicon: HICON) -> NOTIFYICONDATAW {
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_ICON_ID,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: WM_TRAY_ICON,
            hIcon: hicon,
            ..Default::default()
        };

        let tip = "Clim8";
        for (i, ch) in tip.encode_utf16().enumerate() {
            if i + 1 < nid.szTip.len() {
                nid.szTip[i] = ch;
            }
        }
        nid
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        unsafe {
            if self.added {
                let nid = NOTIFYICONDATAW {
                    cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                    hWnd: self.hwnd,
                    uID: TRAY_ICON_ID,
                    ..Default::default()
                };
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                self.added = false;
            }
            if !self.hicon.is_invalid() {
                let _ = DestroyIcon(self.hicon);
            }
        }
    }
}
