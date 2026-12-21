//! The app's real main window (Option B): the Vue frontend hosted in
//! WebView2 via `ICoreWebView2CompositionController` instead of wry's
//! default windowed `ICoreWebView2Controller`, so a future mpv-fed
//! DirectComposition visual can be composited in the *same* visual tree as
//! the page — arbitrary z-order with real DOM content, not a separate
//! top-level window (the abandoned "Option A") fighting for stacking order.
//!
//! Grew out of compositor_poc.rs's three proven milestones (composition
//! hosting, input forwarding, a custom IPC bridge) — see that file's
//! history on this branch. This is the generalized, real version: no
//! throwaway color-square visual, dispatches the actual command set
//! (commands.rs) instead of a "ping", and is the only window the app
//! creates (there is no wry/tauri window underneath it anymore).

use std::cell::RefCell;
use std::sync::mpsc;
use std::sync::Arc;

use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::{
    core::{Interface, HSTRING, PCWSTR},
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_HARDWARE,
            Direct3D11::{D3D11CreateDevice, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION},
            DirectComposition::{DCompositionCreateDevice, IDCompositionDevice, IDCompositionVisual},
            Dxgi::IDXGIDevice,
            Gdi::{
                ClientToScreen, ScreenToClient, GetMonitorInfoW, MonitorFromRect, MonitorFromWindow, MONITORINFO,
                MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL,
            },
        },
        UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi},
        UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT},
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, GetMessageW, PostMessageW, WM_APP, GetSystemMetrics, LoadImageW, HICON, IMAGE_ICON,
            LR_DEFAULTCOLOR, SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON, SYSTEM_METRICS_INDEX, DestroyWindow, DispatchMessageW, GetClientRect,
            PostQuitMessage, RegisterClassExW, ShowWindow,
            TranslateMessage, CS_HREDRAW, CS_VREDRAW, MSG, SW_SHOW, WM_DESTROY,
            WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEMOVE,
            WM_MOUSEWHEEL, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETFOCUS, WM_WINDOWPOSCHANGED,
            WNDCLASSEXW, WS_EX_APPWINDOW, WS_OVERLAPPEDWINDOW, GetWindowLongPtrW, SetWindowLongPtrW,
            GetWindowPlacement, GetWindowRect, SetWindowPlacement, SetWindowPos, WINDOWPLACEMENT, GWL_STYLE, HWND_TOP,
            SWP_FRAMECHANGED, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER,
            SW_SHOWMAXIMIZED, SW_SHOWMINIMIZED, SW_SHOWNORMAL, WM_CLOSE, WPF_RESTORETOMAXIMIZED,
            HCURSOR, HTCLIENT, IDC_ARROW, LoadCursorW, SetCursor, WM_SETCURSOR, GetCursorPos,
            HTCAPTION, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, IsZoomed, NCCALCSIZE_PARAMS,
            WM_NCCALCSIZE, WM_NCHITTEST, WM_SYSCOMMAND, SC_CLOSE, SC_MAXIMIZE, SC_MINIMIZE, SC_RESTORE,
            SM_CXPADDEDBORDER, SM_CYFRAME, WS_CAPTION,
        },
    },
};

use crate::bridge::{Bridge, WINDOW_CHANNEL_ID};
use crate::commands::{self, AppState};

const CLASS_NAME: &str = "HydraMainWindow";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

