//! GPU-rendered video composited as a DirectComposition visual in the *same*
//! visual tree as the WebView2 page (host.rs) — genuinely "in the DOM" the
//! way a canvas element is (clipped, z-ordered, positioned like any other
//! visual), unlike Option A's separate top-level overlay window
//! (mpv_gpu.rs/overlay.rs), and without the SW-render-to-canvas pipeline's
//! per-frame base64/JSON cost (mpv.rs) that scales badly with tile size.
//!
//! Why OpenGL: mpv's public render API (client/render.h) has two embedding
//! targets — MPV_RENDER_API_TYPE_SW (a plain CPU pixel buffer, what mpv.rs
//! uses) and MPV_RENDER_API_TYPE_OPENGL (hardware decode *and* render, into
//! a caller-supplied FBO/texture). There is no public D3D11 render-API
//! target: mpv's own D3D11 path (vo=gpu, what mpv_gpu.rs uses via wid=hwnd)
//! always owns and presents its own swap chain directly to a window it's
//! given — exactly the "needs its own window" constraint this module exists
//! to avoid.
//!
//! So: render via OpenGL into a texture, then hand that texture to D3D11
//! (and from there, DirectComposition) via WGL_NV_DX_interop2 — a
//! Windows-only WGL extension implemented by NVIDIA/AMD/Intel alike that
//! shares one GPU resource between an OpenGL context and a D3D device with
//! no copy. This is the same technique browsers use internally.
//!
//! Threading: DirectComposition tree mutations are marshaled to the host
//! window's own thread via host::submit_dcomp_task — see the comment there.
//! Everything else here (the GL context, mpv, the D3D11 interop texture,
//! the composition swap chain, Present()) lives on this module's own
//! dedicated worker thread per instance, same shape as mpv_gpu.rs.

use std::ffi::{c_void, CStr, CString};
use std::os::raw::{c_char, c_int};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use libloading::Library;
use windows::core::Interface;
use windows::Win32::Foundation::{HANDLE, HMODULE, HWND};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11Texture2D, D3D11_BIND_RENDER_TARGET,
    D3D11_BIND_SHADER_RESOURCE, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
};
use windows::Win32::Graphics::DirectComposition::IDCompositionVisual;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGIDevice, IDXGIFactory2, IDXGISwapChain1, DXGI_SCALING_STRETCH,
    DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT,
};
use windows::Win32::Graphics::Gdi::{GetDC, ReleaseDC};
use windows::Win32::Graphics::OpenGL::{
    wglCreateContext, wglDeleteContext, wglGetProcAddress, wglMakeCurrent, ChoosePixelFormat,
    SetPixelFormat, HGLRC, PFD_DOUBLEBUFFER, PFD_DRAW_TO_WINDOW, PFD_SUPPORT_OPENGL,
    PFD_TYPE_RGBA, PIXELFORMATDESCRIPTOR,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassExW, CS_HREDRAW, CS_VREDRAW,
    WNDCLASSEXW, WS_OVERLAPPEDWINDOW,
};

use crate::bridge::Bridge;
use crate::host;
use crate::mpv::MpvEventMsg;

// ─── mpv OpenGL render API (client/render.h) — stable ABI, mirrors the
// MPV_RENDER_PARAM_SW_* constants already hand-declared in mpv.rs ───────────

const MPV_RENDER_PARAM_INVALID: c_int = 0;
const MPV_RENDER_PARAM_API_TYPE: c_int = 1;
const MPV_RENDER_PARAM_OPENGL_INIT_PARAMS: c_int = 2;
const MPV_RENDER_PARAM_OPENGL_FBO: c_int = 3;
const MPV_RENDER_UPDATE_FRAME: u64 = 1;

const MPV_EVENT_NONE: c_int = 0;
const MPV_EVENT_END_FILE: c_int = 7;
const MPV_EVENT_FILE_LOADED: c_int = 8;
const MPV_END_FILE_REASON_ERROR: c_int = 4;

#[repr(C)]
struct MpvEvent {
    event_id: c_int,
    error: c_int,
    reply_userdata: u64,
    data: *mut c_void,
}

#[repr(C)]
struct MpvEventEndFile {
    reason: c_int,
}

