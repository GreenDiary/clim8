use crate::ui::{
    draw_text, monitor_work_area, DipRect, LayeredSurface, ThemePalette, WM_MOUSELEAVE,
};
use std::sync::Once;
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Direct2D::{ID2D1Factory, ID2D1RenderTarget};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowLongPtrW, LoadCursorW, PostMessageW,
    RegisterClassW, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, HWND_TOPMOST, IDC_HAND, SWP_SHOWWINDOW, SW_SHOW,
    WM_ACTIVATE, WM_APP, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCDESTROY,
    WNDCLASSW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

pub const MENU_W_DIP: f32 = 118.0;
pub const MENU_H_DIP: f32 = 114.0;

pub const WM_CMD_OPEN_WEATHER: u32 = WM_APP + 10;
pub const WM_CMD_OPEN_SETTINGS: u32 = WM_APP + 11;
pub const WM_CMD_QUIT: u32 = WM_APP + 12;
pub const WM_MENU_CLOSED: u32 = WM_APP + 13;

static REGISTER_MENU_CLASS: Once = Once::new();

struct MenuState {
    owner: HWND,
    d2d: ID2D1Factory,
    dwrite: IDWriteFactory,
    surface: Option<LayeredSurface>,
    is_dark_mode: bool,
    hovered: Option<usize>,
    pressed: Option<usize>,
}

const ITEMS: [&str; 3] = ["Open clim8", "Settings", "Quit"];

fn item_rect(idx: usize) -> DipRect {
    DipRect::new(6.0, 6.0 + (idx as f32) * 34.0, MENU_W_DIP - 12.0, 32.0)
}

fn hit_item(x_dip: f32, y_dip: f32) -> Option<usize> {
    (0..ITEMS.len()).find(|&i| item_rect(i).contains(x_dip, y_dip))
}

pub fn show_tray_menu(
    owner: HWND,
    cursor: POINT,
    is_dark_mode: bool,
    d2d: ID2D1Factory,
    dwrite: IDWriteFactory,
) -> Option<HWND> {
    unsafe {
        let hinst = GetModuleHandleW(None).ok()?;
        let class_name = w!("Clim8TrayMenuClass");
        REGISTER_MENU_CLASS.call_once(|| {
            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(menu_wnd_proc),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_HAND).unwrap_or_default(),
                lpszClassName: class_name,
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);
        });

        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            class_name,
            w!("clim8"),
            WS_POPUP,
            0,
            0,
            118,
            114,
            None,
            None,
            hinst,
            None,
        )
        .ok()?;

        let state = Box::new(MenuState {
            owner,
            d2d,
            dwrite,
            surface: None,
            is_dark_mode,
            hovered: None,
            pressed: None,
        });
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(state) as isize);

        let scale = crate::ui::dpi_scale(hwnd);
        let px_w = (MENU_W_DIP * scale).round() as i32;
        let px_h = (MENU_H_DIP * scale).round() as i32;
        let work = monitor_work_area(cursor);
        let pad = (8.0 * scale).round() as i32;
        let x = (cursor.x - px_w + pad)
            .max(work.left + pad)
            .min(work.right - px_w - pad);
        let y = (cursor.y - px_h - pad)
            .max(work.top + pad)
            .min(work.bottom - px_h - pad);

        let _ = SetWindowPos(hwnd, HWND_TOPMOST, x, y, px_w, px_h, SWP_SHOWWINDOW);
        paint_menu(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        crate::ui::trim_working_set();
        Some(hwnd)
    }
}