// gpu_video.rs needs to create/reposition/remove DirectComposition visuals
// in the *same* tree as the webview's own visual — but DirectComposition
// objects aren't documented as safe to call from just any thread, and the
// gpu_video worker thread doing the actual mpv/GL/D3D11 rendering is not
// this one. Rather than gamble on undocumented thread-safety, route every
// tree mutation through this queue and only ever touch dcomp_device/
// root_visual from the thread that created them (this one, in run()'s loop)
// — the same reasoning as the outbound webview bridge queue below, just for
// DirectComposition instead of WebView2.
//
// The third argument is webview_visual, passed so callers can position new
// visuals relative to it explicitly (IDCompositionVisual::AddVisual with
// insertAbove=true and referenceVisual=None was empirically found NOT to
// reliably place a visual at the top of z-order in this binding — passing
// None silently misbehaves; only an explicit reference visual worked in
// testing). Always position new content visuals relative to webview_visual
// explicitly — video goes *below* it (see gpu_video.rs).
type DCompTask = Box<dyn FnOnce(&IDCompositionDevice, &IDCompositionVisual, &IDCompositionVisual) + Send>;
static DCOMP_TASK_TX: std::sync::OnceLock<mpsc::Sender<DCompTask>> = std::sync::OnceLock::new();

pub fn submit_dcomp_task(
    task: impl FnOnce(&IDCompositionDevice, &IDCompositionVisual, &IDCompositionVisual) + Send + 'static,
) {
    if let Some(tx) = DCOMP_TASK_TX.get() {
        let _ = tx.send(Box::new(task));
        wake();
    }
}

// Work queued for this thread from others (bridge replies/events, DComp
// tasks) is drained when a WM_APP_DRAIN arrives, not by polling. While the
// user drags a window edge or the title bar, Windows runs its own modal
// move/size loop on this thread and our message loop doesn't run at all —
// but that modal loop still dispatches posted messages, so the queues keep
// draining and video tiles follow a resize live instead of all at once on
// release. Posting also lets the main loop block in GetMessage instead of
// waking every few milliseconds.
const WM_APP_DRAIN: u32 = WM_APP + 1;
// One drain message in flight at a time; cleared when a drain starts, so
// anything queued after that posts a fresh one.
static WAKE_PENDING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Asks the window thread to drain its queues. Callable from any thread.
pub fn wake() {
    if WAKE_PENDING.swap(true, std::sync::atomic::Ordering::AcqRel) {
        return;
    }
    if let Some(&hwnd) = MAIN_HWND.get() {
        unsafe {
            let _ = PostMessageW(Some(HWND(hwnd as *mut _)), WM_APP_DRAIN, WPARAM(0), LPARAM(0));
        }
    }
}

struct DrainState {
    webview: ICoreWebView2,
    outbound_rx: mpsc::Receiver<String>,
    dcomp_rx: mpsc::Receiver<DCompTask>,
    dcomp_device: IDCompositionDevice,
    root_visual: IDCompositionVisual,
    webview_visual: IDCompositionVisual,
}

thread_local! {
    static DRAIN: RefCell<Option<DrainState>> = const { RefCell::new(None) };
}

fn drain_queues() {
    WAKE_PENDING.store(false, std::sync::atomic::Ordering::Release);
    DRAIN.with(|d| {
        let d = d.borrow();
        let Some(d) = d.as_ref() else { return };
        // Command replies and pushed events, posted from this thread — the
        // only one allowed to touch this webview's COM interfaces.
        while let Ok(json) = d.outbound_rx.try_recv() {
            unsafe {
                let _ = d.webview.PostWebMessageAsJson(&HSTRING::from(json));
            }
        }
        while let Ok(task) = d.dcomp_rx.try_recv() {
            task(&d.dcomp_device, &d.root_visual, &d.webview_visual);
        }
    });
}

// The main window, for commands that run on IPC dispatch threads. Win32
// window functions (Get/SetWindowLongPtr, SetWindowPos, placement) are fine
// to call cross-thread; they marshal to the window's own thread as needed.
static MAIN_HWND: std::sync::OnceLock<isize> = std::sync::OnceLock::new();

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
static PRE_FULLSCREEN: std::sync::Mutex<Option<PreFullscreen>> = std::sync::Mutex::new(None);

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
pub fn set_fullscreen(_state: &AppState, _bridge: &Bridge, args: serde_json::Value) -> std::result::Result<serde_json::Value, String> {
    let a: SetFullscreenArgs = serde_json::from_value(args).map_err(|e| format!("bad arguments: {e}"))?;
    let hwnd = HWND(*MAIN_HWND.get().ok_or("main window not created yet")? as *mut _);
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
    Ok(serde_json::Value::Null)
}

