//! Option A: a borderless, non-activating native window per tile, positioned
//! to track that tile's on-screen rect, hosting a hardware-GPU-rendered mpv
//! surface (vo=gpu + wid=<hwnd>) instead of the SW-render-to-canvas pipeline
//! in mpv.rs.
//!
//! Why a *separate top-level* window rather than a child of the WebView2
//! window: xivod-local found that embedding a GPU-rendered child window
//! inside Chromium's own window tree on Windows causes Z-order/compositing
//! conflicts (Chromium's own compositor fights the foreign GPU surface).
//! A separate top-level window sidesteps that entirely — the OS window
//! manager composites two independent top-level windows, not one process's
//! internal compositor juggling a surface it doesn't own. The tradeoff:
//! we own keeping it positioned/sized/stacked correctly ourselves.

use std::sync::OnceLock;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::HBRUSH;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, PeekMessageW,
    RegisterClassExW, SetWindowPos, ShowWindow, TranslateMessage, CS_HREDRAW, CS_VREDRAW, MSG,
    PM_REMOVE, SWP_NOACTIVATE, SW_SHOWNOACTIVATE, WNDCLASSEXW, WM_NCHITTEST, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_POPUP,
};

// Not exposed as a typed constant by the `windows` crate at this version.
const HTTRANSPARENT: LRESULT = LRESULT(-1);

const CLASS_NAME: &str = "StreamMultiviewOverlay";

fn class_name_wide() -> Vec<u16> {
    CLASS_NAME.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // WS_EX_TRANSPARENT alone mainly affects paint order, not hit-testing —
    // the reliable way to make a window fully click-through (so DOM buttons
    // drawn over the video in the webview underneath stay clickable) is to
    // answer every hit-test as "not here", which tells Windows to route the
    // mouse message to whatever is next in Z-order instead.
    if msg == WM_NCHITTEST {
        return HTTRANSPARENT;
    }
    // mpv's vo=gpu drives its own D3D/OpenGL swap chain against this window;
    // we don't need to handle any other messages ourselves.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

static CLASS_REGISTERED: OnceLock<()> = OnceLock::new();

fn ensure_class_registered() {
    CLASS_REGISTERED.get_or_init(|| unsafe {
        let hinstance = GetModuleHandleW(PCWSTR::null()).unwrap_or_default();
        let class_name = class_name_wide();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            hbrBackground: HBRUSH::default(),
            ..Default::default()
        };
        RegisterClassExW(&wc);
    });
}

/// Wraps a raw HWND so it can be shared across threads — see the safety note
/// on the equivalent RawHandle type in mpv.rs. All access here goes through
/// documented-thread-safe Win32 window APIs (SetWindowPos et al. are legal
/// to call from a thread other than the one that created the window; only
/// the message pump itself must run on the creating thread).
#[derive(Clone, Copy)]
pub struct OverlayHandle(pub isize);
unsafe impl Send for OverlayHandle {}
unsafe impl Sync for OverlayHandle {}

/// Repositions an overlay window from any thread, given just the handle
/// captured when it was created — doesn't require the owning OverlayWindow
/// (which lives on its own worker thread and isn't Send in a way that's
/// convenient to share; the raw handle is enough for SetWindowPos).
pub fn set_window_bounds(handle: OverlayHandle, x: i32, y: i32, w: i32, h: i32) {
    let hwnd = HWND(handle.0 as *mut _);
    unsafe {
        let _ = SetWindowPos(hwnd, None, x, y, w.max(1), h.max(1), SWP_NOACTIVATE);
    }
}

pub struct OverlayWindow {
    hwnd: HWND,
}

impl OverlayWindow {
    /// Must be called from the thread that will subsequently pump this
    /// window's messages (see `pump_messages`) — i.e. the same worker
    /// thread as the owning MpvGpuInstance's event loop.
    pub fn new() -> Result<Self, String> {
        ensure_class_registered();
        let class_name = class_name_wide();
        let hinstance = unsafe { GetModuleHandleW(PCWSTR::null()) }
            .map_err(|e| format!("GetModuleHandleW failed: {e}"))?;
        let hwnd = unsafe {
            CreateWindowExW(
                // NOACTIVATE: never steals focus from the main app window.
                // TOOLWINDOW: hidden from taskbar/alt-tab — this is a video
                // surface, not a real top-level app window.
                // TRANSPARENT: click-through — mouse input passes to
                // whatever is underneath (our webview), so DOM controls
                // (mute/remove buttons) drawn over the video stay clickable
                // and clicking the video area can still reach the tile's
                // click-to-focus handler. mpv doesn't need mouse input here.
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT,
                PCWSTR(class_name.as_ptr()),
                PCWSTR::null(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(hinstance.into()),
                None,
            )
        }
        .map_err(|e| format!("CreateWindowExW failed: {e}"))?;

        Ok(Self { hwnd })
    }

    pub fn handle(&self) -> OverlayHandle {
        OverlayHandle(self.hwnd.0 as isize)
    }

    pub fn show(&self) {
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        }
    }

    /// Non-blocking message pump — call this once per tick from the owning
    /// worker thread's event loop, alongside mpv's own event polling.
    pub fn pump_messages(&self) {
        let mut msg = MSG::default();
        unsafe {
            while PeekMessageW(&mut msg, Some(self.hwnd), 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

impl Drop for OverlayWindow {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

// SAFETY: same reasoning as OverlayHandle — all APIs used are safe to call
// cross-thread; only pump_messages has a same-thread requirement, which is
// documented on that method rather than enforced by the type system here.
unsafe impl Send for OverlayWindow {}
