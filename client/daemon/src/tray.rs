//! Notification-area icon: state color, tooltip and the summary notification.

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_LARGE_ICON, NIIF_NONE, NIIF_USER, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetSystemMetrics, LoadImageW, HICON, IMAGE_ICON, SM_CXICON, SM_CXSMICON};

use crate::icons;
use crate::msg::WM_TRAY;
use crate::util::copy_w;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TrayState {
    /// Unpaired or paused.
    Gray = 0,
    /// Ready, waiting for clips.
    Yellow = 1,
    /// Converting or uploading (purple = "Clipshare is working", as in the window).
    Purple = 2,
    /// Needs the user's action.
    Red = 3,
}

/// The window's colors (index.html: --muted, --accent, --primary, --danger).
const COLORS: [u32; 4] = [0x8E8E95, 0xEFE521, 0x7C5CFF, 0xFF647C];

pub struct Tray {
    hwnd: HWND,
    icons: [HICON; 4],
    state: TrayState,
    tip: String,
}

impl Tray {
    pub fn new(hwnd: HWND) -> Tray {
        let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.clamp(16, 64) as u32;
        let icons = COLORS.map(|c| icons::make_icon(size, c));
        Tray { hwnd, icons, state: TrayState::Gray, tip: "Clipshare Client".into() }
    }

    fn data(&self) -> NOTIFYICONDATAW {
        let mut d: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        d.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        d.hWnd = self.hwnd;
        d.uID = 1;
        d
    }

    /// Add the icon. Also called again when Explorer restarts (TaskbarCreated).
    pub fn add(&self) {
        let mut d = self.data();
        d.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        d.uCallbackMessage = WM_TRAY;
        d.hIcon = self.icons[self.state as usize];
        copy_w(&mut d.szTip, &self.tip);
        unsafe {
            Shell_NotifyIconW(NIM_ADD, &d);
        }
    }

    pub fn set(&mut self, state: TrayState, tip: &str) {
        if state == self.state && tip == self.tip {
            return;
        }
        self.state = state;
        self.tip = tip.to_string();
        let mut d = self.data();
        d.uFlags = NIF_ICON | NIF_TIP;
        d.hIcon = self.icons[state as usize];
        copy_w(&mut d.szTip, tip);
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &d);
        }
    }

    /// One Windows notification (shown as a toast on Windows 10/11).
    pub fn notify(&self, title: &str, text: &str) {
        let mut d = self.data();
        d.uFlags = NIF_INFO;
        // The app icon (resource 1 in clipshare.exe), not the current tray state color.
        let size = unsafe { GetSystemMetrics(SM_CXICON) };
        let icon = unsafe { LoadImageW(GetModuleHandleW(std::ptr::null()), 1 as _, IMAGE_ICON, size, size, 0) } as HICON;
        d.dwInfoFlags = if icon.is_null() { NIIF_NONE } else { NIIF_USER | NIIF_LARGE_ICON };
        d.hBalloonIcon = icon;
        copy_w(&mut d.szInfoTitle, title);
        copy_w(&mut d.szInfo, text);
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &d);
            // The shell keeps its own copy.
            if !icon.is_null() {
                DestroyIcon(icon);
            }
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        let d = self.data();
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &d);
            for i in self.icons {
                if !i.is_null() {
                    DestroyIcon(i);
                }
            }
        }
    }
}