/// Reports the *client area's* screen-space origin and size — not the outer
/// window rect, which includes the title bar and borders. Matches the
/// semantics Tauri's old `window.innerPosition()`/`innerSize()` had.
/// useGpuTiles.ts only uses these pushes as a "something moved" signal.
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

// See compositor_poc.rs's original comment: WebView2's composition mode
// gives WebView2 no HWND of its own, so Windows has nothing to route
// WM_MOUSEMOVE/WM_LBUTTONDOWN/etc or focus to — this window forwards them
// itself via SendMouseInput and MoveFocus.
thread_local! {
    static HOST: RefCell<Option<(ICoreWebView2CompositionController, ICoreWebView2Controller)>> =
        const { RefCell::new(None) };
}

// WebView2 only learns the mouse has left if told — otherwise the page
// keeps :hover on whatever was last under the cursor (e.g. a tile's
// control overlay stays up). Windows only reports WM_MOUSELEAVE after
// TrackMouseEvent asks for it, and that request is one-shot, so it's
// re-armed on the first move after each leave. Defined here rather than
// enabling the Win32_UI_Controls feature for one constant; it has the same
// value as COREWEBVIEW2_MOUSE_EVENT_KIND_LEAVE, so it forwards as-is.
const WM_MOUSELEAVE: u32 = 0x02A3;

