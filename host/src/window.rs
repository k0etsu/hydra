//! The main window: its frame and title bar, fullscreen, and where it was the
//! last time. The page fills all of it (webview.rs).

use std::sync::{Mutex, OnceLock};

use serde_json::Value;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, GetMonitorInfoW, MonitorFromRect, MonitorFromWindow, ScreenToClient, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemServices::{MK_LBUTTON, MK_MBUTTON, MK_RBUTTON};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::commands::{arg, AppState};
use crate::host::{self, WM_APP_DRAIN};
use crate::ipc::{Bridge, WINDOW_CHANNEL_ID};
use crate::webview::{self, WM_APP_CURSOR, WM_MOUSELEAVE};
use crate::{chatterino, data};

const CLASS_NAME: &str = "HydraMainWindow";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

static MAIN_HWND: OnceLock<isize> = OnceLock::new();

/// The main window, for any thread: Windows passes window calls on to the
/// thread they belong to.
pub fn main() -> Result<HWND, String> {
    MAIN_HWND.get().map(|&hwnd| HWND(hwnd as *mut _)).ok_or_else(|| "no main window yet".into())
}

// What fullscreen replaced, restored on exit: the window style (borders,
// title bar) and its exact placement, including maximized state.
// `rect` is the actual window rect, separate from the placement: a snapped
// window (Win+arrow, dragged to an edge) isn't a placement state —
// GetWindowPlacement reports its pre-snap rect — so restoring only the
// placement moved a snapped window back to where it was before snapping.
struct PreFullscreen {
    style: isize,
    placement: WINDOWPLACEMENT,
    rect: RECT,
}
static PRE_FULLSCREEN: Mutex<Option<PreFullscreen>> = Mutex::new(None);

fn is_maximized(placement: &WINDOWPLACEMENT) -> bool {
    // A minimized window reports SW_SHOWMINIMIZED; WPF_RESTORETOMAXIMIZED
    // says whether it was maximized before that.
    placement.showCmd == SW_SHOWMAXIMIZED.0 as u32
        || (placement.showCmd == SW_SHOWMINIMIZED.0 as u32 && placement.flags.contains(WPF_RESTORETOMAXIMIZED))
}

#[derive(serde::Deserialize)]
struct SetFullscreenArgs {
    on: bool,
}

/// Borderless window covering the whole monitor it's on, or back to how it
/// was. The page decides what fills it (a single tile, see App.vue).
pub fn set_fullscreen(_state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: SetFullscreenArgs = arg(args)?;
    let hwnd = main()?;
    let mut saved = PRE_FULLSCREEN.lock().unwrap();
    unsafe {
        if a.on && saved.is_none() {
            let mut placement = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            GetWindowPlacement(hwnd, &mut placement).map_err(|e| e.to_string())?;
            let mut rect = RECT::default();
            GetWindowRect(hwnd, &mut rect).map_err(|e| e.to_string())?;
            let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
            let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            if !GetMonitorInfoW(monitor, &mut info).as_bool() {
                return Err("GetMonitorInfoW failed".into());
            }
            SetWindowLongPtrW(hwnd, GWL_STYLE, style & !(WS_OVERLAPPEDWINDOW.0 as isize));
            let r = info.rcMonitor;
            SetWindowPos(hwnd, Some(HWND_TOP), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOOWNERZORDER | SWP_FRAMECHANGED)
                .map_err(|e| e.to_string())?;
            *saved = Some(PreFullscreen { style, placement, rect });
        } else if !a.on {
            if let Some(pre) = saved.take() {
                // Restores the maximized state, and Windows' memory of the
                // pre-snap rect (so dragging a snapped window off its snap
                // still returns it to its earlier size).
                // Placement before style: restoring the title bar while the
                // window still covered the monitor let Windows move it to the
                // top-left corner a moment later, after a title-bar drag
                // (apparently treating it as snapped).
                let _ = SetWindowPlacement(hwnd, &pre.placement);
                SetWindowLongPtrW(hwnd, GWL_STYLE, pre.style);
                if is_maximized(&pre.placement) {
                    SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_FRAMECHANGED)
                        .map_err(|e| e.to_string())?;
                } else {
                    // Then exactly where it was, snapped or not.
                    let r = pre.rect;
                    SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_FRAMECHANGED)
                        .map_err(|e| e.to_string())?;
                }
            }
        }
    }
    Ok(Value::Null)
}

