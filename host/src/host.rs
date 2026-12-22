//! Runs the main window. It's made of layers (DirectComposition visuals):
//! the page on top (webview.rs), and the GPU-rendered videos below it
//! (gpu_video.rs), which show wherever the page is see-through.
//!
//! The layers and the page belong to the window's thread. Others queue what
//! they want done with them here.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, OnceLock};

use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2;
use windows::core::{Interface, HSTRING};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{D3D11CreateDevice, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION};
use windows::Win32::Graphics::DirectComposition::{DCompositionCreateDevice, IDCompositionDevice, IDCompositionVisual};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, DispatchMessageW, GetMessageW, PostMessageW, TranslateMessage, MSG, WM_APP,
};

use crate::commands::AppState;
use crate::ipc::Bridge;
use crate::webview::{self, Ui};
use crate::window;

/// Gets the device, the window's root layer and the page's layer.
type DCompTask = Box<dyn FnOnce(&IDCompositionDevice, &IDCompositionVisual, &IDCompositionVisual) + Send>;
static DCOMP_TASK_TX: OnceLock<mpsc::Sender<DCompTask>> = OnceLock::new();

/// Runs `task` on the window's thread, to change its layers.
pub fn submit_dcomp_task(
    task: impl FnOnce(&IDCompositionDevice, &IDCompositionVisual, &IDCompositionVisual) + Send + 'static,
) {
    if let Some(tx) = DCOMP_TASK_TX.get() {
        let _ = tx.send(Box::new(task));
        wake();
    }
}

/// Posted to the window when something is queued. While its edge or title bar
/// is being dragged, Windows runs a message loop of its own instead of ours,
/// and this still gets through, so videos follow a resize right away.
pub const WM_APP_DRAIN: u32 = WM_APP + 1;
/// One is on its way already. Cleared before the queues are emptied, so
/// whatever is queued after that posts another.
static WAKE_PENDING: AtomicBool = AtomicBool::new(false);

/// Has the window's thread empty the queues. For any thread.
pub fn wake() {
    let Ok(hwnd) = window::main() else { return };
    if !WAKE_PENDING.swap(true, Ordering::AcqRel) {
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_APP_DRAIN, WPARAM(0), LPARAM(0));
        }
    }
}

struct Queues {
    /// For the page (ipc.rs).
    messages: mpsc::Receiver<String>,
    webview: ICoreWebView2,
    tasks: mpsc::Receiver<DCompTask>,
    device: IDCompositionDevice,
    root: IDCompositionVisual,
    page: IDCompositionVisual,
}

thread_local! {
    static QUEUES: RefCell<Option<Queues>> = const { RefCell::new(None) };
}

pub fn drain_queues() {
    WAKE_PENDING.store(false, Ordering::Release);
    QUEUES.with_borrow(|queues| {
        let Some(q) = queues else { return };
        for json in q.messages.try_iter() {
            unsafe {
                let _ = q.webview.PostWebMessageAsJson(&HSTRING::from(json));
            }
        }
        for task in q.tasks.try_iter() {
            task(&q.device, &q.root, &q.page);
        }
    });
}

/// Opens the window and runs until it's closed.
pub fn run(ui: Ui, state: Arc<AppState>) -> windows::core::Result<()> {
    let hwnd = window::create()?;

    let device: IDCompositionDevice = unsafe { DCompositionCreateDevice(&create_d3d11_dxgi_device()?)? };
    let target = unsafe { device.CreateTargetForHwnd(hwnd, true)? };
    let root = unsafe { device.CreateVisual()? };
    let page = unsafe { device.CreateVisual()? };
    unsafe {
        target.SetRoot(&root)?;
        root.AddVisual(&page, true, None::<&IDCompositionVisual>)?;
    }
    let webview = webview::create(hwnd, &page).map_err(to_windows_error)?;
    unsafe { device.Commit()? };

    let (bridge, messages) = Bridge::new();
    let (tasks_tx, tasks) = mpsc::channel();
    let _ = DCOMP_TASK_TX.set(tasks_tx);
    QUEUES.set(Some(Queues { messages, webview: webview.clone(), tasks, device, root, page }));
    window::connect(Some(bridge.clone()));
    webview::load(&webview, ui, state, bridge).map_err(to_windows_error)?;
    crate::log!("[host] main window is live");

    let mut msg = MSG::default();
    unsafe {
        // 0 = WM_QUIT, -1 = error.
        while !matches!(GetMessageW(&mut msg, None, 0, 0).0, 0 | -1) {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    window::connect(None);
    QUEUES.set(None);
    webview::close(hwnd);
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    Ok(())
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

fn to_windows_error(e: webview2_com::Error) -> windows::core::Error {
    match e {
        webview2_com::Error::WindowsError(e) => e,
        other => windows::core::Error::new(windows::Win32::Foundation::E_FAIL, format!("{other}")),
    }
}