thread_local! {
    static TRACKING_LEAVE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn track_mouse_leave(hwnd: HWND) {
    if TRACKING_LEAVE.with(|t| t.replace(true)) {
        return;
    }
    let mut tme = TRACKMOUSEEVENT {
        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    unsafe {
        if TrackMouseEvent(&mut tme).is_err() {
            TRACKING_LEAVE.with(|t| t.set(false));
        }
    }
}

fn forward_mouse_input(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) {
    HOST.with(|host| {
        let host = host.borrow();
        let Some((composition_controller, _)) = host.as_ref() else { return };
        let kind = COREWEBVIEW2_MOUSE_EVENT_KIND(msg as i32);
        let virtual_keys = COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS((wparam.0 & 0xFFFF) as i32);
        let mouse_data = if msg == WM_MOUSEWHEEL { (wparam.0 >> 16) as u32 } else { 0 };
        let mut point = POINT {
            x: (lparam.0 & 0xFFFF) as i16 as i32,
            y: ((lparam.0 >> 16) & 0xFFFF) as i16 as i32,
        };
        // Wheel messages carry screen coordinates, the others client ones.
        if msg == WM_MOUSEWHEEL {
            unsafe { let _ = ScreenToClient(hwnd, &mut point); }
        }
        unsafe {
            let _ = composition_controller.SendMouseInput(kind, virtual_keys, mouse_data, point);
        }
    });
}

/// The cursor WebView2 wants for what's under the pointer. A
/// composition-hosted WebView2 has no window of its own to set it on.
/// None for its default arrow (it reports no cursor then), which the
/// window class supplies.
fn page_cursor() -> Option<HCURSOR> {
    HOST.with(|host| {
        let host = host.borrow();
        let (composition_controller, _) = host.as_ref()?;
        let mut cursor = HCURSOR::default();
        unsafe { composition_controller.Cursor(&mut cursor) }.ok()?;
        (!cursor.is_invalid()).then_some(cursor)
    })
}

// The page hides the pointer over an idle tile (useIdle.ts). WebView2
// reports CSS `cursor: none` the same way as its default arrow, so the page
// says so directly instead (set_cursor_hidden).
static CURSOR_HIDDEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
const WM_APP_CURSOR: u32 = WM_APP + 2;

/// Applies the pointer over the client area: hidden, the page's, or the
/// window class's arrow. Main thread only (SetCursor is per thread).
fn apply_cursor() {
    let cursor = if CURSOR_HIDDEN.load(std::sync::atomic::Ordering::Acquire) {
        None
    } else {
        Some(page_cursor().unwrap_or_else(|| unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default()))
    };
    unsafe { SetCursor(cursor) };
}

#[derive(serde::Deserialize)]
struct SetCursorHiddenArgs {
    hidden: bool,
}

pub fn set_cursor_hidden(_state: &AppState, _bridge: &Bridge, args: serde_json::Value) -> std::result::Result<serde_json::Value, String> {
    let a: SetCursorHiddenArgs = serde_json::from_value(args).map_err(|e| format!("bad arguments: {e}"))?;
    CURSOR_HIDDEN.store(a.hidden, std::sync::atomic::Ordering::Release);
    // Applied now, not at the next mouse move: the pointer is resting.
    if let Some(&hwnd) = MAIN_HWND.get() {
        unsafe { PostMessageW(Some(HWND(hwnd as *mut _)), WM_APP_CURSOR, WPARAM(0), LPARAM(0)) }.map_err(|e| e.to_string())?;
    }
    Ok(serde_json::Value::Null)
}

thread_local! {
    static WINDOW_BRIDGE: RefCell<Option<Bridge>> = const { RefCell::new(None) };
}

fn broadcast_window_info(hwnd: HWND) {
    WINDOW_BRIDGE.with(|b| {
        if let Some(bridge) = b.borrow().as_ref() {
            bridge.send_event(WINDOW_CHANNEL_ID, window_info_json(hwnd));
        }
    });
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

/// Whether the page marked this client point as a window-drag area.
fn is_page_caption(point: POINT) -> bool {
    HOST.with(|host| {
        let host = host.borrow();
        let Some((composition_controller, _)) = host.as_ref() else { return false };
        let Ok(c4) = composition_controller.cast::<ICoreWebView2CompositionController4>() else { return false };
        let mut kind = COREWEBVIEW2_NON_CLIENT_REGION_KIND::default();
        unsafe { c4.GetNonClientRegionAtPoint(point, &mut kind) }.is_ok()
            && kind == COREWEBVIEW2_NON_CLIENT_REGION_KIND_CAPTION
    })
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
        HTCLIENT if is_page_caption(point) => HTCAPTION,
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
pub fn window_control(_state: &AppState, _bridge: &Bridge, args: serde_json::Value) -> std::result::Result<serde_json::Value, String> {
    let a: WindowControlArgs = serde_json::from_value(args).map_err(|e| format!("bad arguments: {e}"))?;
    let hwnd = HWND(*MAIN_HWND.get().ok_or("main window not created yet")? as *mut _);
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
    Ok(serde_json::Value::Null)
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_APP_DRAIN => {
            drain_queues();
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
                apply_cursor();
            }
            return LRESULT(0);
        }
        WM_CLOSE => save_window_state(hwnd),
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            return LRESULT(0);
        }
        WM_SETFOCUS => {
            HOST.with(|host| {
                if let Some((_, controller)) = host.borrow().as_ref() {
                    unsafe { let _ = controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC); }
                }
            });
        }
        // Not WM_SIZE/WM_MOVE: a frame-only change (leaving fullscreen
        // restores the title bar and borders via SWP_FRAMECHANGED, see
        // set_fullscreen) shrinks the client area without any WM_SIZE, which
        // left WebView2 at the fullscreen size, hanging off the bottom of a
        // maximized window. WM_WINDOWPOSCHANGED comes with every size, move
        // and frame change, so the bounds always follow the client area.
        WM_WINDOWPOSCHANGED => {
            HOST.with(|host| {
                if let Some((_, controller)) = host.borrow().as_ref() {
                    let mut rect = RECT::default();
                    unsafe {
                        let _ = GetClientRect(hwnd, &mut rect);
                        let _ = controller.SetBounds(rect);
                        // A composition-hosted WebView2 has no HWND of its
                        // own, so it can't see where it is on screen unless
                        // told — without this, native popups (<select>
                        // lists) open relative to the screen's top-left
                        // corner instead of the window.
                        let _ = controller.NotifyParentWindowPositionChanged();
                    }
                }
            });
            broadcast_window_info(hwnd);
        }
        // The page's cursor (arrow, pointer over buttons, ...). Without this
        // the pointer kept whatever shape it last had, e.g. the resize
        // arrows from crossing the window border.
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
        WM_SETCURSOR if (lparam.0 & 0xFFFF) as u32 == HTCLIENT => {
            apply_cursor();
            return LRESULT(1);
        }
        WM_MOUSELEAVE => {
            TRACKING_LEAVE.with(|t| t.set(false));
            forward_mouse_input(hwnd, msg, WPARAM(0), LPARAM(0));
        }
        WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP
        | WM_MBUTTONDOWN | WM_MBUTTONUP | WM_MOUSEWHEEL => {
            if msg == WM_MOUSEMOVE {
                track_mouse_leave(hwnd);
            }
            forward_mouse_input(hwnd, msg, wparam, lparam);
        }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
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

fn window_state_path() -> std::result::Result<std::path::PathBuf, String> {
    Ok(commands::data_dir()?.join("window.json"))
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
    let result = window_state_path().and_then(|path| {
        let json = serde_json::to_string_pretty(&state).map_err(|e| e.to_string())?;
        commands::write_data_file(&path, &json)
    });
    if let Err(e) = result {
        crate::log!("[host] couldn't save window state: {e}");
    }
}

fn load_window_state() -> Option<WindowState> {
    let raw = std::fs::read_to_string(window_state_path().ok()?).ok()?;
    serde_json::from_str(&raw).ok()
}

/// Shows the window where it was last closed (or at the default size and
/// position the first time). SetWindowPlacement moves a window that would
/// end up entirely off-screen, e.g. after its monitor was unplugged.
fn show_window(hwnd: HWND) {
    unsafe {
        let Some(state) = load_window_state() else {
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

fn create_window() -> windows::core::Result<HWND> {
    unsafe {
        let hinstance = GetModuleHandleW(PCWSTR::null())?;
        let class_name = wide(CLASS_NAME);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            // Shows through wherever the transparent page (see below) and
            // no video visual cover the client area — matches the page's
            // old body background.
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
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
            WS_OVERLAPPEDWINDOW,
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
        Ok(hwnd)
    }
}

fn create_d3d11_dxgi_device() -> windows::core::Result<IDXGIDevice> {
    unsafe {
        let mut device = None;
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            windows::Win32::Foundation::HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            None,
        )?;
        device.unwrap().cast::<IDXGIDevice>()
    }
}

fn create_environment() -> webview2_com::Result<ICoreWebView2Environment> {
    let (tx, rx) = mpsc::channel();
    let mut user_data_dir = std::env::temp_dir();
    user_data_dir.push("hydra-webview2");
    let user_data_dir = HSTRING::from(user_data_dir.to_string_lossy().to_string());

    let options = CoreWebView2EnvironmentOptions::default();
    unsafe {
        CreateCoreWebView2EnvironmentWithOptions(
            PCWSTR::null(),
            &user_data_dir,
            &ICoreWebView2EnvironmentOptions::from(options),
            &CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |error_code, environment| {
                let result = (|| {
                    error_code?;
                    environment.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_POINTER).into())
                })();
                tx.send(result).map_err(|_| windows::core::Error::from(windows::Win32::Foundation::E_UNEXPECTED))
            })),
        )?;
    }
    wait_with_pump(rx)?
}