/// Where the window's content is on the screen, for the page.
fn window_info_json(hwnd: HWND) -> serde_json::Value {
    let mut origin = POINT::default();
    unsafe { let _ = ClientToScreen(hwnd, &mut origin); }
    let mut client = RECT::default();
    unsafe { let _ = GetClientRect(hwnd, &mut client); }
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    serde_json::json!({
        "x": origin.x,
        "y": origin.y,
        "width": client.right - client.left,
        "height": client.bottom - client.top,
        "scale": dpi as f64 / 96.0,
        "maximized": unsafe { IsZoomed(hwnd) }.as_bool(),
    })
}

/// For telling the page about the window. None until it's connected.
static WINDOW_BRIDGE: Mutex<Option<Bridge>> = Mutex::new(None);

pub fn connect(bridge: Option<Bridge>) {
    *WINDOW_BRIDGE.lock().unwrap() = bridge;
}

fn broadcast_window_info(hwnd: HWND) {
    if let Some(bridge) = WINDOW_BRIDGE.lock().unwrap().as_ref() {
        bridge.send_event(WINDOW_CHANNEL_ID, window_info_json(hwnd));
    }
}

// ─── Title bar drawn by the page ─────────────────────────────────────────────
// The window keeps its normal frame (resize edges, shadow, snapping,
// Win+arrows, Alt+Space), but the caption strip is handed to the client area
// and the page draws its own title bar there. The page marks which parts drag
// the window with CSS `app-region: drag` (see AddStreamBar.vue); WM_NCHITTEST
// asks WebView2 about each point.

/// Whether the window has its normal frame (not borderless fullscreen).
fn has_frame(hwnd: HWND) -> bool {
    let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as u32;
    style & WS_CAPTION.0 == WS_CAPTION.0
}

/// Height of the resizable top edge, which the caption used to sit below.
fn frame_height(hwnd: HWND) -> i32 {
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    unsafe { GetSystemMetricsForDpi(SM_CYFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi) }
}

fn hit_test(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // Left, right and bottom edges are still real frame.
    let hit = unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    let mut point = POINT {
        x: (lparam.0 & 0xFFFF) as i16 as i32,
        y: ((lparam.0 >> 16) & 0xFFFF) as i16 as i32,
    };
    unsafe { let _ = ScreenToClient(hwnd, &mut point); }
    let on_top_edge = !unsafe { IsZoomed(hwnd) }.as_bool() && point.y < frame_height(hwnd);
    let ht = match hit.0 as u32 {
        HTLEFT if on_top_edge => HTTOPLEFT,
        HTRIGHT if on_top_edge => HTTOPRIGHT,
        HTCLIENT if on_top_edge => HTTOP,
        HTCLIENT if webview::is_page_caption(point) => HTCAPTION,
        other => other,
    };
    LRESULT(ht as isize)
}

#[derive(serde::Deserialize)]
struct WindowControlArgs {
    action: String,
}