fn paint_menu(hwnd: HWND) {
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut MenuState;
        if ptr.is_null() {
            return;
        }
        let st = &mut *ptr;

        let needs_surface = match st.surface.as_ref() {
            Some(s) => !s.matches_size(hwnd, MENU_W_DIP, MENU_H_DIP),
            None => true,
        };
        if needs_surface {
            st.surface = LayeredSurface::create(hwnd, MENU_W_DIP, MENU_H_DIP, &st.d2d);
        }
        let Some(ref surface) = st.surface else {
            return;
        };

        let pal = ThemePalette::for_mode(st.is_dark_mode);
        let dwrite = &st.dwrite;
        let hovered = st.hovered;
        let pressed = st.pressed;
        let w = MENU_W_DIP;
        let h = MENU_H_DIP;

        let ok = surface.render(hwnd, |rt: &ID2D1RenderTarget| {
            let outer = DipRect::new(0.5, 0.5, w - 1.0, h - 1.0).to_rounded(14.0);
            if let Ok(bg) = rt.CreateSolidColorBrush(&pal.outer_bg, None) {
                rt.FillRoundedRectangle(&outer, &bg);
            }
            if let Ok(border) = rt.CreateSolidColorBrush(&pal.outer_border, None) {
                rt.DrawRoundedRectangle(&outer, &border, 1.0, None);
            }

            for (i, label) in ITEMS.iter().enumerate() {
                let rect = item_rect(i);
                let fill = if pressed == Some(i) {
                    Some(pal.press_bg)
                } else if hovered == Some(i) {
                    Some(pal.hover_bg)
                } else {
                    None
                };
                if let Some(col) = fill {
                    if let Ok(b) = rt.CreateSolidColorBrush(&col, None) {
                        rt.FillRoundedRectangle(&rect.to_rounded(8.0), &b);
                    }
                }

                let text_rect = DipRect::new(rect.x + 10.0, rect.y, rect.w - 14.0, rect.h);
                draw_text(
                    rt,
                    dwrite,
                    label,
                    text_rect,
                    13.0,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    pal.primary_text,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                );
            }
        });

        if !ok {
            st.surface = None;
        }
    }
}

unsafe extern "system" fn menu_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut MenuState;

    match msg {
        WM_MOUSEMOVE if !ptr.is_null() => {
            let st = &mut *ptr;
            let scale = crate::ui::dpi_scale(hwnd);
            let x = (lparam.0 & 0xFFFF) as i16 as f32 / scale;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / scale;
            let next = hit_item(x, y);
            if next != st.hovered {
                st.hovered = next;
                paint_menu(hwnd);
            }
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            let _ = TrackMouseEvent(&mut tme);
            LRESULT(0)
        }
        WM_MOUSELEAVE if !ptr.is_null() => {
            let st = &mut *ptr;
            st.hovered = None;
            st.pressed = None;
            paint_menu(hwnd);
            LRESULT(0)
        }
        WM_LBUTTONDOWN if !ptr.is_null() => {
            let st = &mut *ptr;
            let scale = crate::ui::dpi_scale(hwnd);
            let x = (lparam.0 & 0xFFFF) as i16 as f32 / scale;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / scale;
            st.pressed = hit_item(x, y);
            paint_menu(hwnd);
            LRESULT(0)
        }
        WM_LBUTTONUP if !ptr.is_null() => {
            let st = &mut *ptr;
            let scale = crate::ui::dpi_scale(hwnd);
            let x = (lparam.0 & 0xFFFF) as i16 as f32 / scale;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / scale;
            let hit = hit_item(x, y);
            let owner = st.owner;
            st.pressed = None;
            let _ = DestroyWindow(hwnd);
            if let Some(idx) = hit {
                let cmd = match idx {
                    0 => WM_CMD_OPEN_WEATHER,
                    1 => WM_CMD_OPEN_SETTINGS,
                    _ => WM_CMD_QUIT,
                };
                let _ = PostMessageW(owner, cmd, WPARAM(0), LPARAM(0));
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if wparam.0 as u16 == VK_ESCAPE.0 {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_ACTIVATE => {
            if (wparam.0 & 0xFFFF) == 0 {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_NCDESTROY => {
            if !ptr.is_null() {
                let st = Box::from_raw(ptr);
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                let owner = st.owner;
                drop(st);
                let _ = PostMessageW(owner, WM_MENU_CLOSED, WPARAM(0), LPARAM(0));
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