#[repr(C)]
struct MpvRenderParam {
    param_type: c_int,
    _pad: c_int,
    data: *mut c_void,
}

#[repr(C)]
struct MpvOpenGlInitParams {
    get_proc_address: extern "C" fn(ctx: *mut c_void, name: *const c_char) -> *mut c_void,
    get_proc_address_ctx: *mut c_void,
}

#[repr(C)]
struct MpvOpenGlFbo {
    fbo: c_int,
    w: c_int,
    h: c_int,
    internal_format: c_int,
}

type MpvCreate = unsafe extern "C" fn() -> *mut c_void;
type MpvInitialize = unsafe extern "C" fn(*mut c_void) -> c_int;
type MpvTerminateDestroy = unsafe extern "C" fn(*mut c_void);
type MpvSetOptionString = unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> c_int;
type MpvSetPropertyString = unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> c_int;
type MpvWaitEvent = unsafe extern "C" fn(*mut c_void, f64) -> *mut MpvEvent;
type MpvCommandString = unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int;
type MpvRenderContextCreate = unsafe extern "C" fn(*mut *mut c_void, *mut c_void, *mut MpvRenderParam) -> c_int;
type MpvRenderContextRender = unsafe extern "C" fn(*mut c_void, *mut MpvRenderParam) -> c_int;
type MpvRenderContextUpdate = unsafe extern "C" fn(*mut c_void) -> u64;
type MpvRenderContextReportSwap = unsafe extern "C" fn(*mut c_void);
type MpvRenderContextFree = unsafe extern "C" fn(*mut c_void);

struct LibMpvGl {
    _lib: Library,
    create: MpvCreate,
    initialize: MpvInitialize,
    terminate_destroy: MpvTerminateDestroy,
    set_option_string: MpvSetOptionString,
    set_property_string: MpvSetPropertyString,
    wait_event: MpvWaitEvent,
    command_string: MpvCommandString,
    render_context_create: MpvRenderContextCreate,
    render_context_render: MpvRenderContextRender,
    render_context_update: MpvRenderContextUpdate,
    render_context_report_swap: MpvRenderContextReportSwap,
    render_context_free: MpvRenderContextFree,
}
unsafe impl Send for LibMpvGl {}
unsafe impl Sync for LibMpvGl {}

static LIBMPV_GL: OnceLock<Arc<LibMpvGl>> = OnceLock::new();

fn get_libmpv(dll_path: &PathBuf) -> Result<Arc<LibMpvGl>, String> {
    if let Some(lib) = LIBMPV_GL.get() {
        return Ok(lib.clone());
    }
    let lib = unsafe { Library::new(dll_path) }
        .map_err(|e| format!("failed to load libmpv-2.dll at {dll_path:?}: {e}"))?;
    macro_rules! sym {
        ($name:literal) => {
            unsafe {
                *lib.get::<_>($name)
                    .map_err(|e| format!("missing symbol {}: {e}", String::from_utf8_lossy($name)))?
            }
        };
    }
    let api = Arc::new(LibMpvGl {
        create: sym!(b"mpv_create\0"),
        initialize: sym!(b"mpv_initialize\0"),
        terminate_destroy: sym!(b"mpv_terminate_destroy\0"),
        set_option_string: sym!(b"mpv_set_option_string\0"),
        set_property_string: sym!(b"mpv_set_property_string\0"),
        wait_event: sym!(b"mpv_wait_event\0"),
        command_string: sym!(b"mpv_command_string\0"),
        render_context_create: sym!(b"mpv_render_context_create\0"),
        render_context_render: sym!(b"mpv_render_context_render\0"),
        render_context_update: sym!(b"mpv_render_context_update\0"),
        render_context_report_swap: sym!(b"mpv_render_context_report_swap\0"),
        render_context_free: sym!(b"mpv_render_context_free\0"),
        _lib: lib,
    });
    let _ = LIBMPV_GL.set(api.clone());
    Ok(api)
}

fn cstr(s: &str) -> CString {
    CString::new(s).unwrap_or_default()
}

