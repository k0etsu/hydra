//! An OpenGL context to draw in without a visible window, and the OpenGL
//! functions gpu_video.rs needs.

use std::ffi::{c_void, CStr, CString};
use std::os::raw::c_char;

use windows::Win32::Foundation::{HANDLE, HMODULE, HWND};
use windows::Win32::Graphics::Gdi::{GetDC, ReleaseDC};
use windows::Win32::Graphics::OpenGL::{
    wglCreateContext, wglDeleteContext, wglGetProcAddress, wglMakeCurrent, ChoosePixelFormat, SetPixelFormat, HGLRC,
    PFD_DOUBLEBUFFER, PFD_DRAW_TO_WINDOW, PFD_SUPPORT_OPENGL, PFD_TYPE_RGBA, PIXELFORMATDESCRIPTOR,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassExW, CS_HREDRAW, CS_VREDRAW, WNDCLASSEXW,
    WS_OVERLAPPEDWINDOW,
};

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

pub const FRAMEBUFFER: u32 = 0x8D40;
pub const COLOR_ATTACHMENT0: u32 = 0x8CE0;
pub const TEXTURE_2D: u32 = 0x0DE1;
pub const FRAMEBUFFER_COMPLETE: u32 = 0x8CD5;
pub const WGL_ACCESS_WRITE_DISCARD_NV: u32 = 0x0002;

type GlGenTextures = unsafe extern "system" fn(i32, *mut u32);
type GlDeleteTextures = unsafe extern "system" fn(i32, *const u32);

pub struct GlFns {
    pub gen_framebuffers: GlGenFramebuffers,
    pub delete_framebuffers: GlDeleteFramebuffers,
    pub bind_framebuffer: GlBindFramebuffer,
    pub framebuffer_texture_2d: GlFramebufferTexture2D,
    pub check_framebuffer_status: GlCheckFramebufferStatus,
    pub dx_open_device: WglDXOpenDeviceNV,
    pub dx_close_device: WglDXCloseDeviceNV,
    pub dx_register_object: WglDXRegisterObjectNV,
    pub dx_unregister_object: WglDXUnregisterObjectNV,
    pub dx_lock_objects: WglDXLockObjectsNV,
    pub dx_unlock_objects: WglDXUnlockObjectsNV,
    pub gen_textures: GlGenTextures,
    pub delete_textures: GlDeleteTextures,
}

/// Finds an OpenGL function. opengl32.dll itself only has those of version
/// 1.1; the driver's come from wglGetProcAddress, with a context current.
unsafe fn gl_proc(opengl32: HMODULE, name: &str) -> *mut c_void {
    let cname = CString::new(name).unwrap_or_default();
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

/// An OpenGL context, current on the thread that made it. Windows only gives
/// one out for a window, so it has one that's never shown.
pub struct GlContext {
    hwnd: HWND,
    hdc: windows::Win32::Graphics::Gdi::HDC,
    hglrc: HGLRC,
    pub opengl32: HMODULE,
    pub fns: GlFns,
}

impl GlContext {
    pub fn new() -> Result<Self, String> {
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

/// For mpv, with `opengl32` as ctx.
pub extern "C" fn get_proc_address(ctx: *mut c_void, name: *const c_char) -> *mut c_void {
    let opengl32 = HMODULE(ctx);
    let name = unsafe { CStr::from_ptr(name) }.to_string_lossy();
    unsafe { gl_proc(opengl32, &name) }
}