/// The page's title-bar buttons. Posted as the same system commands the
/// standard buttons send, so Windows' animations and WM_CLOSE handling
/// (saving the window state) apply as usual.
pub fn window_control(_state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: WindowControlArgs = arg(args)?;
    let hwnd = main()?;
    let maximized = unsafe { IsZoomed(hwnd) }.as_bool();
    let command = match a.action.as_str() {
        "minimize" => SC_MINIMIZE,
        "toggleMaximize" if maximized => SC_RESTORE,
        "toggleMaximize" => SC_MAXIMIZE,
        "close" => SC_CLOSE,
        "state" => return Ok(serde_json::json!({ "maximized": maximized })),
        other => return Err(format!("unknown window action: {other}")),
    };
    unsafe { PostMessageW(Some(hwnd), WM_SYSCOMMAND, WPARAM(command as usize), LPARAM(0)) }.map_err(|e| e.to_string())?;
    Ok(Value::Null)
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_APP_DRAIN => {
            host::drain_queues();
            return LRESULT(0);
        }
        WM_APP_CURSOR => {
            // Only while the pointer is over the page; elsewhere Windows
            // already shows the right cursor.
            let mut pt = POINT::default();
            let mut client = RECT::default();
            unsafe {
                let _ = GetCursorPos(&mut pt);
                let _ = ScreenToClient(hwnd, &mut pt);
                let _ = GetClientRect(hwnd, &mut client);
            }
            if pt.x >= client.left && pt.x < client.right && pt.y >= client.top && pt.y < client.bottom {
                webview::apply_cursor();
            }
            return LRESULT(0);
        }
        WM_CLOSE => save_window_state(hwnd),
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            return LRESULT(0);
        }
        WM_SETFOCUS => webview::focus(),
        // Not WM_SIZE/WM_MOVE: a frame-only change (leaving fullscreen
        // restores the title bar and borders via SWP_FRAMECHANGED, see
        // set_fullscreen) shrinks the client area without any WM_SIZE, which
        // left WebView2 at the fullscreen size, hanging off the bottom of a
        // maximized window. WM_WINDOWPOSCHANGED comes with every size, move
        // and frame change, so the bounds always follow the client area.
        WM_WINDOWPOSCHANGED => {
            webview::fit(hwnd);
            broadcast_window_info(hwnd);
        }
        // No caption: the client area starts at the top of the window. A
        // maximized window hangs its frame off-screen, so its client area
        // is pushed down by that much (the sides and bottom already are).
        WM_NCCALCSIZE if wparam.0 != 0 && has_frame(hwnd) => {
            let params = unsafe { &mut *(lparam.0 as *mut NCCALCSIZE_PARAMS) };
            let top = params.rgrc[0].top;
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
            params.rgrc[0].top = top + if unsafe { IsZoomed(hwnd) }.as_bool() { frame_height(hwnd) } else { 0 };
            return LRESULT(0);
        }
        WM_NCHITTEST if has_frame(hwnd) => return hit_test(hwnd, msg, wparam, lparam),
        // The page's cursor (arrow, pointer over buttons, ...). Without this
        // the pointer kept whatever shape it last had, e.g. the resize
        // arrows from crossing the window border.
        WM_SETCURSOR if (lparam.0 & 0xFFFF) as u32 == HTCLIENT => {
            webview::apply_cursor();
            return LRESULT(1);
        }
        WM_COPYDATA => {
            if let Some(child) = created_window(wparam, lparam) {
                chatterino::panel_created(hwnd, child);
            }
            return LRESULT(1);
        }
        WM_MOUSELEAVE => webview::mouse_left(hwnd),
        WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP
        | WM_MBUTTONDOWN | WM_MBUTTONUP | WM_MOUSEWHEEL => {
            if msg == WM_MOUSEMOVE {
                webview::track_mouse_leave(hwnd);
            }
            // Held through a drag, which would otherwise end where the
            // pointer crosses into the chat panel (Chatterino's window).
            const BUTTONS: usize = (MK_LBUTTON.0 | MK_RBUTTON.0 | MK_MBUTTON.0) as usize;
            match msg {
                WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => unsafe {
                    chatterino::take_back_focus(hwnd);
                    SetCapture(hwnd);
                },
                WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP if wparam.0 & BUTTONS == 0 => unsafe {
                    let _ = ReleaseCapture();
                },
                _ => {}
            }
            webview::forward_mouse_input(hwnd, msg, wparam, lparam);
        }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// Chatterino's {"type": "created-window", "window-id": "<its HWND>"},
/// which it sends from that window once it's in ours.
fn created_window(wparam: WPARAM, lparam: LPARAM) -> Option<HWND> {
    let data = unsafe { (lparam.0 as *const windows::Win32::System::DataExchange::COPYDATASTRUCT).as_ref()? };
    if data.lpData.is_null() || data.cbData > 4096 {
        return None;
    }
    let bytes = unsafe { std::slice::from_raw_parts(data.lpData as *const u8, data.cbData as usize) };
    let message: Value = serde_json::from_slice(bytes.strip_suffix(b"\0").unwrap_or(bytes)).ok()?;
    if message["type"] != "created-window" {
        return None;
    }
    let id: usize = message["window-id"].as_str()?.parse().ok()?;
    (id != 0 && id == wparam.0).then_some(HWND(id as *mut _))
}

fn app_icon(hinstance: HINSTANCE, cx: SYSTEM_METRICS_INDEX, cy: SYSTEM_METRICS_INDEX) -> HICON {
    unsafe {
        LoadImageW(
            Some(hinstance),
            PCWSTR(std::ptr::without_provenance(1)),
            IMAGE_ICON,
            GetSystemMetrics(cx),
            GetSystemMetrics(cy),
            LR_DEFAULTCOLOR,
        )
        .map(|h| HICON(h.0))
        .unwrap_or_default()
    }
}