// ─── WGL context + GL/NV_DX_interop2 function loading ──────────────────────
// opengl32.dll only implements GL 1.1 natively on Windows; anything newer
// (our FBO functions) and all vendor extensions (NV_DX_interop2) must be
// resolved dynamically via wglGetProcAddress, which itself only works for
// >1.1 functions and requires a current GL context — hence the dummy window
// + context below purely to have somewhere valid to call it from.

type GlGenFramebuffers = unsafe extern "system" fn(i32, *mut u32);
type GlDeleteFramebuffers = unsafe extern "system" fn(i32, *const u32);
type GlBindFramebuffer = unsafe extern "system" fn(u32, u32);
type GlFramebufferTexture2D = unsafe extern "system" fn(u32, u32, u32, u32, i32);
type GlCheckFramebufferStatus = unsafe extern "system" fn(u32) -> u32;

type WglDXOpenDeviceNV = unsafe extern "system" fn(*mut c_void) -> HANDLE;
type WglDXCloseDeviceNV = unsafe extern "system" fn(HANDLE) -> i32;
type WglDXRegisterObjectNV = unsafe extern "system" fn(HANDLE, *mut c_void, u32, u32, u32) -> HANDLE;
type WglDXUnregisterObjectNV = unsafe extern "system" fn(HANDLE, HANDLE) -> i32;
type WglDXLockObjectsNV = unsafe extern "system" fn(HANDLE, i32, *const HANDLE) -> i32;
type WglDXUnlockObjectsNV = unsafe extern "system" fn(HANDLE, i32, *const HANDLE) -> i32;

const GL_FRAMEBUFFER: u32 = 0x8D40;
const GL_COLOR_ATTACHMENT0: u32 = 0x8CE0;
const GL_TEXTURE_2D: u32 = 0x0DE1;
const GL_FRAMEBUFFER_COMPLETE: u32 = 0x8CD5;
const WGL_ACCESS_WRITE_DISCARD_NV: u32 = 0x0002;

type GlClearColor = unsafe extern "system" fn(f32, f32, f32, f32);
type GlClear = unsafe extern "system" fn(u32);
type GlViewport = unsafe extern "system" fn(i32, i32, i32, i32);
const GL_COLOR_BUFFER_BIT: u32 = 0x4000;

struct GlFns {
    gen_framebuffers: GlGenFramebuffers,
    delete_framebuffers: GlDeleteFramebuffers,
    bind_framebuffer: GlBindFramebuffer,
    framebuffer_texture_2d: GlFramebufferTexture2D,
    check_framebuffer_status: GlCheckFramebufferStatus,
    dx_open_device: WglDXOpenDeviceNV,
    dx_close_device: WglDXCloseDeviceNV,
    dx_register_object: WglDXRegisterObjectNV,
    dx_unregister_object: WglDXUnregisterObjectNV,
    dx_lock_objects: WglDXLockObjectsNV,
    dx_unlock_objects: WglDXUnlockObjectsNV,
    // TEMP diagnostic-only (solid-color composition proof) — clear_color/
    // clear/viewport are ordinary core GL 1.0 functions.
    clear_color: GlClearColor,
    clear: GlClear,
    viewport: GlViewport,
}

/// Resolves one GL/WGL function by name: extensions and >1.1 core functions
/// via wglGetProcAddress (only valid with a current context, which this is
/// always called with one), falling back to GetProcAddress on opengl32.dll
/// itself for the handful of pre-1.2 core functions wglGetProcAddress is not
/// contractually required to return on Windows.
unsafe fn gl_proc(opengl32: HMODULE, name: &str) -> *mut c_void {
    let cname = cstr(name);
    unsafe {
        let p = wglGetProcAddress(windows::core::PCSTR(cname.as_ptr() as *const u8));
        if let Some(p) = p {
            return p as *mut c_void;
        }
        GetProcAddress(opengl32, windows::core::PCSTR(cname.as_ptr() as *const u8))
            .map(|p| p as *mut c_void)
            .unwrap_or(std::ptr::null_mut())
    }
}

const GL_CLASS_NAME: &str = "StreamMultiviewGlDummyWindow";

