//! The page's WebView2. It's hosted through a composition controller, which
//! draws into a layer of our window instead of having a window of its own, so
//! videos can go right below the page. In return, everything Windows would
//! send to that window (mouse, focus, cursor, size) is passed on from here.

use std::cell::RefCell;
use std::sync::{mpsc, Arc};

use serde_json::Value;
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::core::{implement, Interface, Ref, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, POINTL, RECT, WPARAM};
use windows::Win32::Graphics::DirectComposition::IDCompositionVisual;
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::Com::IDataObject;
use windows::Win32::System::Ole::{IDropTarget, IDropTarget_Impl, OleInitialize, RegisterDragDrop, RevokeDragDrop, DROPEFFECT};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, LoadCursorW, PostMessageW, SetCursor, HCURSOR, IDC_ARROW, WM_APP, WM_MOUSEWHEEL,
};

use crate::commands::{arg, AppState};
use crate::ipc::{self, Bridge};
use crate::window;

/// Where the page comes from.
pub enum Ui {
    DevServer(String),
    /// A folder holding the built frontend (index.html + assets/), served
    /// to the page as https://UI_HOST/ via WebView2's virtual host mapping.
    Folder(std::path::PathBuf),
}

/// A reserved .example name, so it can never collide with a real site.
const UI_HOST: &str = "hydra.example";

thread_local! {
    static HOST: RefCell<Option<(ICoreWebView2CompositionController, ICoreWebView2Controller)>> =
        const { RefCell::new(None) };
}

/// Creates the page's WebView2, drawing into `layer`. It's empty until
/// load().
pub fn create(hwnd: HWND, layer: &IDCompositionVisual) -> webview2_com::Result<ICoreWebView2> {
    let env = create_environment()?;
    let composition_controller = create_composition_controller(&env, hwnd)?;
    let controller = composition_controller.cast::<ICoreWebView2Controller>()?;
    unsafe {
        composition_controller.SetRootVisualTarget(&layer.cast::<windows::core::IUnknown>()?)?;
        // The page changed the cursor (moved onto a button): apply it now, not
        // on the next mouse move. Only comes with mouse input passed on to the
        // page, so the pointer is over it.
        let mut token = 0i64;
        composition_controller.add_CursorChanged(
            &CursorChangedEventHandler::create(Box::new(|_sender, _args| {
                apply_cursor();
                Ok(())
            })),
            &mut token,
        )?;
        controller.SetIsVisible(true)?;
        // See-through where the page paints nothing, for the videos below.
        controller
            .cast::<ICoreWebView2Controller2>()?
            .SetDefaultBackgroundColor(COREWEBVIEW2_COLOR { A: 0, R: 0, G: 0, B: 0 })?;
        let webview = controller.CoreWebView2()?;
        let settings = webview.Settings()?;
        // CSS `app-region: drag` marks the page's title bar (is_page_caption).
        settings.cast::<ICoreWebView2Settings9>()?.SetIsNonClientRegionSupportEnabled(true)?;
        // No browser shortcuts: Ctrl+R would restart every stream, and
        // printing or searching the page makes no sense. Copy and paste stay.
        settings.cast::<ICoreWebView2Settings3>()?.SetAreBrowserAcceleratorKeysEnabled(false)?;
        // Nor "Inspect" in the input's menu, except while developing.
        settings.SetAreDevToolsEnabled(cfg!(debug_assertions))?;
        HOST.with(|host| *host.borrow_mut() = Some((composition_controller, controller)));
        fit(hwnd);
        accept_drops(hwnd);
        Ok(webview)
    }
}

/// Connects the page's commands and opens it.
pub fn load(webview: &ICoreWebView2, ui: Ui, state: Arc<AppState>, bridge: Bridge) -> webview2_com::Result<()> {
    unsafe {
        let (tx, rx) = mpsc::channel();
        webview.AddScriptToExecuteOnDocumentCreated(
            &HSTRING::from(ipc::INIT_JS),
            &AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(move |error_code, _id| {
                tx.send(error_code).ok();
                Ok(())
            })),
        )?;
        wait_with_pump(rx)??;
        let mut token = 0i64;
        webview.add_WebMessageReceived(
            &WebMessageReceivedEventHandler::create(Box::new(move |_sender, args| {
                if let Some(args) = args {
                    let mut raw = windows::core::PWSTR::null();
                    args.TryGetWebMessageAsString(&mut raw)?;
                    ipc::dispatch(state.clone(), bridge.clone(), &take_pwstr(raw));
                }
                Ok(())
            })),
            &mut token,
        )?;
        let url = match ui {
            Ui::DevServer(url) => url,
            Ui::Folder(dir) => {
                webview.cast::<ICoreWebView2_3>()?.SetVirtualHostNameToFolderMapping(
                    &HSTRING::from(UI_HOST),
                    &HSTRING::from(dir.as_path()),
                    COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_DENY_CORS,
                )?;
                format!("https://{UI_HOST}/index.html")
            }
        };
        webview.Navigate(&HSTRING::from(url))?;
    }
    Ok(())
}

pub fn close(hwnd: HWND) {
    unsafe { let _ = RevokeDragDrop(hwnd); }
    HOST.with(|host| *host.borrow_mut() = None);
}