fn create_composition_controller(
    env: &ICoreWebView2Environment,
    hwnd: HWND,
) -> webview2_com::Result<ICoreWebView2CompositionController> {
    let (tx, rx) = mpsc::channel();
    let env3 = env.cast::<ICoreWebView2Environment3>()?;
    unsafe {
        env3.CreateCoreWebView2CompositionController(
            hwnd,
            &CreateCoreWebView2CompositionControllerCompletedHandler::create(Box::new(move |error_code, controller| {
                let result = (|| {
                    error_code?;
                    controller.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_POINTER).into())
                })();
                tx.send(result).map_err(|_| windows::core::Error::from(windows::Win32::Foundation::E_UNEXPECTED))
            })),
        )?;
    }
    wait_with_pump(rx)?
}

const BRIDGE_INIT_JS: &str = r#"
window.__hostBridge = (function () {
  let nextId = 1;
  const pending = new Map();
  const channelListeners = new Map();
  window.chrome.webview.addEventListener('message', (event) => {
    const msg = event.data;
    if (msg && msg.kind === 'reply') {
      const p = pending.get(msg.id);
      if (p) {
        pending.delete(msg.id);
        if (msg.ok) p.resolve(msg.result); else p.reject(new Error(msg.error));
      }
    } else if (msg && msg.kind === 'event') {
      const cb = channelListeners.get(msg.channelId);
      if (cb) cb(msg.payload);
    }
  });
  return {
    invoke(cmd, args) {
      return new Promise((resolve, reject) => {
        const id = nextId++;
        pending.set(id, { resolve, reject });
        window.chrome.webview.postMessage(JSON.stringify({ kind: 'invoke', id, cmd, args: args || {} }));
      });
    },
    registerChannel(channelId, cb) {
      channelListeners.set(channelId, cb);
    },
  };
})();
"#;

