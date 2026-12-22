//! The page's WebView2. It's hosted through a composition controller, which
//! draws into a layer of our window instead of having a window of its own, so
//! videos can go right below the page. In return, everything Windows would
//! send to that window (mouse, focus, cursor, size) is passed on from here.

use std::cell::{Cell, RefCell};
use std::sync::{mpsc, Arc, Mutex};

use serde_json::Value;
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::core::{implement, w, Interface, Ref, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, POINTL, RECT, WPARAM};
use windows::Win32::Graphics::DirectComposition::IDCompositionVisual;
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::Com::{IDataObject, DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{
    IDropTarget, IDropTarget_Impl, OleInitialize, RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop, CF_UNICODETEXT,
    DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_NONE,
};
use windows::Win32::System::SystemServices::{MK_SHIFT, MODIFIERKEYS_FLAGS};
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

/// Links dragged in from a browser. WebView2 hears about the drag like it
/// does the mouse, so the page can show where it would go, but not about
/// the drop: it can turn one into a cancelled drag. The link goes to the
/// page from here instead, on the channel listen_for_drops gave.
fn accept_drops(hwnd: HWND) {
    let target: IDropTarget = DropTarget { hwnd, effect: Cell::new(DROPEFFECT_NONE) }.into();
    if let Err(e) = unsafe { OleInitialize(None).and_then(|()| RegisterDragDrop(hwnd, &target)) } {
        crate::log!("[webview] dropping links in won't work: {e}");
    }
}

static DROPS: Mutex<Option<(Bridge, u32)>> = Mutex::new(None);

#[derive(serde::Deserialize)]
struct ListenArgs {
    channel: u32,
}

/// Where dropped text goes: {text, x, y, shift}, the point in the page's
/// pixels times the window's scale, and whether Shift was held.
pub fn listen_for_drops(_state: &AppState, bridge: &Bridge, args: Value) -> std::result::Result<Value, String> {
    let a: ListenArgs = arg(args)?;
    *DROPS.lock().unwrap() = Some((bridge.clone(), a.channel));
    Ok(Value::Null)
}

/// What a browser gives for a dragged link (or text): the link, or the text.
fn dropped_text(data: &IDataObject) -> Option<String> {
    let link = unsafe { RegisterClipboardFormatW(w!("UniformResourceLocatorW")) } as u16;
    [link, CF_UNICODETEXT.0].into_iter().find_map(|format| unsafe {
        let wanted = FORMATETC {
            cfFormat: format,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        let mut medium = data.GetData(&wanted).ok()?;
        let global = medium.u.hGlobal;
        let chars = GlobalLock(global) as *const u16;
        let text = (!chars.is_null()).then(|| {
            let all = std::slice::from_raw_parts(chars, GlobalSize(global) / 2);
            String::from_utf16_lossy(&all[..all.iter().position(|&c| c == 0).unwrap_or(all.len())])
        });
        let _ = GlobalUnlock(global);
        ReleaseStgMedium(&mut medium);
        text.filter(|t| !t.trim().is_empty())
    })
}

#[implement(IDropTarget)]
struct DropTarget {
    hwnd: HWND,
    /// What the drag gets: copy (or link, if that's all the source allows)
    /// when it carries text, otherwise nothing.
    effect: Cell<DROPEFFECT>,
}

impl DropTarget {
    fn client(&self, pt: &POINTL) -> POINT {
        let mut point = POINT { x: pt.x, y: pt.y };
        unsafe { let _ = ScreenToClient(self.hwnd, &mut point); }
        point
    }

    /// Tells WebView2, which only shows the drag. What it would make of the
    /// drag doesn't count.
    fn tell_page(&self, f: impl FnOnce(&ICoreWebView2CompositionController3, *mut u32) -> windows::core::Result<()>) {
        HOST.with(|host| {
            if let Some(c) = host.borrow().as_ref().and_then(|(c, _)| c.cast().ok()) {
                let mut ignored = DROPEFFECT_COPY.0;
                let _ = f(&c, &mut ignored);
            }
        });
    }
}

impl IDropTarget_Impl for DropTarget_Impl {
    fn DragEnter(&self, data: Ref<'_, IDataObject>, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> windows::core::Result<()> {
        let allowed = unsafe { *effect };
        let text = data.as_ref().and_then(dropped_text).is_some();
        self.effect.set(match () {
            _ if !text => DROPEFFECT_NONE,
            _ if allowed.0 & DROPEFFECT_COPY.0 != 0 => DROPEFFECT_COPY,
            _ if allowed.0 & DROPEFFECT_LINK.0 != 0 => DROPEFFECT_LINK,
            _ => DROPEFFECT_NONE,
        });
        let point = self.client(pt);
        self.tell_page(|c, ignored| unsafe { c.DragEnter(data.as_ref(), keys.0, point, ignored) });
        unsafe { *effect = self.effect.get() };
        Ok(())
    }

    fn DragOver(&self, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> windows::core::Result<()> {
        let point = self.client(pt);
        self.tell_page(|c, ignored| unsafe { c.DragOver(keys.0, point, ignored) });
        unsafe { *effect = self.effect.get() };
        Ok(())
    }

    fn DragLeave(&self) -> windows::core::Result<()> {
        self.tell_page(|c, _| unsafe { c.DragLeave() });
        Ok(())
    }

    fn Drop(&self, data: Ref<'_, IDataObject>, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> windows::core::Result<()> {
        self.tell_page(|c, _| unsafe { c.DragLeave() });
        let point = self.client(pt);
        if let (Some(text), Some((bridge, channel))) = (data.as_ref().and_then(dropped_text), DROPS.lock().unwrap().as_ref()) {
            let shift = keys.0 & MK_SHIFT.0 != 0;
            bridge.send_event(*channel, serde_json::json!({ "text": text, "x": point.x, "y": point.y, "shift": shift }));
        }
        unsafe { *effect = self.effect.get() };
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::STGMEDIUM;
    use windows::Win32::System::Memory::{GlobalAlloc, GMEM_MOVEABLE};
    use windows::Win32::UI::Shell::SHCreateDataObject;

    fn dragged(format: u16, text: &str) -> IDataObject {
        unsafe {
            let data: IDataObject = SHCreateDataObject(None, None, None::<&IDataObject>).unwrap();
            let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
            let global = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2).unwrap();
            std::ptr::copy_nonoverlapping(wide.as_ptr(), GlobalLock(global) as *mut u16, wide.len());
            let _ = GlobalUnlock(global);
            let format = FORMATETC { cfFormat: format, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };
            let mut medium = STGMEDIUM { tymed: TYMED_HGLOBAL.0 as u32, ..Default::default() };
            medium.u.hGlobal = global;
            data.SetData(&format, &medium, true).unwrap();
            data
        }
    }

    #[test]
    fn reads_dragged_links_and_text() {
        let link = unsafe { RegisterClipboardFormatW(w!("UniformResourceLocatorW")) } as u16;
        assert_eq!(dropped_text(&dragged(link, "https://www.twitch.tv/xqc")).as_deref(), Some("https://www.twitch.tv/xqc"));
        assert_eq!(dropped_text(&dragged(CF_UNICODETEXT.0, "xqc, shroud")).as_deref(), Some("xqc, shroud"));
        assert_eq!(dropped_text(&dragged(CF_UNICODETEXT.0, " ")), None);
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