fn gl_class_name_wide() -> Vec<u16> {
    GL_CLASS_NAME.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe extern "system" fn gl_dummy_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// A hidden, never-shown window whose only purpose is to own an HDC we can
/// create a throwaway WGL context on — mpv never draws to this window; the
/// actual video ends up in a DirectComposition-owned swap chain instead.
struct GlContext {
    hwnd: HWND,
    hdc: windows::Win32::Graphics::Gdi::HDC,
    hglrc: HGLRC,
    opengl32: HMODULE,
    fns: GlFns,
}

impl GlContext {
    fn new() -> Result<Self, String> {
        unsafe {
            let hinstance = GetModuleHandleW(windows::core::PCWSTR::null())
                .map_err(|e| format!("GetModuleHandleW failed: {e}"))?;
            let class_name = gl_class_name_wide();
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(gl_dummy_wnd_proc),
                hInstance: hinstance.into(),
                lpszClassName: windows::core::PCWSTR(class_name.as_ptr()),
                ..Default::default()
            };
            RegisterClassExW(&wc);

            let hwnd = CreateWindowExW(
                Default::default(),
                windows::core::PCWSTR(class_name.as_ptr()),
                windows::core::PCWSTR::null(),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(hinstance.into()),
                None,
            )
            .map_err(|e| format!("CreateWindowExW (gl dummy) failed: {e}"))?;

            let hdc = GetDC(Some(hwnd));
            let pfd = PIXELFORMATDESCRIPTOR {
                nSize: std::mem::size_of::<PIXELFORMATDESCRIPTOR>() as u16,
                nVersion: 1,
                dwFlags: PFD_DRAW_TO_WINDOW | PFD_SUPPORT_OPENGL | PFD_DOUBLEBUFFER,
                iPixelType: PFD_TYPE_RGBA,
                cColorBits: 32,
                cDepthBits: 24,
                cStencilBits: 8,
                iLayerType: 0,
                ..Default::default()
            };
            let format = ChoosePixelFormat(hdc, &pfd);
            if format == 0 {
                return Err("ChoosePixelFormat failed".into());
            }
            SetPixelFormat(hdc, format, &pfd).map_err(|e| format!("SetPixelFormat failed: {e}"))?;

            let hglrc = wglCreateContext(hdc).map_err(|e| format!("wglCreateContext failed: {e}"))?;
            wglMakeCurrent(hdc, hglrc).map_err(|e| format!("wglMakeCurrent failed: {e}"))?;

            let opengl32 = LoadLibraryW(windows::core::w!("opengl32.dll"))
                .map_err(|e| format!("LoadLibraryW(opengl32.dll) failed: {e}"))?;

            macro_rules! load {
                ($name:literal, $ty:ty) => {{
                    let p = gl_proc(opengl32, $name);
                    if p.is_null() {
                        return Err(format!("could not resolve {}", $name));
                    }
                    std::mem::transmute::<*mut c_void, $ty>(p)
                }};
            }

            let fns = GlFns {
                gen_framebuffers: load!("glGenFramebuffers", GlGenFramebuffers),
                delete_framebuffers: load!("glDeleteFramebuffers", GlDeleteFramebuffers),
                bind_framebuffer: load!("glBindFramebuffer", GlBindFramebuffer),
                framebuffer_texture_2d: load!("glFramebufferTexture2D", GlFramebufferTexture2D),
                check_framebuffer_status: load!("glCheckFramebufferStatus", GlCheckFramebufferStatus),
                dx_open_device: load!("wglDXOpenDeviceNV", WglDXOpenDeviceNV),
                dx_close_device: load!("wglDXCloseDeviceNV", WglDXCloseDeviceNV),
                dx_register_object: load!("wglDXRegisterObjectNV", WglDXRegisterObjectNV),
                dx_unregister_object: load!("wglDXUnregisterObjectNV", WglDXUnregisterObjectNV),
                dx_lock_objects: load!("wglDXLockObjectsNV", WglDXLockObjectsNV),
                dx_unlock_objects: load!("wglDXUnlockObjectsNV", WglDXUnlockObjectsNV),
                clear_color: load!("glClearColor", GlClearColor),
                clear: load!("glClear", GlClear),
                viewport: load!("glViewport", GlViewport),
            };

            Ok(Self { hwnd, hdc, hglrc, opengl32, fns })
        }
    }
}

