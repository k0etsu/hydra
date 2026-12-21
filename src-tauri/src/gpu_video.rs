//! GPU-rendered video composited as a DirectComposition visual in the *same*
//! visual tree as the WebView2 page (host.rs) — genuinely "in the DOM" the
//! way a canvas element is (clipped, z-ordered, positioned like any other
//! visual), unlike the abandoned "Option A" (a separate top-level overlay
//! window per tile), and without the SW-render-to-canvas pipeline's
//! per-frame base64/JSON cost (mpv.rs) that scales badly with tile size.
//!
//! Why OpenGL: mpv's public render API (client/render.h) has two embedding
//! targets — MPV_RENDER_API_TYPE_SW (a plain CPU pixel buffer, what mpv.rs
//! uses) and MPV_RENDER_API_TYPE_OPENGL (hardware decode *and* render, into
//! a caller-supplied FBO/texture). There is no public D3D11 render-API
//! target: mpv's own D3D11 path (vo=gpu with wid=hwnd, what Option A used)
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
//! dedicated worker thread per instance.

use std::ffi::{c_void, CStr, CString};
use std::os::raw::{c_char, c_int};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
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
    IDXGIAdapter, IDXGIAdapter3, IDXGIDevice, IDXGIFactory2, IDXGISwapChain1,
    DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_PRESENT, DXGI_QUERY_VIDEO_MEMORY_INFO, DXGI_SCALING_STRETCH,
    DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG, DXGI_SWAP_EFFECT_FLIP_DISCARD,
    DXGI_USAGE_RENDER_TARGET_OUTPUT,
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
use crate::mpv::{
    buffer_options, hwdec_option, property_string, ytdl_metadata, ytdl_qualities, MpvEventMsg, MpvFree, MpvGetPropertyString, MpvObserveProperty,
    LoadErrors, MpvRequestLogMessages, PositionThrottle, MPV_EVENT_LOG_MESSAGE,
};

// ─── Choosing a decoder ─────────────────────────────────────────────────────
// nvdec hands frames straight to OpenGL, so it costs next to no CPU. But mpv
// loads CUDA for it once per player, some 330 MB of video memory each time: a
// tile takes about 580 MB, against 200 MB with d3d11va-copy. That one runs on
// any GPU, but copies every frame through regular memory (with nine 1080p60
// tiles, 6 CPU cores instead of 1). So nvdec gets used while it fits.
// mpv's direct d3d11va and dxva2 modes don't work with this OpenGL context.

const NVDEC_TILE_MB: u64 = 600;
/// Left alone for the other tiles, the page and other programs.
const SPARE_MB: u64 = 1500;

/// Tiles using nvdec right now.
static NVDEC_TILES: AtomicUsize = AtomicUsize::new(0);

/// A tile's claim to nvdec, given back when dropped.
struct NvdecSlot;

impl NvdecSlot {
    fn take(adapter: &IDXGIAdapter) -> Option<Self> {
        const NVIDIA: u32 = 0x10DE;
        if unsafe { adapter.GetDesc() }.ok()?.VendorId != NVIDIA {
            return None;
        }
        // What Windows would currently let this program use in total.
        let budget = match std::env::var("HYDRA_VRAM_MB").ok().and_then(|v| v.parse().ok()) {
            Some(mb) => mb,
            None => {
                let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
                let adapter = adapter.cast::<IDXGIAdapter3>().ok()?;
                unsafe { adapter.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info) }.ok()?;
                info.Budget / (1024 * 1024)
            }
        };
        NVDEC_TILES
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| nvdec_fits(budget, n as u64).then_some(n + 1))
            .ok()
            .map(|_| NvdecSlot)
    }
}