#[derive(serde::Deserialize)]
struct InvokeMessage {
    kind: String,
    id: u32,
    cmd: String,
    args: serde_json::Value,
}

type CommandFn = fn(&AppState, &Bridge, serde_json::Value) -> std::result::Result<serde_json::Value, String>;

fn lookup_command(cmd: &str) -> Option<CommandFn> {
    Some(match cmd {
        "log" => commands::log,
        "open_data_folder" => commands::open_data_folder,
        "save_layout" => commands::save_layout,
        "load_layout" => commands::load_layout,
        "reset_streams" => commands::reset_streams,
        "load_volumes" => commands::load_volumes,
        "save_volumes" => commands::save_volumes,
        "load_qualities" => commands::load_qualities,
        "save_qualities" => commands::save_qualities,
        "load_compressed" => commands::load_compressed,
        "save_compressed" => commands::save_compressed,
        "set_compressor" => commands::set_compressor,
        "load_settings" => commands::load_settings,
        "open_url" => commands::open_url,
        "save_settings" => commands::save_settings,
        "load_favorites" => commands::load_favorites,
        "save_favorites" => commands::save_favorites,
        "check_live" => commands::check_live,
        "add_stream" => commands::add_stream,
        "remove_stream" => commands::remove_stream,
        "reload_stream" => commands::reload_stream,
        "resize_tile" => commands::resize_tile,
        "frame_consumed" => commands::frame_consumed,
        "set_mute" => commands::set_mute,
        "set_volume" => commands::set_volume,
        "set_focus" => commands::set_focus,
        "toggle_pause" => commands::toggle_pause,
        "set_paused" => commands::set_paused,
        "seek" => commands::seek,
        "set_gpu_bounds" => commands::set_gpu_bounds,
        "set_fullscreen" => set_fullscreen,
        "window_control" => window_control,
        "set_cursor_hidden" => set_cursor_hidden,
        _ => return None,
    })
}

/// Commands that wait on another program (streamlink, yt-dlp, the shell).
fn is_slow(cmd: &str) -> bool {
    matches!(cmd, "add_stream" | "reload_stream" | "check_live" | "open_url" | "open_data_folder")
}