impl Drop for GlContext {
    fn drop(&mut self) {
        unsafe {
            let _ = wglMakeCurrent(self.hdc, HGLRC::default());
            let _ = wglDeleteContext(self.hglrc);
            ReleaseDC(Some(self.hwnd), self.hdc);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

extern "C" fn mpv_get_proc_address(ctx: *mut c_void, name: *const c_char) -> *mut c_void {
    let opengl32 = HMODULE(ctx);
    let name = unsafe { CStr::from_ptr(name) }.to_string_lossy();
    unsafe { gl_proc(opengl32, &name) }
}

// ─── Public instance ─────────────────────────────────────────────────────

#[derive(Clone, Copy)]
struct RawHandle(*mut c_void);
unsafe impl Send for RawHandle {}
unsafe impl Sync for RawHandle {}

pub struct GpuVideoInstance {
    handle: Arc<Mutex<RawHandle>>,
    running: Arc<AtomicBool>,
    dll_path: PathBuf,
}

impl GpuVideoInstance {
    /// Spawns the whole pipeline (GL context, mpv OpenGL render context, the
    /// D3D11 interop texture, and a DirectComposition-backed swap chain) on
    /// its own worker thread, and submits a task to attach the resulting
    /// visual into the host window's tree at (x, y, w, h) — physical pixels,
    /// same convention as set_gpu_bounds in commands.rs/mpv_gpu.rs.
    pub fn spawn(dll_path: PathBuf, bridge: Bridge, events_channel: u32, x: i32, y: i32, w: i32, h: i32) -> Result<Self, String> {
        let handle = Arc::new(Mutex::new(RawHandle(std::ptr::null_mut())));
        let running = Arc::new(AtomicBool::new(true));
        let (init_tx, init_rx) = std::sync::mpsc::channel::<Result<(), String>>();

        let handle_for_thread = handle.clone();
        let running_for_thread = running.clone();
        let dll_path_for_thread = dll_path.clone();

        thread::spawn(move || {
            if let Err(e) = run_worker(
                dll_path_for_thread,
                bridge,
                events_channel,
                x,
                y,
                w,
                h,
                &handle_for_thread,
                &running_for_thread,
                &init_tx,
            ) {
                let _ = init_tx.send(Err(e));
            }
        });

        init_rx
            .recv()
            .map_err(|e| format!("gpu_video worker thread died before init: {e}"))??;

        Ok(Self { handle, running, dll_path })
    }

    fn with_handle<R>(&self, f: impl FnOnce(*mut c_void) -> R) -> Option<R> {
        let h = self.handle.lock().unwrap().0;
        if h.is_null() { None } else { Some(f(h)) }
    }

    pub fn load_url(&self, url: &str) -> Result<(), String> {
        let api = get_libmpv(&self.dll_path)?;
        let escaped = url.replace('"', "\\\"");
        let cmd = format!("loadfile \"{escaped}\"");
        self.with_handle(|h| unsafe { (api.command_string)(h, cstr(&cmd).as_ptr()) });
        Ok(())
    }

    pub fn set_property_string(&self, name: &str, value: &str) {
        if let Ok(api) = get_libmpv(&self.dll_path) {
            self.with_handle(|h| unsafe {
                (api.set_property_string)(h, cstr(name).as_ptr(), cstr(value).as_ptr())
            });
        }
    }

    /// Position/size in physical pixels — resizing isn't implemented yet
    /// (see the module-level plan on the branch this landed on: a resize
    /// needs to tear down and recreate the swap chain/interop registration,
    /// deferred until the core mechanism here is proven out), only moving.
    pub fn set_bounds(&self, x: i32, y: i32) {
        host::submit_dcomp_task(move |_device, _root, _webview_visual| {
            // Filled in once the visual is registered — see VISUALS below.
            reposition_visual(x, y);
        });
    }

    pub fn quit(&self) {
        self.running.store(false, Ordering::Relaxed);
    }
}

impl Drop for GpuVideoInstance {
    fn drop(&mut self) {
        self.quit();
    }
}

// Visuals are created on the host thread (via submit_dcomp_task) but need to
// be reachable later from set_bounds/removal calls coming from other
// threads — kept in a small host-thread-only registry rather than passed
// back across threads, sidestepping any question about whether
// IDCompositionVisual is safe to move between threads at all.
thread_local! {
    static VISUALS: std::cell::RefCell<std::collections::HashMap<usize, IDCompositionVisual>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

fn reposition_visual(_x: i32, _y: i32) {
    // TODO: wire to a real per-instance key once integrated with real tiles;
    // the standalone proof (milestone 1) only ever has one instance, created
    // with its final position already, so this is unused for now.
}

#[allow(clippy::too_many_arguments)]
fn run_worker(
    dll_path: PathBuf,
    bridge: Bridge,
    events_channel: u32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    handle_out: &Arc<Mutex<RawHandle>>,
    running: &Arc<AtomicBool>,
    init_tx: &std::sync::mpsc::Sender<Result<(), String>>,
) -> Result<(), String> {
    let gl = GlContext::new()?;

    // Our own D3D11 device (separate from host.rs's — DirectComposition
    // surfaces/swap chains just need *a* BGRA-capable D3D11 device, it
    // doesn't have to be the same one the webview's composition target
    // uses) — this one's only job is owning the interop texture and the
    // composition swap chain this worker presents into.
    let mut d3d_device_opt = None;
    unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut d3d_device_opt),
            None,
            None,
        )
        .map_err(|e| format!("D3D11CreateDevice failed: {e}"))?;
    }
    let d3d_device: ID3D11Device = d3d_device_opt.unwrap();
    let dxgi_device: IDXGIDevice = d3d_device.cast().map_err(|e| format!("cast to IDXGIDevice failed: {e}"))?;
    let dxgi_adapter = unsafe { dxgi_device.GetAdapter() }.map_err(|e| format!("GetAdapter failed: {e}"))?;
    let dxgi_factory: IDXGIFactory2 = unsafe { dxgi_adapter.GetParent() }.map_err(|e| format!("GetParent(factory) failed: {e}"))?;

    let swap_chain: IDXGISwapChain1 = unsafe {
        dxgi_factory.CreateSwapChainForComposition(
            &d3d_device,
            &DXGI_SWAP_CHAIN_DESC1 {
                Width: w.max(1) as u32,
                Height: h.max(1) as u32,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                Stereo: false.into(),
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                Flags: 0,
            },
            None::<&windows::Win32::Graphics::Dxgi::IDXGIOutput>,
        )
    }
    .map_err(|e| format!("CreateSwapChainForComposition failed: {e}"))?;

    // A persistent texture we register once with NV_DX_interop2 and render
    // into every frame, copied into the swap chain's current back buffer
    // right before Present — simpler and more robust than re-registering
    // interop objects against a rotating swap chain back buffer each frame.
    let interop_texture: ID3D11Texture2D = unsafe {
        let mut tex = None;
        d3d_device
            .CreateTexture2D(
                &D3D11_TEXTURE2D_DESC {
                    Width: w.max(1) as u32,
                    Height: h.max(1) as u32,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
                    CPUAccessFlags: 0,
                    MiscFlags: 0,
                },
                None,
                Some(&mut tex),
            )
            .map_err(|e| format!("CreateTexture2D (interop) failed: {e}"))?;
        tex.unwrap()
    };

    let dx_device_handle = unsafe { (gl.fns.dx_open_device)(d3d_device.as_raw()) };
    if dx_device_handle.is_invalid() {
        return Err("wglDXOpenDeviceNV failed".into());
    }

    let mut gl_texture: u32 = 0;
    unsafe {
        // glGenTextures is core GL 1.1 — safe via GetProcAddress-backed
        // resolution done once at GlContext::new() time would be cleaner,
        // but it's simple enough to resolve inline via the same helper.
        let gen_textures: unsafe extern "system" fn(i32, *mut u32) =
            std::mem::transmute(gl_proc(gl.opengl32, "glGenTextures"));
        gen_textures(1, &mut gl_texture);
    }
    let interop_obj = unsafe {
        (gl.fns.dx_register_object)(
            dx_device_handle,
            interop_texture.as_raw(),
            gl_texture,
            GL_TEXTURE_2D,
            WGL_ACCESS_WRITE_DISCARD_NV,
        )
    };
    if interop_obj.is_invalid() {
        return Err("wglDXRegisterObjectNV failed".into());
    }

    // NV_DX_interop2: the registered object isn't valid for GL use — as a
    // texture attachment or anything else — until it's locked. Checking FBO
    // completeness (or attaching it at all, strictly) before the first lock
    // reports GL_FRAMEBUFFER_UNSUPPORTED on at least this driver, since the
    // texture isn't "acquired" for GL yet. Lock briefly just to validate
    // setup, then unlock — the render loop below does its own lock/unlock
    // per frame around the actual rendering.
    let mut fbo: u32 = 0;
    unsafe {
        (gl.fns.gen_framebuffers)(1, &mut fbo);
        (gl.fns.bind_framebuffer)(GL_FRAMEBUFFER, fbo);

        let locked = (gl.fns.dx_lock_objects)(dx_device_handle, 1, &interop_obj);
        // Attach only while locked too — see the comment above.
        (gl.fns.framebuffer_texture_2d)(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, gl_texture, 0);
        let status = (gl.fns.check_framebuffer_status)(GL_FRAMEBUFFER);
        if locked != 0 {
            let _ = (gl.fns.dx_unlock_objects)(dx_device_handle, 1, &interop_obj);
        }
        if status != GL_FRAMEBUFFER_COMPLETE {
            return Err(format!("incomplete framebuffer: 0x{status:x}"));
        }
    }

    // Attach the swap chain to a new DirectComposition visual, inserted
    // into the real visual tree, at the requested offset — see the
    // module-level comment on why this has to be marshaled to host.rs's
    // thread rather than done here directly.
    let swap_chain_for_task = swap_chain.clone();
    host::submit_dcomp_task(move |device, root, webview_visual| {
        // insertAbove=true with referenceVisual=None was empirically found
        // NOT to reliably place a visual at the top of z-order in this
        // binding (see host.rs's DCompTask doc comment) — explicitly
        // referencing webview_visual is what actually works.
        match unsafe { device.CreateVisual() } {
            Ok(visual) => unsafe {
                let _ = visual.SetOffsetX2(x as f32);
                let _ = visual.SetOffsetY2(y as f32);
                let _ = visual.SetContent(&swap_chain_for_task);
                let _ = root.AddVisual(&visual, true, webview_visual);
                let _ = device.Commit();
                VISUALS.with(|v| v.borrow_mut().insert(0, visual));
            },
            Err(e) => eprintln!("[gpu_video] CreateVisual failed: {e}"),
        }
    });

    // ─── mpv setup (OpenGL render API) ──────────────────────────────────
    let api = get_libmpv(&dll_path)?;
    let mpv = unsafe { (api.create)() };
    if mpv.is_null() {
        return Err("mpv_create failed".into());
    }

    let opts: &[(&str, &str)] = &[
        ("keep-open", "yes"),
        ("idle", "yes"),
        ("config", "no"),
        ("terminal", "no"),
        ("osc", "no"),
        ("osd-level", "0"),
        ("input-default-bindings", "no"),
        ("input-vo-keyboard", "no"),
        ("hwdec", "auto"),
        ("vo", "libmpv"),
        ("framedrop", "vo"),
        ("cache", "yes"),
        ("demuxer-max-bytes", "128MiB"),
        ("demuxer-max-back-bytes", "64MiB"),
        ("cache-pause", "no"),
    ];
    for (k, v) in opts {
        unsafe { (api.set_option_string)(mpv, cstr(k).as_ptr(), cstr(v).as_ptr()) };
    }
    let init_err = unsafe { (api.initialize)(mpv) };
    if init_err != 0 {
        return Err(format!("mpv_initialize failed: {init_err}"));
    }

    let mut gl_init_params = MpvOpenGlInitParams {
        get_proc_address: mpv_get_proc_address,
        get_proc_address_ctx: gl.opengl32.0,
    };
    let api_type = cstr("opengl");
    let mut init_render_params = [
        MpvRenderParam { param_type: MPV_RENDER_PARAM_API_TYPE, _pad: 0, data: api_type.as_ptr() as *mut c_void },
        MpvRenderParam {
            param_type: MPV_RENDER_PARAM_OPENGL_INIT_PARAMS,
            _pad: 0,
            data: &mut gl_init_params as *mut MpvOpenGlInitParams as *mut c_void,
        },
        MpvRenderParam { param_type: MPV_RENDER_PARAM_INVALID, _pad: 0, data: std::ptr::null_mut() },
    ];
    let mut render_ctx: *mut c_void = std::ptr::null_mut();
    let rc_err = unsafe { (api.render_context_create)(&mut render_ctx, mpv, init_render_params.as_mut_ptr()) };
    if rc_err != 0 {
        unsafe { (api.terminate_destroy)(mpv) };
        return Err(format!("mpv_render_context_create failed: {rc_err}"));
    }

    *handle_out.lock().unwrap() = RawHandle(mpv);
    let _ = init_tx.send(Ok(()));
    eprintln!("[gpu_video] worker live: {w}x{h} at ({x},{y})");

    let mut file_opened = false;
    while running.load(Ordering::Relaxed) {
        for _ in 0..64 {
            let ev_ptr = unsafe { (api.wait_event)(mpv, 0.0) };
            if ev_ptr.is_null() {
                break;
            }
            let ev = unsafe { &*ev_ptr };
            if ev.event_id == MPV_EVENT_NONE {
                break;
            }
            match ev.event_id {
                MPV_EVENT_FILE_LOADED => {
                    file_opened = true;
                    bridge.send_event(events_channel, serde_json::to_value(MpvEventMsg::FileLoaded).unwrap());
                }
                MPV_EVENT_END_FILE => {
                    let reason = if ev.data.is_null() {
                        None
                    } else {
                        Some(unsafe { (*(ev.data as *const MpvEventEndFile)).reason })
                    };
                    if reason == Some(MPV_END_FILE_REASON_ERROR) {
                        bridge.send_event(events_channel, serde_json::to_value(MpvEventMsg::FileEnded).unwrap());
                    }
                }
                _ => {}
            }
        }

        if file_opened {
            let flags = unsafe { (api.render_context_update)(render_ctx) };
            if flags & MPV_RENDER_UPDATE_FRAME != 0 {
                unsafe {
                    let _ = (gl.fns.dx_lock_objects)(dx_device_handle, 1, &interop_obj);
                    let mut fbo_param = MpvOpenGlFbo { fbo: fbo as c_int, w, h, internal_format: 0 };
                    let mut render_params = [
                        MpvRenderParam {
                            param_type: MPV_RENDER_PARAM_OPENGL_FBO,
                            _pad: 0,
                            data: &mut fbo_param as *mut MpvOpenGlFbo as *mut c_void,
                        },
                        MpvRenderParam { param_type: MPV_RENDER_PARAM_INVALID, _pad: 0, data: std::ptr::null_mut() },
                    ];
                    (api.render_context_render)(render_ctx, render_params.as_mut_ptr());
                    (api.render_context_report_swap)(render_ctx);
                    let _ = (gl.fns.dx_unlock_objects)(dx_device_handle, 1, &interop_obj);

                    if let Ok(back_buffer) = swap_chain.GetBuffer::<ID3D11Texture2D>(0) {
                        if let Some(context) = d3d_device.GetImmediateContext().ok() {
                            context.CopyResource(&back_buffer, &interop_texture);
                        }
                    }
                    let _ = swap_chain.Present(1, windows::Win32::Graphics::Dxgi::DXGI_PRESENT(0));
                }
            }
        }

        thread::sleep(Duration::from_millis(8));
    }

    unsafe {
        (api.render_context_free)(render_ctx);
        (api.terminate_destroy)(mpv);
        let _ = (gl.fns.dx_unregister_object)(dx_device_handle, interop_obj);
        let _ = (gl.fns.dx_close_device)(dx_device_handle);
        (gl.fns.delete_framebuffers)(1, &fbo);
    }
    host::submit_dcomp_task(|_device, root, _webview_visual| {
        if let Some(visual) = VISUALS.with(|v| v.borrow_mut().remove(&0)) {
            unsafe {
                let _ = root.RemoveVisual(&visual);
            }
        }
    });
    Ok(())
}