/// Links dragged in from a browser go to the page (App.vue), like the
/// mouse does: Windows tells the window, which has to pass it on.
fn accept_drops(hwnd: HWND) {
    let target: IDropTarget = DropTarget(hwnd).into();
    if let Err(e) = unsafe { OleInitialize(None).and_then(|()| RegisterDragDrop(hwnd, &target)) } {
        crate::log!("[webview] dropping links in won't work: {e}");
    }
}

#[implement(IDropTarget)]
struct DropTarget(HWND);

impl DropTarget {
    /// The page's controller, and a point on the screen in the page's terms.
    fn forward(&self, pt: &POINTL, f: impl FnOnce(&ICoreWebView2CompositionController3, POINT) -> windows::core::Result<()>) -> windows::core::Result<()> {
        let mut point = POINT { x: pt.x, y: pt.y };
        unsafe { let _ = ScreenToClient(self.0, &mut point); }
        HOST.with(|host| match host.borrow().as_ref() {
            Some((composition_controller, _)) => f(&composition_controller.cast()?, point),
            None => Ok(()),
        })
    }
}

impl IDropTarget_Impl for DropTarget_Impl {
    fn DragEnter(&self, data: Ref<'_, IDataObject>, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> windows::core::Result<()> {
        self.forward(pt, |c, point| unsafe { c.DragEnter(data.as_ref(), keys.0, point, effect.cast()) })
    }

    fn DragOver(&self, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> windows::core::Result<()> {
        self.forward(pt, |c, point| unsafe { c.DragOver(keys.0, point, effect.cast()) })
    }

    fn DragLeave(&self) -> windows::core::Result<()> {
        HOST.with(|host| match host.borrow().as_ref() {
            Some((composition_controller, _)) => unsafe { composition_controller.cast::<ICoreWebView2CompositionController3>()?.DragLeave() },
            None => Ok(()),
        })
    }

    fn Drop(&self, data: Ref<'_, IDataObject>, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> windows::core::Result<()> {
        self.forward(pt, |c, point| unsafe { c.Drop(data.as_ref(), keys.0, point, effect.cast()) })
    }
}

/// The window has the keyboard: give it to the page.
pub fn focus() {
    HOST.with(|host| {
        if let Some((_, controller)) = host.borrow().as_ref() {
            unsafe { let _ = controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC); }
        }
    });
}

/// Fills the window with the page, after any change of its size or place.
pub fn fit(hwnd: HWND) {
    HOST.with(|host| {
        if let Some((_, controller)) = host.borrow().as_ref() {
            let mut rect = RECT::default();
            unsafe {
                let _ = GetClientRect(hwnd, &mut rect);
                let _ = controller.SetBounds(rect);
                // Without being told that the window moved, WebView2 opens
                // popups (<select> lists) relative to the screen's corner.
                let _ = controller.NotifyParentWindowPositionChanged();
            }
        }
    });
}

/// Whether the page marked this client point as a window-drag area.
pub fn is_page_caption(point: POINT) -> bool {
    HOST.with(|host| {
        let host = host.borrow();
        let Some((composition_controller, _)) = host.as_ref() else { return false };
        let Ok(c4) = composition_controller.cast::<ICoreWebView2CompositionController4>() else { return false };
        let mut kind = COREWEBVIEW2_NON_CLIENT_REGION_KIND::default();
        unsafe { c4.GetNonClientRegionAtPoint(point, &mut kind) }.is_ok()
            && kind == COREWEBVIEW2_NON_CLIENT_REGION_KIND_CAPTION
    })
}

// WebView2 only learns the mouse has left if told — otherwise the page
// keeps :hover on whatever was last under the cursor (e.g. a tile's
// control overlay stays up). Windows only reports WM_MOUSELEAVE after
// TrackMouseEvent asks for it, and that request is one-shot, so it's
// re-armed on the first move after each leave. Defined here rather than
// enabling the Win32_UI_Controls feature for one constant; it has the same
// value as COREWEBVIEW2_MOUSE_EVENT_KIND_LEAVE, so it forwards as-is.
pub const WM_MOUSELEAVE: u32 = 0x02A3;

thread_local! {
    static TRACKING_LEAVE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub fn track_mouse_leave(hwnd: HWND) {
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

pub fn mouse_left(hwnd: HWND) {
    TRACKING_LEAVE.with(|t| t.set(false));
    forward_mouse_input(hwnd, WM_MOUSELEAVE, WPARAM(0), LPARAM(0));
}

pub fn forward_mouse_input(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) {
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
pub const WM_APP_CURSOR: u32 = WM_APP + 2;

/// Applies the pointer over the client area: hidden, the page's, or the
/// window class's arrow. Main thread only (SetCursor is per thread).
pub fn apply_cursor() {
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

pub fn set_cursor_hidden(_state: &AppState, _bridge: &Bridge, args: Value) -> std::result::Result<Value, String> {
    let a: SetCursorHiddenArgs = arg(args)?;
    CURSOR_HIDDEN.store(a.hidden, std::sync::atomic::Ordering::Release);
    // Applied now, not at the next mouse move: the pointer is resting.
    unsafe { PostMessageW(Some(window::main()?), WM_APP_CURSOR, WPARAM(0), LPARAM(0)) }.map_err(|e| e.to_string())?;
    Ok(Value::Null)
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