impl Drop for NvdecSlot {
    fn drop(&mut self) {
        NVDEC_TILES.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Whether one more tile can use nvdec next to `tiles` that already do.
fn nvdec_fits(budget_mb: u64, tiles: u64) -> bool {
    (tiles + 1) * NVDEC_TILE_MB + SPARE_MB <= budget_mb
}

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
const MPV_EVENT_PROPERTY_CHANGE: c_int = 22;
const MPV_END_FILE_REASON_ERROR: c_int = 4;
const MPV_FORMAT_STRING: c_int = 1;
const MPV_FORMAT_FLAG: c_int = 3;
const MPV_FORMAT_DOUBLE: c_int = 5;

#[repr(C)]
struct MpvEvent {
    event_id: c_int,
    error: c_int,
    reply_userdata: u64,
    data: *mut c_void,
}

#[repr(C)]
struct MpvEventProperty {
    name: *const c_char,
    format: c_int,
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
    request_log_messages: MpvRequestLogMessages,
    command_string: MpvCommandString,
    get_property_string: MpvGetPropertyString,
    observe_property: MpvObserveProperty,
    free: MpvFree,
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
        request_log_messages: sym!(b"mpv_request_log_messages\0"),
        command_string: sym!(b"mpv_command_string\0"),
        get_property_string: sym!(b"mpv_get_property_string\0"),
        observe_property: sym!(b"mpv_observe_property\0"),
        free: sym!(b"mpv_free\0"),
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

type GlGenTextures = unsafe extern "system" fn(i32, *mut u32);
type GlDeleteTextures = unsafe extern "system" fn(i32, *const u32);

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
    gen_textures: GlGenTextures,
    delete_textures: GlDeleteTextures,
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

const GL_CLASS_NAME: &str = "HydraGlDummyWindow";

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
                gen_textures: load!("glGenTextures", GlGenTextures),
                delete_textures: load!("glDeleteTextures", GlDeleteTextures),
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

static NEXT_VISUAL_KEY: AtomicUsize = AtomicUsize::new(1);

pub struct GpuVideoInstance {
    handle: Arc<Mutex<RawHandle>>,
    running: Arc<AtomicBool>,
    // Latest requested swap chain size, picked up (and cleared) by the
    // worker on its next loop iteration — so a drag-resize firing many
    // set_bounds calls only ever costs one buffer resize per worker frame.
    pending_size: Arc<Mutex<Option<(i32, i32)>>>,
    visual_key: usize,
    dll_path: PathBuf,
}

impl GpuVideoInstance {
    /// Spawns the whole pipeline (GL context, mpv OpenGL render context, the
    /// D3D11 interop texture, and a DirectComposition-backed swap chain) on
    /// its own worker thread, and submits a task to attach the resulting
    /// visual into the host window's tree. Starts at 1x1 with nothing
    /// presented (invisible) until the first set_bounds call.
    pub fn spawn(dll_path: PathBuf, bridge: Bridge, events_channel: u32) -> Result<Self, String> {
        let handle = Arc::new(Mutex::new(RawHandle(std::ptr::null_mut())));
        let running = Arc::new(AtomicBool::new(true));
        let pending_size = Arc::new(Mutex::new(None));
        let visual_key = NEXT_VISUAL_KEY.fetch_add(1, Ordering::Relaxed);
        let (init_tx, init_rx) = std::sync::mpsc::channel::<Result<(), String>>();

        let worker = Worker {
            dll_path: dll_path.clone(),
            bridge,
            events_channel,
            visual_key,
            handle: handle.clone(),
            running: running.clone(),
            pending_size: pending_size.clone(),
        };
        thread::spawn(move || {
            let _alive = crate::mpv::PlayerThread::start();
            if let Err(e) = worker.run(&init_tx) {
                crate::log!("[gpu_video] worker {} failed: {e}", worker.visual_key);
                let _ = init_tx.send(Err(e));
            }
        });

        init_rx
            .recv()
            .map_err(|e| format!("gpu_video worker thread died before init: {e}"))??;

        Ok(Self { handle, running, pending_size, visual_key, dll_path })
    }

    fn with_handle<R>(&self, f: impl FnOnce(*mut c_void) -> R) -> Option<R> {
        // The lock is held for the duration of f, and the worker nulls the
        // handle under this same lock before destroying mpv — so f never
        // runs against a destroyed handle.
        let guard = self.handle.lock().unwrap();
        if guard.0.is_null() { None } else { Some(f(guard.0)) }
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

    /// Like set_property_string, but says whether mpv accepted the value.
    pub fn try_set_property(&self, name: &str, value: &str) -> Result<(), String> {
        let api = get_libmpv(&self.dll_path)?;
        match self.with_handle(|h| unsafe { (api.set_property_string)(h, cstr(name).as_ptr(), cstr(value).as_ptr()) }) {
            Some(0) => Ok(()),
            Some(code) => Err(format!("mpv rejected {name}={value} (error {code})")),
            None => Err("player has shut down".into()),
        }
    }

    pub fn command_string(&self, cmd: &str) {
        if let Ok(api) = get_libmpv(&self.dll_path) {
            self.with_handle(|h| unsafe { (api.command_string)(h, cstr(cmd).as_ptr()) });
        }
    }

    /// Client-area physical pixels — the same space as the root visual,
    /// since the composition target covers exactly the main window's client
    /// area. The move is applied on the host thread right away; the resize
    /// is applied by the worker before its next frame.
    pub fn set_bounds(&self, x: i32, y: i32, w: i32, h: i32) {
        let key = self.visual_key;
        host::submit_dcomp_task(move |device, _root, _webview_visual| {
            VISUALS.with(|v| {
                if let Some(visual) = v.borrow().get(&key) {
                    unsafe {
                        let _ = visual.SetOffsetX2(x as f32);
                        let _ = visual.SetOffsetY2(y as f32);
                        let _ = device.Commit();
                    }
                }
            });
        });
        *self.pending_size.lock().unwrap() = Some((w.max(1), h.max(1)));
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
// be reachable later from set_bounds/teardown calls coming from other
// threads — kept in a host-thread-only registry keyed per instance rather
// than passed back across threads, sidestepping any question about whether
// IDCompositionVisual is safe to move between threads at all.
thread_local! {
    static VISUALS: std::cell::RefCell<std::collections::HashMap<usize, IDCompositionVisual>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

/// The D3D11 texture mpv renders into (via GL), registered with
/// NV_DX_interop2 and attached to the FBO. Recreated whenever the tile
/// resizes, since its size has to match the swap chain it's copied into.
struct InteropTarget {
    texture: ID3D11Texture2D,
    gl_texture: u32,
    object: HANDLE,
}

fn create_interop_target(
    gl: &GlContext,
    d3d_device: &ID3D11Device,
    dx_device: HANDLE,
    fbo: u32,
    w: i32,
    h: i32,
) -> Result<InteropTarget, String> {
    let texture: ID3D11Texture2D = unsafe {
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

    let mut gl_texture: u32 = 0;
    unsafe { (gl.fns.gen_textures)(1, &mut gl_texture) };
    let object = unsafe {
        (gl.fns.dx_register_object)(dx_device, texture.as_raw(), gl_texture, GL_TEXTURE_2D, WGL_ACCESS_WRITE_DISCARD_NV)
    };
    if object.is_invalid() {
        unsafe { (gl.fns.delete_textures)(1, &gl_texture) };
        return Err("wglDXRegisterObjectNV failed".into());
    }

    // NV_DX_interop2: the registered object isn't valid for GL use — as a
    // texture attachment or anything else — until it's locked. Checking FBO
    // completeness (or attaching it at all, strictly) before the first lock
    // reports GL_FRAMEBUFFER_UNSUPPORTED on at least this driver, since the
    // texture isn't "acquired" for GL yet. Lock briefly just to attach and
    // validate, then unlock — the render loop does its own lock/unlock per
    // frame around the actual rendering.
    unsafe {
        (gl.fns.bind_framebuffer)(GL_FRAMEBUFFER, fbo);
        let locked = (gl.fns.dx_lock_objects)(dx_device, 1, &object);
        (gl.fns.framebuffer_texture_2d)(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, gl_texture, 0);
        let status = (gl.fns.check_framebuffer_status)(GL_FRAMEBUFFER);
        if locked != 0 {
            let _ = (gl.fns.dx_unlock_objects)(dx_device, 1, &object);
        }
        if status != GL_FRAMEBUFFER_COMPLETE {
            let _ = (gl.fns.dx_unregister_object)(dx_device, object);
            (gl.fns.delete_textures)(1, &gl_texture);
            return Err(format!("incomplete framebuffer: 0x{status:x}"));
        }
    }

    Ok(InteropTarget { texture, gl_texture, object })
}

fn destroy_interop_target(gl: &GlContext, dx_device: HANDLE, target: InteropTarget) {
    unsafe {
        let _ = (gl.fns.dx_unregister_object)(dx_device, target.object);
        (gl.fns.delete_textures)(1, &target.gl_texture);
    }
}

struct Worker {
    dll_path: PathBuf,
    bridge: Bridge,
    events_channel: u32,
    visual_key: usize,
    handle: Arc<Mutex<RawHandle>>,
    running: Arc<AtomicBool>,
    pending_size: Arc<Mutex<Option<(i32, i32)>>>,
}

impl Worker {
    fn run(&self, init_tx: &std::sync::mpsc::Sender<Result<(), String>>) -> Result<(), String> {
        let gl = GlContext::new()?;
        let (mut w, mut h) = (1i32, 1i32);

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
        let d3d_context = unsafe { d3d_device.GetImmediateContext() }
            .map_err(|e| format!("GetImmediateContext failed: {e}"))?;
        let dxgi_device: IDXGIDevice = d3d_device.cast().map_err(|e| format!("cast to IDXGIDevice failed: {e}"))?;
        let dxgi_adapter = unsafe { dxgi_device.GetAdapter() }.map_err(|e| format!("GetAdapter failed: {e}"))?;
        let dxgi_factory: IDXGIFactory2 = unsafe { dxgi_adapter.GetParent() }.map_err(|e| format!("GetParent(factory) failed: {e}"))?;

        let swap_chain: IDXGISwapChain1 = unsafe {
            dxgi_factory.CreateSwapChainForComposition(
                &d3d_device,
                &DXGI_SWAP_CHAIN_DESC1 {
                    Width: w as u32,
                    Height: h as u32,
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

        let dx_device_handle = unsafe { (gl.fns.dx_open_device)(d3d_device.as_raw()) };
        if dx_device_handle.is_invalid() {
            return Err("wglDXOpenDeviceNV failed".into());
        }

        let mut fbo: u32 = 0;
        unsafe { (gl.fns.gen_framebuffers)(1, &mut fbo) };
        // A persistent texture registered once with NV_DX_interop2 (until
        // the next resize) and rendered into every frame, copied into the
        // swap chain's current back buffer right before Present — simpler
        // and more robust than re-registering interop objects against a
        // rotating swap chain back buffer each frame.
        let mut target = Some(create_interop_target(&gl, &d3d_device, dx_device_handle, fbo, w, h)?);

        // Attach the swap chain to a new DirectComposition visual in the real
        // visual tree — see the module-level comment on why this has to be
        // marshaled to host.rs's thread rather than done here directly.
        let swap_chain_for_task = swap_chain.clone();
        let key = self.visual_key;
        host::submit_dcomp_task(move |device, root, webview_visual| {
            // Directly *below* the page's visual: the page is transparent
            // wherever it doesn't paint, so the video shows through and DOM
            // overlays draw on top of it. Always position relative to an
            // explicit reference — insertAbove=true with referenceVisual=None
            // was found not to work reliably in this binding (see host.rs's
            // DCompTask doc comment).
            match unsafe { device.CreateVisual() } {
                Ok(visual) => unsafe {
                    let _ = visual.SetContent(&swap_chain_for_task);
                    let _ = root.AddVisual(&visual, false, webview_visual);
                    let _ = device.Commit();
                    VISUALS.with(|v| v.borrow_mut().insert(key, visual));
                },
                Err(e) => crate::log!("[gpu_video] CreateVisual failed: {e}"),
            }
        });

        // ─── mpv setup (OpenGL render API) ──────────────────────────────
        let api = get_libmpv(&self.dll_path)?;
        let mpv = unsafe { (api.create)() };
        if mpv.is_null() {
            return Err("mpv_create failed".into());
        }

        // HYDRA_HWDEC overrides the choice, to try a specific decoder.
        let nvdec = NvdecSlot::take(&dxgi_adapter);
        let hwdec = hwdec_option(if nvdec.is_some() { "nvdec,d3d11va-copy" } else { "d3d11va-copy" });
        // Which ways of handing decoded frames to OpenGL mpv sets up. For
        // nvdec that means loading CUDA, whether or not it ends up used.
        let interop = if hwdec.split(',').any(|d| d == "nvdec") { "cuda" } else { "no" };
        let opts: &[(&str, &str)] = &[
            ("keep-open", "yes"),
            // Hold the last frame without pausing: that pause would carry over
            // to the next load (a reload, or a channel coming back live).
            ("keep-open-pause", "no"),
            ("idle", "yes"),
            ("config", "no"),
            ("terminal", "no"),
            ("osc", "no"),
            ("osd-level", "0"),
            ("input-default-bindings", "no"),
            ("input-vo-keyboard", "no"),
            // Lets the volume slider go to 150% (mpv's default cap is 130).
            ("volume-max", "150"),
            // YouTube live only offers separate audio and video tracks. By
            // default the ytdl hook opens them as two streams stitched together,
            // each with its own start offset, which left video ~0.5-1s behind
            // audio. The master HLS manifest plays both from one demuxer on one
            // timeline.
            ("script-opts", "ytdl_hook-use_manifests=yes"),
            // Media keys (play/pause/next) and the Windows media overlay must
            // never control Hydra. Older mpv builds without these options just
            // reject them.
            ("input-media-keys", "no"),
            ("media-controls", "no"),
            ("hwdec", hwdec.as_str()),
            ("gpu-hwdec-interop", interop),
            ("vo", "libmpv"),
            // Only matters when hwdec can't handle a stream and mpv falls
            // back to CPU decode — same N-concurrent-decodes reasoning as
            // mpv.rs.
            ("vd-lavc-threads", "2"),
            ("framedrop", "vo"),
            ("cache", "yes"),
            ("cache-pause", "no"),
            // Some CDN edges stall mid-stream with no error; mpv has no
            // default timeout for that. Give up after 10s of no progress so
            // FileEnded fires and useTiles' reconnect logic retries — same
            // as mpv.rs.
            ("network-timeout", "10"),
        ];
        for (k, v) in opts {
            unsafe { (api.set_option_string)(mpv, cstr(k).as_ptr(), cstr(v).as_ptr()) };
        }
        let init_err = unsafe { (api.initialize)(mpv) };
        if init_err != 0 {
            unsafe { (api.terminate_destroy)(mpv) };
            return Err(format!("mpv_initialize failed: {init_err}"));
        }
        unsafe {
            (api.request_log_messages)(mpv, cstr("error").as_ptr());
            (api.observe_property)(mpv, 1, cstr("eof-reached").as_ptr(), MPV_FORMAT_FLAG);
            (api.observe_property)(mpv, 2, cstr("hwdec-current").as_ptr(), MPV_FORMAT_STRING);
            // For videos (VODs): pause state, length and position. Live
            // streams have no duration.
            (api.observe_property)(mpv, 3, cstr("pause").as_ptr(), MPV_FORMAT_FLAG);
            (api.observe_property)(mpv, 4, cstr("duration").as_ptr(), MPV_FORMAT_DOUBLE);
            (api.observe_property)(mpv, 5, cstr("time-pos").as_ptr(), MPV_FORMAT_DOUBLE);
            (api.observe_property)(mpv, 6, cstr("height").as_ptr(), MPV_FORMAT_DOUBLE);
        }
        let mut position_throttle = PositionThrottle::default();
        let mut load_errors = LoadErrors::default();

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

        *self.handle.lock().unwrap() = RawHandle(mpv);
        let _ = init_tx.send(Ok(()));
        crate::log!("[gpu_video] worker {key} live");

        let mut file_opened = false;
        while self.running.load(Ordering::Relaxed) {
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
                    MPV_EVENT_LOG_MESSAGE => unsafe { load_errors.add(ev.data) },
                    MPV_EVENT_FILE_LOADED => {
                        file_opened = true;
                        load_errors.clear();
                        self.bridge.send_event(self.events_channel, serde_json::to_value(MpvEventMsg::FileLoaded).unwrap());
                        if let Some(meta) = ytdl_metadata(api.get_property_string, api.free, mpv) {
                            if matches!(meta, MpvEventMsg::Metadata { live: Some(true), .. }) {
                                for (k, v) in buffer_options(true) {
                                    unsafe { (api.set_property_string)(mpv, cstr(k).as_ptr(), cstr(v).as_ptr()) };
                                }
                            }
                            self.bridge.send_event(self.events_channel, serde_json::to_value(meta).unwrap());
                            if let Some(qualities) = ytdl_qualities(api.get_property_string, api.free, mpv) {
                                self.bridge.send_event(self.events_channel, serde_json::to_value(qualities).unwrap());
                            }
                        }
                    }
                    MPV_EVENT_END_FILE => {
                        let reason = if ev.data.is_null() {
                            None
                        } else {
                            Some(unsafe { (*(ev.data as *const MpvEventEndFile)).reason })
                        };
                        if reason == Some(MPV_END_FILE_REASON_ERROR) {
                            self.bridge.send_event(self.events_channel, serde_json::to_value(MpvEventMsg::FileEnded { error: load_errors.take() }).unwrap());
                        }
                    }
                    MPV_EVENT_PROPERTY_CHANGE if !ev.data.is_null() => {
                        let prop = unsafe { &*(ev.data as *const MpvEventProperty) };
                        let name = unsafe { std::ffi::CStr::from_ptr(prop.name) };
                        let double = (prop.format == MPV_FORMAT_DOUBLE && !prop.data.is_null())
                            .then(|| unsafe { *(prop.data as *const f64) });
                        let msg = match name.to_bytes() {
                            b"pause" if prop.format == MPV_FORMAT_FLAG && !prop.data.is_null() => {
                                Some(MpvEventMsg::PauseChange { paused: unsafe { *(prop.data as *const c_int) } != 0 })
                            }
                            // Unavailable (no data) for live streams.
                            b"duration" => Some(MpvEventMsg::DurationChange { seconds: double.unwrap_or(0.0) }),
                            b"height" => double.map(|lines| MpvEventMsg::Height { lines: lines as u32 }),
                            b"time-pos" => double
                                .filter(|&s| position_throttle.should_send(s))
                                .map(|seconds| MpvEventMsg::TimeUpdate { seconds }),
                            _ => None,
                        };
                        if let Some(msg) = msg {
                            self.bridge.send_event(self.events_channel, serde_json::to_value(msg).unwrap());
                        }
                        if name.to_bytes() == b"hwdec-current" && prop.format == MPV_FORMAT_STRING && !prop.data.is_null() {
                            if let Some(hwdec) = unsafe { property_string(prop.data) } {
                                self.bridge.send_event(self.events_channel, serde_json::to_value(MpvEventMsg::Decoder { hwdec }).unwrap());
                            }
                        }
                        // See MpvEventMsg::Ended.
                        if name.to_bytes() == b"eof-reached"
                            && prop.format == MPV_FORMAT_FLAG
                            && !prop.data.is_null()
                            && unsafe { *(prop.data as *const c_int) } != 0
                        {
                            self.bridge.send_event(self.events_channel, serde_json::to_value(MpvEventMsg::Ended).unwrap());
                        }
                    }
                    _ => {}
                }
            }

            // A resize has to redraw even if mpv has no new frame (a paused
            // stream would otherwise keep showing the stale, stretched one).
            let mut force_render = false;
            if let Some((nw, nh)) = self.pending_size.lock().unwrap().take() {
                if (nw, nh) != (w, h) {
                    if let Some(old) = target.take() {
                        destroy_interop_target(&gl, dx_device_handle, old);
                    }
                    // ResizeBuffers requires no outstanding back buffer
                    // references — the per-frame GetBuffer below is dropped
                    // at the end of each iteration, and ClearState/Flush
                    // release any the context holds.
                    let resized = unsafe {
                        d3d_context.ClearState();
                        d3d_context.Flush();
                        swap_chain
                            .ResizeBuffers(2, nw as u32, nh as u32, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SWAP_CHAIN_FLAG(0))
                            .map_err(|e| format!("ResizeBuffers({nw}x{nh}) failed: {e}"))
                    }
                    .and_then(|()| create_interop_target(&gl, &d3d_device, dx_device_handle, fbo, nw, nh));
                    match resized {
                        Ok(t) => target = Some(t),
                        Err(e) => {
                            // Fall through to the normal teardown below
                            // rather than returning early and leaking mpv
                            // and the visual.
                            crate::log!("[gpu_video] worker {key}: {e}");
                            self.bridge.send_event(self.events_channel, serde_json::to_value(MpvEventMsg::FileEnded { error: load_errors.take() }).unwrap());
                            break;
                        }
                    }
                    (w, h) = (nw, nh);
                    force_render = true;
                }
            }

            if let (true, Some(target)) = (file_opened, target.as_ref()) {
                let flags = unsafe { (api.render_context_update)(render_ctx) };
                if force_render || flags & MPV_RENDER_UPDATE_FRAME != 0 {
                    unsafe {
                        let _ = (gl.fns.dx_lock_objects)(dx_device_handle, 1, &target.object);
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
                        let _ = (gl.fns.dx_unlock_objects)(dx_device_handle, 1, &target.object);

                        if let Ok(back_buffer) = swap_chain.GetBuffer::<ID3D11Texture2D>(0) {
                            d3d_context.CopyResource(&back_buffer, &target.texture);
                        }
                        let _ = swap_chain.Present(1, DXGI_PRESENT(0));
                    }
                }
            }

            thread::sleep(Duration::from_millis(8));
        }

        // Null the shared handle (under the same lock with_handle holds for
        // every call) before destroying mpv, so no command can race into a
        // freed handle.
        *self.handle.lock().unwrap() = RawHandle(std::ptr::null_mut());
        unsafe {
            (api.render_context_free)(render_ctx);
            (api.terminate_destroy)(mpv);
        }
        if let Some(target) = target.take() {
            destroy_interop_target(&gl, dx_device_handle, target);
        }
        unsafe {
            let _ = (gl.fns.dx_close_device)(dx_device_handle);
            (gl.fns.delete_framebuffers)(1, &fbo);
        }
        host::submit_dcomp_task(move |device, root, _webview_visual| {
            if let Some(visual) = VISUALS.with(|v| v.borrow_mut().remove(&key)) {
                unsafe {
                    let _ = root.RemoveVisual(&visual);
                    let _ = device.Commit();
                }
            }
        });
        crate::log!("[gpu_video] worker {key} stopped");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::nvdec_fits;

    #[test]
    fn nvdec_is_used_while_it_fits() {
        let tiles = |budget| (0..100).take_while(|&n| nvdec_fits(budget, n)).count();
        assert_eq!(tiles(23_000), 35); // 24 GB card
        assert_eq!(tiles(7_200), 9); // 8 GB
        assert_eq!(tiles(3_300), 3); // 4 GB
        assert_eq!(tiles(1_600), 0); // 2 GB
    }
}
