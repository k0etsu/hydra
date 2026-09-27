//! Option B, milestone 1: prove that a WebView2 instance can be hosted via
//! `ICoreWebView2CompositionController` (DirectComposition visual-tree
//! hosting) instead of wry's default windowed `ICoreWebView2Controller`,
//! and that an arbitrary DirectComposition visual can be stacked *above*
//! that hosted page's own content within the same window.
//!
//! Why this matters: Option A (see overlay.rs) proved GPU-decoded video can
//! be composited correctly *next to* a WebView2 window, but only by using a
//! second, fully opaque top-level window — which meant nothing in our own
//! DOM could ever be drawn on top of the video (see the GpuTile.vue
//! rewrite: the control bar had to be moved to occupy space the overlay
//! never covers, rather than truly overlaying the video). Composition
//! hosting puts the page's own rendered content into a DirectComposition
//! visual *we* own, in a tree *we* control — so a second visual (eventually:
//! one fed by mpv's decoded frames) can be freely interleaved above or below
//! it, exactly like any other layer in the same window.
//!
//! This module is a standalone proof: it does not touch mpv yet, and it
//! deliberately hosts a *separate* window/webview from Tauri's own — wry has
//! no public API to swap its own main-window controller for a composition
//! one, so proving this out here first (before deciding whether/how to
//! replace Tauri's window) keeps the blast radius contained. If this holds
//! up, the next milestone is feeding an mpv-rendered D3D11 texture into the
//! second visual in place of the flat color square.
//!
//! Wired up for manual testing via the `spawn_composition_poc` Tauri
//! command — not part of the normal tile-grid UI.

use std::cell::RefCell;
use std::sync::mpsc;

use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::{
    core::{Interface, HSTRING, PCWSTR},
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_HARDWARE,
            Direct3D11::{D3D11CreateDevice, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION},
            DirectComposition::{
                DCompositionCreateDevice, IDCompositionDevice, IDCompositionSurface,
                IDCompositionVisual,
            },
            Dxgi::{Common::DXGI_FORMAT_B8G8R8A8_UNORM, Common::DXGI_ALPHA_MODE_PREMULTIPLIED, IDXGIDevice, IDXGISurface1},
            Gdi::{CreateSolidBrush, FillRect, HBRUSH},
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect,
            PeekMessageW, PostQuitMessage, RegisterClassExW, ShowWindow, TranslateMessage,
            CS_HREDRAW, CS_VREDRAW, MSG, PM_REMOVE, SW_SHOW, WM_DESTROY, WM_LBUTTONDOWN,
            WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL,
            WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETFOCUS, WM_SIZE, WNDCLASSEXW, WS_EX_APPWINDOW,
            WS_OVERLAPPEDWINDOW,
        },
    },
};

// WebView2's composition mode gives WebView2 no HWND of its own, so Windows
// has nothing to route WM_MOUSEMOVE/WM_LBUTTONDOWN/etc or focus to — the
// host window (this one) must forward them itself via SendMouseInput and
// MoveFocus. Stashed thread-local (not passed through wnd_proc's opaque
// C callback signature) since everything here runs on one dedicated thread.
thread_local! {
    static HOST: RefCell<Option<(ICoreWebView2CompositionController, ICoreWebView2Controller)>> =
        const { RefCell::new(None) };
}