/// The window's size, position and maximized state, kept across launches in
/// %APPDATA%\hydra\window.json. The rect is GetWindowPlacement's
/// rcNormalPosition (the un-maximized rect, in workspace coordinates), which
/// is what SetWindowPlacement takes back.
#[derive(serde::Serialize, serde::Deserialize)]
struct WindowState {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    maximized: bool,
    /// The actual window rect in screen coordinates, when not maximized —
    /// differs from the placement rect while snapped (see PreFullscreen).
    #[serde(default)]
    actual: Option<[i32; 4]>,
}

fn save_window_state(hwnd: HWND) {
    // Closed while fullscreen: keep what fullscreen replaced, or the next
    // launch would open as a borderless window over the whole monitor.
    let (placement, rect) = match PRE_FULLSCREEN.lock().unwrap().as_ref() {
        Some(pre) => (pre.placement, pre.rect),
        None => {
            let mut p = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            let mut rect = RECT::default();
            if unsafe { GetWindowPlacement(hwnd, &mut p).and(GetWindowRect(hwnd, &mut rect)) }.is_err() {
                return;
            }
            (p, rect)
        }
    };
    let r = placement.rcNormalPosition;
    let maximized = is_maximized(&placement);
    // A minimized window's GetWindowRect is the off-screen minimized
    // position; its placement rect is the right one to come back to.
    let minimized = placement.showCmd == SW_SHOWMINIMIZED.0 as u32;
    let actual = (!maximized && !minimized).then_some([rect.left, rect.top, rect.right, rect.bottom]);
    let state = WindowState { left: r.left, top: r.top, right: r.right, bottom: r.bottom, maximized, actual };
    if let Err(e) = data::write("window.json", &Some(state)) {
        crate::log!("[window] couldn't save its state: {e}");
    }
}

/// Shows the window where it was last closed (or at the default size and
/// position the first time). SetWindowPlacement moves a window that would
/// end up entirely off-screen, e.g. after its monitor was unplugged.
fn show_window(hwnd: HWND) {
    unsafe {
        let Some(state) = data::read::<Option<WindowState>>("window.json") else {
            let _ = ShowWindow(hwnd, SW_SHOW);
            return;
        };
        let placement = WINDOWPLACEMENT {
            length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
            showCmd: if state.maximized { SW_SHOWMAXIMIZED.0 as u32 } else { SW_SHOWNORMAL.0 as u32 },
            rcNormalPosition: RECT { left: state.left, top: state.top, right: state.right, bottom: state.bottom },
            ..Default::default()
        };
        if SetWindowPlacement(hwnd, &placement).is_err() {
            let _ = ShowWindow(hwnd, SW_SHOW);
            return;
        }
        // Closed while snapped: back to the snapped rect, if it's still on
        // a connected monitor.
        if let (false, Some([l, t, r, b])) = (state.maximized, state.actual) {
            let rect = RECT { left: l, top: t, right: r, bottom: b };
            if !MonitorFromRect(&rect, MONITOR_DEFAULTTONULL).is_invalid() {
                let _ = SetWindowPos(hwnd, None, l, t, r - l, b - t, SWP_NOZORDER | SWP_NOOWNERZORDER);
            }
        }
    }
}

pub fn create() -> windows::core::Result<HWND> {
    unsafe {
        let hinstance = GetModuleHandleW(PCWSTR::null())?;
        let class_name = wide(CLASS_NAME);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            // What shows where neither the page nor a video draws.
            hbrBackground: windows::Win32::Graphics::Gdi::CreateSolidBrush(windows::Win32::Foundation::COLORREF(0x00111111)),
            hInstance: hinstance.into(),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            // hydra.rc's icon (resource id 1), loaded at the exact system
            // sizes so Windows picks the matching .ico frame instead of
            // scaling the large one down.
            hIcon: app_icon(hinstance.into(), SM_CXICON, SM_CYICON),
            hIconSm: app_icon(hinstance.into(), SM_CXSMICON, SM_CYSMICON),
            ..Default::default()
        };
        RegisterClassExW(&wc);

        let title = wide("Hydra");
        let hwnd = CreateWindowExW(
            WS_EX_APPWINDOW,
            PCWSTR(class_name.as_ptr()),
            PCWSTR(title.as_ptr()),
            // Clipped: painting the background over the chat panel
            // (Chatterino's window, chatterino.rs) flashed it while moving.
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            100,
            100,
            1000,
            700,
            None,
            None,
            Some(hinstance.into()),
            None,
        )?;
        // Re-run WM_NCCALCSIZE now that the window exists (see wnd_proc).
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_FRAMECHANGED);
        show_window(hwnd);
        let _ = MAIN_HWND.set(hwnd.0 as isize);
        Ok(hwnd)
    }
}