/// Runs a command from the page off this thread, which has the window to
/// look after. Quick ones share one worker, in the order they were sent, so
/// the last of several volume changes also lands last; slow ones each get a
/// thread, so they don't hold up the rest.
fn dispatch_ipc_command(state: Arc<AppState>, bridge: Bridge, msg: InvokeMessage) {
    type Job = Box<dyn FnOnce() + Send>;
    static WORKER: std::sync::OnceLock<mpsc::Sender<Job>> = std::sync::OnceLock::new();

    let slow = is_slow(&msg.cmd);
    let job: Job = Box::new(move || {
        let result = match lookup_command(&msg.cmd) {
            Some(f) => f(&state, &bridge, msg.args),
            None => Err(format!("unknown command: {}", msg.cmd)),
        };
        match result {
            Ok(value) => bridge.reply_ok(msg.id, value),
            Err(e) => bridge.reply_err(msg.id, e),
        }
    });
    if slow {
        std::thread::spawn(job);
        return;
    }
    let worker = WORKER.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Job>();
        std::thread::spawn(move || rx.into_iter().for_each(|job| job()));
        tx
    });
    let _ = worker.send(job);
}

fn setup_ipc_bridge(webview: &ICoreWebView2, state: Arc<AppState>, bridge: Bridge) -> webview2_com::Result<()> {
    let (tx, rx) = mpsc::channel();
    unsafe {
        webview.AddScriptToExecuteOnDocumentCreated(
            &HSTRING::from(BRIDGE_INIT_JS),
            &AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(move |error_code, _id| {
                tx.send(error_code).ok();
                Ok(())
            })),
        )?;
    }
    wait_with_pump(rx)??;

    let mut token = 0i64;
    unsafe {
        webview.add_WebMessageReceived(
            &WebMessageReceivedEventHandler::create(Box::new(move |_sender, args| {
                if let Some(args) = args {
                    let mut raw = windows::core::PWSTR::null();
                    args.TryGetWebMessageAsString(&mut raw)?;
                    let json = take_pwstr(raw);
                    match serde_json::from_str::<InvokeMessage>(&json) {
                        Ok(msg) if msg.kind == "invoke" => {
                            dispatch_ipc_command(state.clone(), bridge.clone(), msg);
                        }
                        Ok(_) => {}
                        Err(e) => crate::log!("[host] bad IPC message from JS: {e}"),
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;
    }
    Ok(())
}

/// Where the page comes from.
pub enum Ui {
    DevServer(String),
    /// A folder holding the built frontend (index.html + assets/), served
    /// to the page as https://UI_HOST/ via WebView2's virtual host mapping.
    Folder(std::path::PathBuf),
}

/// A reserved .example name, so it can never collide with a real site.
const UI_HOST: &str = "hydra.example";

pub fn run(ui: Ui, state: Arc<AppState>) -> windows::core::Result<()> {
    let hwnd = create_window()?;
    let _ = MAIN_HWND.set(hwnd.0 as isize);

    let dxgi_device = create_d3d11_dxgi_device()?;
    let dcomp_device: IDCompositionDevice = unsafe { DCompositionCreateDevice(&dxgi_device)? };
    let target = unsafe { dcomp_device.CreateTargetForHwnd(hwnd, true)? };
    let root_visual = unsafe { dcomp_device.CreateVisual()? };
    unsafe { target.SetRoot(&root_visual)? };

    let (dcomp_tx, dcomp_rx) = mpsc::channel::<DCompTask>();
    let _ = DCOMP_TASK_TX.set(dcomp_tx);

    let env = create_environment().map_err(poc_err_to_windows)?;
    let composition_controller = create_composition_controller(&env, hwnd).map_err(poc_err_to_windows)?;

    let webview_visual: IDCompositionVisual = unsafe { dcomp_device.CreateVisual()? };
    unsafe {
        root_visual.AddVisual(&webview_visual, true, None::<&IDCompositionVisual>)?;
        composition_controller.SetRootVisualTarget(&webview_visual.cast::<windows::core::IUnknown>()?)?;
        dcomp_device.Commit()?;
    }

    let controller = composition_controller.cast::<ICoreWebView2Controller>()?;
    let mut client_rect = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut client_rect);
        controller.SetBounds(client_rect)?;
        controller.SetIsVisible(true)?;
        // See WM_WINDOWPOSCHANGED: the window may already have moved by now.
        controller.NotifyParentWindowPositionChanged()?;
    }
    HOST.with(|host| {
        *host.borrow_mut() = Some((composition_controller.clone(), controller.clone()));
    });
    // The page changed cursor (e.g. moved onto a button): apply it now, not
    // on the next mouse move. Only fires for mouse input forwarded to the
    // page, so the pointer is over the client area.
    let mut cursor_token = 0i64;
    unsafe {
        composition_controller.add_CursorChanged(
            &CursorChangedEventHandler::create(Box::new(|_sender, _args| {
                apply_cursor();
                Ok(())
            })),
            &mut cursor_token,
        )?;
    }

    // Transparent page background, so video visuals placed *below* the
    // webview visual (gpu_video.rs) show through wherever the DOM doesn't
    // paint, and DOM overlays (status text, tile controls) draw over video.
    unsafe {
        controller
            .cast::<ICoreWebView2Controller2>()?
            .SetDefaultBackgroundColor(COREWEBVIEW2_COLOR { A: 0, R: 0, G: 0, B: 0 })?;
    }
    let webview = unsafe { controller.CoreWebView2()? };
    // CSS `app-region: drag` marks the page's title bar (see hit_test).
    unsafe {
        webview.Settings()?.cast::<ICoreWebView2Settings9>()?.SetIsNonClientRegionSupportEnabled(true)?;
        // No browser shortcuts: Ctrl+R would restart every stream, and
        // printing or searching the page makes no sense. Copy and paste stay.
        webview.Settings()?.cast::<ICoreWebView2Settings3>()?.SetAreBrowserAcceleratorKeysEnabled(false)?;
        // Nor "Inspect" in the input's menu, except while developing.
        webview.Settings()?.SetAreDevToolsEnabled(cfg!(debug_assertions))?;
    }
    let (bridge, outbound_rx) = Bridge::new();
    DRAIN.with(|d| {
        *d.borrow_mut() = Some(DrainState {
            webview: webview.clone(),
            outbound_rx,
            dcomp_rx,
            dcomp_device: dcomp_device.clone(),
            root_visual: root_visual.clone(),
            webview_visual: webview_visual.clone(),
        })
    });
    // Anything queued before the drain state existed.
    wake();
    setup_ipc_bridge(&webview, state, bridge.clone()).map_err(poc_err_to_windows)?;
    WINDOW_BRIDGE.with(|b| *b.borrow_mut() = Some(bridge));

    let navigate_url = match ui {
        Ui::DevServer(url) => url,
        Ui::Folder(dir) => {
            unsafe {
                webview.cast::<ICoreWebView2_3>()?.SetVirtualHostNameToFolderMapping(
                    &HSTRING::from(UI_HOST),
                    &HSTRING::from(dir.to_string_lossy().to_string()),
                    COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_DENY_CORS,
                )?;
            }
            format!("https://{UI_HOST}/index.html")
        }
    };
    let url = HSTRING::from(navigate_url);
    unsafe { webview.Navigate(&url)? };

    crate::log!("[host] main window is live");

    let mut msg = MSG::default();
    unsafe {
        // 0 = WM_QUIT, -1 = error.
        while !matches!(GetMessageW(&mut msg, None, 0, 0).0, 0 | -1) {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    DRAIN.with(|d| *d.borrow_mut() = None);
    HOST.with(|host| *host.borrow_mut() = None);
    WINDOW_BRIDGE.with(|b| *b.borrow_mut() = None);
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    Ok(())
}

fn poc_err_to_windows(e: webview2_com::Error) -> windows::core::Error {
    match e {
        webview2_com::Error::WindowsError(e) => e,
        other => windows::core::Error::new(windows::Win32::Foundation::E_FAIL, format!("{other}")),
    }
}