fn forward_mouse_input(msg: u32, wparam: WPARAM, lparam: LPARAM) {
    HOST.with(|host| {
        let host = host.borrow();
        let Some((composition_controller, _)) = host.as_ref() else { return };
        // WM_* mouse message values and COREWEBVIEW2_MOUSE_EVENT_KIND values
        // are numerically identical by design (both mirror the Win32 codes),
        // so the message id can be passed straight through.
        let kind = COREWEBVIEW2_MOUSE_EVENT_KIND(msg as i32);
        // Low word of wParam is the same MK_* button/modifier bitmask Win32
        // uses, which WebView2's virtual-keys flags are defined to match.
        let virtual_keys = COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS((wparam.0 & 0xFFFF) as i32);
        let mouse_data = if msg == WM_MOUSEWHEEL {
            (wparam.0 >> 16) as u32
        } else {
            0
        };
        let point = POINT {
            x: (lparam.0 & 0xFFFF) as i16 as i32,
            y: ((lparam.0 >> 16) & 0xFFFF) as i16 as i32,
        };
        unsafe {
            let _ = composition_controller.SendMouseInput(kind, virtual_keys, mouse_data, point);
        }
    });
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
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
        WM_SIZE => {
            HOST.with(|host| {
                if let Some((_, controller)) = host.borrow().as_ref() {
                    let mut rect = RECT::default();
                    unsafe {
                        let _ = GetClientRect(hwnd, &mut rect);
                        let _ = controller.SetBounds(rect);
                    }
                }
            });
        }
        WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP
        | WM_MBUTTONDOWN | WM_MBUTTONUP | WM_MOUSEWHEEL => {
            forward_mouse_input(msg, wparam, lparam);
        }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

const CLASS_NAME: &str = "StreamMultiviewCompositionPocWindow";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn create_window() -> windows::core::Result<HWND> {
    unsafe {
        let hinstance = GetModuleHandleW(PCWSTR::null())?;
        let class_name = wide(CLASS_NAME);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        // Ignore failure: benign if a previous run already registered it
        // (class registration is per-process, not per-call).
        RegisterClassExW(&wc);

        let title = wide("Option B PoC — DirectComposition + WebView2");
        let hwnd = CreateWindowExW(
            WS_EX_APPWINDOW,
            PCWSTR(class_name.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_OVERLAPPEDWINDOW,
            200,
            200,
            900,
            700,
            None,
            None,
            Some(hinstance.into()),
            None,
        )?;
        let _ = ShowWindow(hwnd, SW_SHOW);
        Ok(hwnd)
    }
}

/// D3D11 device with BGRA support (required for DirectComposition interop)
/// plus its DXGI face, which `DCompositionCreateDevice` needs.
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

/// Paints a flat color into a small DirectComposition surface via GDI
/// (IDXGISurface1::GetDC) — the simplest possible "we drew something here"
/// proof, standing in for a future mpv-fed D3D11 texture.
fn create_color_surface(dcomp_device: &IDCompositionDevice, width: u32, height: u32) -> windows::core::Result<IDCompositionSurface> {
    unsafe {
        let surface = dcomp_device.CreateSurface(
            width,
            height,
            DXGI_FORMAT_B8G8R8A8_UNORM,
            DXGI_ALPHA_MODE_PREMULTIPLIED,
        )?;
        let mut offset = POINT::default();
        let dxgi_surface: IDXGISurface1 = surface.BeginDraw(None, &mut offset)?;
        let hdc = dxgi_surface.GetDC(true)?;
        let rect = RECT {
            left: offset.x,
            top: offset.y,
            right: offset.x + width as i32,
            bottom: offset.y + height as i32,
        };
        // Solid red-orange — deliberately loud so it's unmistakable in a
        // screenshot when it lands on top of live page content.
        let brush: HBRUSH = CreateSolidBrush(windows::Win32::Foundation::COLORREF(0x0033AAFF));
        FillRect(hdc, &rect, brush);
        dxgi_surface.ReleaseDC(None)?;
        surface.EndDraw()?;
        Ok(surface)
    }
}

fn create_environment() -> webview2_com::Result<ICoreWebView2Environment> {
    let (tx, rx) = mpsc::channel();
    // Separate user-data folder from Tauri's own WebView2 instance — two
    // environments pointed at the same folder from different processes'
    // worth of options is unsupported and errors out.
    let mut user_data_dir = std::env::temp_dir();
    user_data_dir.push("stream-multiview-compositor-poc");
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

// Milestone 3: Tauri's invoke()/Channel system only works because wry
// registers a custom `ipc://` protocol on its webview and intercepts
// requests to it — there is no such protocol here, since this window's
// WebView2 isn't created by wry at all. This is a minimal replacement
// built directly on WebView2's own message-passing primitives:
// `chrome.webview.postMessage` (JS -> native, always a JSON string here)
// and `PostWebMessageAsJson` (native -> JS, arrives as a parsed object on
// the `message` event, per WebView2's own contract). Not yet handling the
// real command set (add_stream, add_gpu_stream, ...) — just proving the
// round trip with a "ping" command before migrating the frontend over.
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
window.__hostBridge.invoke('ping', { msg: 'hello from js' })
  .then((result) => { window.__hostBridge.invoke('jslog', { text: 'PING OK: ' + JSON.stringify(result) }); })
  .catch((err) => { window.__hostBridge.invoke('jslog', { text: 'PING FAILED: ' + err.message }); });
"#;

#[derive(serde::Deserialize)]
struct InvokeMessage {
    kind: String,
    id: u32,
    cmd: String,
    args: serde_json::Value,
}

#[derive(serde::Serialize)]
struct ReplyMessage<'a> {
    kind: &'a str,
    id: u32,
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

/// Dispatches one decoded invoke message to its command handler. Only
/// "ping" exists so far — this is where add_stream/add_gpu_stream/etc.
/// get wired in once the transport itself is proven.
fn dispatch_ipc_command(webview: &ICoreWebView2, msg: InvokeMessage) {
    eprintln!("[compositor_poc] IPC invoke received: cmd={} args={}", msg.cmd, msg.args);
    let reply = match msg.cmd.as_str() {
        "ping" => ReplyMessage { kind: "reply", id: msg.id, ok: true, result: Some(msg.args), error: None },
        "jslog" => {
            if let Some(text) = msg.args.get("text").and_then(|v| v.as_str()) {
                eprintln!("[compositor_poc] [js] {text}");
            }
            ReplyMessage { kind: "reply", id: msg.id, ok: true, result: None, error: None }
        }
        other => ReplyMessage {
            kind: "reply",
            id: msg.id,
            ok: false,
            result: None,
            error: Some(format!("unknown command: {other}")),
        },
    };
    if let Ok(json) = serde_json::to_string(&reply) {
        unsafe {
            let _ = webview.PostWebMessageAsJson(&HSTRING::from(json));
        }
    }
}

fn setup_ipc_bridge(webview: &ICoreWebView2) -> webview2_com::Result<()> {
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

    let webview_for_handler = webview.clone();
    let mut token = 0i64;
    unsafe {
        webview.add_WebMessageReceived(
            &WebMessageReceivedEventHandler::create(Box::new(move |_sender, args| {
                if let Some(args) = args {
                    let mut raw = windows::core::PWSTR::null();
                    unsafe { args.TryGetWebMessageAsString(&mut raw)? };
                    let json = take_pwstr(raw);
                    match serde_json::from_str::<InvokeMessage>(&json) {
                        Ok(msg) if msg.kind == "invoke" => dispatch_ipc_command(&webview_for_handler, msg),
                        Ok(_) => {}
                        Err(e) => eprintln!("[compositor_poc] bad IPC message from JS: {e}"),
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;
    }
    Ok(())
}

fn run(navigate_url: String) -> windows::core::Result<()> {
    let hwnd = create_window()?;

    let dxgi_device = create_d3d11_dxgi_device()?;
    let dcomp_device: IDCompositionDevice = unsafe { DCompositionCreateDevice(&dxgi_device)? };
    let target = unsafe { dcomp_device.CreateTargetForHwnd(hwnd, true)? };
    let root_visual = unsafe { dcomp_device.CreateVisual()? };
    unsafe { target.SetRoot(&root_visual)? };

    let env = create_environment().map_err(poc_err_to_windows)?;
    let composition_controller = create_composition_controller(&env, hwnd).map_err(poc_err_to_windows)?;

    // The webview's own content lives in this visual — SetRootVisualTarget
    // tells WebView2 to render into it instead of presenting to an HWND
    // directly, which is the whole point of composition hosting.
    let webview_visual: IDCompositionVisual = unsafe { dcomp_device.CreateVisual()? };
    unsafe {
        root_visual.AddVisual(&webview_visual, true, None::<&IDCompositionVisual>)?;
        composition_controller.SetRootVisualTarget(&webview_visual.cast::<windows::core::IUnknown>()?)?;
    }

    let controller = composition_controller.cast::<ICoreWebView2Controller>()?;
    unsafe {
        controller.SetBounds(RECT { left: 0, top: 0, right: 900, bottom: 700 })?;
        controller.SetIsVisible(true)?;
    }
    HOST.with(|host| {
        *host.borrow_mut() = Some((composition_controller.clone(), controller.clone()));
    });

    let webview = unsafe { controller.CoreWebView2()? };
    setup_ipc_bridge(&webview).map_err(poc_err_to_windows)?;
    let url = HSTRING::from(navigate_url);
    unsafe { webview.Navigate(&url)? };

    // The proof: a second visual, inserted *above* the webview visual in
    // the same tree, overlapping part of the page. Option A could never do
    // this without either hiding the DOM under an opaque top-level window
    // or hiding this square under the DOM — here both are real siblings in
    // one compositor's z-order.
    let color_surface = create_color_surface(&dcomp_device, 220, 140)?;
    let color_visual = unsafe { dcomp_device.CreateVisual()? };
    unsafe {
        color_visual.SetContent(&color_surface)?;
        color_visual.SetOffsetX2(340.0)?;
        color_visual.SetOffsetY2(260.0)?;
        root_visual.AddVisual(&color_visual, true, &webview_visual)?;
        dcomp_device.Commit()?;
    }

    eprintln!("[compositor_poc] composition-hosted webview + overlay visual are live");

    let mut msg = MSG::default();
    loop {
        unsafe {
            let has_msg = PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool();
            if has_msg {
                if msg.message == windows::Win32::UI::WindowsAndMessaging::WM_QUIT {
                    break;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            } else {
                std::thread::sleep(std::time::Duration::from_millis(4));
            }
        }
    }

    HOST.with(|host| *host.borrow_mut() = None);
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

/// Spawns the whole proof-of-concept (window + composition-hosted webview +
/// overlay visual) on its own dedicated thread, since it needs its own
/// message loop distinct from Tauri's.
#[tauri::command]
pub fn spawn_composition_poc(url: String) -> std::result::Result<(), String> {
    std::thread::spawn(move || {
        if let Err(e) = run(url) {
            eprintln!("[compositor_poc] failed: {e}");
        }
    });
    Ok(())
}
