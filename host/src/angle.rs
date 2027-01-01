//! ANGLE: OpenGL ES drawn with Direct3D 11, for the GPU renderer's second
//! route (gpu_video.rs). mpv can decode with d3d11va straight into what it
//! draws only when its OpenGL is ANGLE: ANGLE then shares the tile's
//! Direct3D device with the decoder, and draws into a Direct3D texture.
//!
//! libEGL.dll and libGLESv2.dll are in tools/angle (fetch-tools.mjs). mpv
//! loads libEGL.dll by name, which gets it the copy loaded here.

use std::ffi::{c_void, CString};
use std::os::raw::c_char;
use std::path::Path;
use std::sync::OnceLock;

use windows::core::{Interface, PCSTR, PCWSTR};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D11::ID3D11Device;
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_WITH_ALTERED_SEARCH_PATH};

type EglInt = i32;
type EglAttrib = isize;
type Handle = *mut c_void;

const EGL_NONE: EglInt = 0x3038;
const EGL_RED_SIZE: EglInt = 0x3024;
const EGL_GREEN_SIZE: EglInt = 0x3023;
const EGL_BLUE_SIZE: EglInt = 0x3022;
const EGL_ALPHA_SIZE: EglInt = 0x3021;
const EGL_SURFACE_TYPE: EglInt = 0x3033;
const EGL_PBUFFER_BIT: EglInt = 0x0001;
const EGL_RENDERABLE_TYPE: EglInt = 0x3040;
const EGL_OPENGL_ES3_BIT: EglInt = 0x0040;
const EGL_CONTEXT_CLIENT_VERSION: EglInt = 0x3098;
const EGL_WIDTH: EglInt = 0x3057;
const EGL_HEIGHT: EglInt = 0x3056;
const EGL_PLATFORM_DEVICE_EXT: u32 = 0x313F;
const EGL_D3D11_DEVICE_ANGLE: EglInt = 0x33A1;
const EGL_D3D_TEXTURE_ANGLE: u32 = 0x33A3;

struct Egl {
    get_proc_address: unsafe extern "system" fn(*const c_char) -> *mut c_void,
    initialize: unsafe extern "system" fn(Handle, *mut EglInt, *mut EglInt) -> u32,
    terminate: unsafe extern "system" fn(Handle) -> u32,
    choose_config: unsafe extern "system" fn(Handle, *const EglInt, *mut Handle, EglInt, *mut EglInt) -> u32,
    create_context: unsafe extern "system" fn(Handle, Handle, Handle, *const EglInt) -> Handle,
    destroy_context: unsafe extern "system" fn(Handle, Handle) -> u32,
    create_pbuffer_from_client_buffer: unsafe extern "system" fn(Handle, u32, Handle, Handle, *const EglInt) -> Handle,
    destroy_surface: unsafe extern "system" fn(Handle, Handle) -> u32,
    make_current: unsafe extern "system" fn(Handle, Handle, Handle, Handle) -> u32,
    get_error: unsafe extern "system" fn() -> EglInt,
    get_platform_display_ext: unsafe extern "system" fn(u32, Handle, *const EglInt) -> Handle,
    create_device_angle: unsafe extern "system" fn(EglInt, Handle, *const EglAttrib) -> Handle,
    release_device_angle: unsafe extern "system" fn(Handle) -> u32,
    gl_flush: unsafe extern "system" fn(),
}

// Both DLLs stay loaded for the rest of the run, like libmpv.
static EGL: OnceLock<Result<Egl, String>> = OnceLock::new();

fn egl() -> Result<&'static Egl, String> {
    EGL.get_or_init(|| {
        let dir = crate::tools_dir().map(|t| t.join("angle")).ok_or("no tools folder")?;
        unsafe { load(&dir) }
    })
    .as_ref()
    .map_err(|e| e.clone())
}

/// A function from its address; `F` is that function's type.
unsafe fn cast<F: Copy>(address: *mut c_void) -> F {
    assert_eq!(std::mem::size_of::<F>(), std::mem::size_of::<*mut c_void>());
    unsafe { std::mem::transmute_copy(&address) }
}

unsafe fn load(dir: &Path) -> Result<Egl, String> {
    let open = |name: &str| -> Result<HMODULE, String> {
        let path: Vec<u16> = dir.join(name).as_os_str().encode_wide_nul();
        unsafe { LoadLibraryExW(PCWSTR(path.as_ptr()), None, LOAD_WITH_ALTERED_SEARCH_PATH) }
            .map_err(|e| format!("couldn't load {name}: {e}"))
    };
    // libEGL.dll finds libGLESv2.dll beside it, once that's loaded.
    open("libGLESv2.dll")?;
    let egl = open("libEGL.dll")?;
    let export = |name: &str| -> Result<*mut c_void, String> {
        let c = CString::new(name).unwrap_or_default();
        unsafe { GetProcAddress(egl, PCSTR(c.as_ptr() as *const u8)) }
            .map(|p| p as *mut c_void)
            .ok_or(format!("libEGL.dll has no {name}"))
    };
    let get_proc_address: unsafe extern "system" fn(*const c_char) -> *mut c_void =
        unsafe { cast(export("eglGetProcAddress")?) };
    // Extensions, and GL functions, come from eglGetProcAddress.
    let extension = |name: &str| -> Result<*mut c_void, String> {
        let c = CString::new(name).unwrap_or_default();
        let p = unsafe { get_proc_address(c.as_ptr()) };
        if p.is_null() {
            Err(format!("ANGLE has no {name}"))
        } else {
            Ok(p)
        }
    };
    unsafe {
        Ok(Egl {
            get_proc_address,
            initialize: cast(export("eglInitialize")?),
            terminate: cast(export("eglTerminate")?),
            choose_config: cast(export("eglChooseConfig")?),
            create_context: cast(export("eglCreateContext")?),
            destroy_context: cast(export("eglDestroyContext")?),
            create_pbuffer_from_client_buffer: cast(export("eglCreatePbufferFromClientBuffer")?),
            destroy_surface: cast(export("eglDestroySurface")?),
            make_current: cast(export("eglMakeCurrent")?),
            get_error: cast(export("eglGetError")?),
            get_platform_display_ext: cast(extension("eglGetPlatformDisplayEXT")?),
            create_device_angle: cast(extension("eglCreateDeviceANGLE")?),
            release_device_angle: cast(extension("eglReleaseDeviceANGLE")?),
            gl_flush: cast(extension("glFlush")?),
        })
    }
}

trait EncodeWideNul {
    fn encode_wide_nul(&self) -> Vec<u16>;
}

impl EncodeWideNul for std::ffi::OsStr {
    fn encode_wide_nul(&self) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        self.encode_wide().chain(std::iter::once(0)).collect()
    }
}

/// An OpenGL ES context on a Direct3D 11 device, current on the thread that
/// made it, drawing into one Direct3D texture at a time.
pub struct AngleContext {
    egl: &'static Egl,
    device: Handle,
    display: Handle,
    config: Handle,
    context: Handle,
    target: Handle,
}

impl AngleContext {
    /// ANGLE on `device`, which the decoder will share.
    pub fn new(device: &ID3D11Device) -> Result<Self, String> {
        let egl = egl()?;
        let failed = |what: &str| format!("{what} failed (EGL error 0x{:x})", unsafe { (egl.get_error)() });
        unsafe {
            let angle_device = (egl.create_device_angle)(EGL_D3D11_DEVICE_ANGLE, device.as_raw(), std::ptr::null());
            if angle_device.is_null() {
                return Err(failed("eglCreateDeviceANGLE"));
            }
            let mut ctx = AngleContext {
                egl,
                device: angle_device,
                display: std::ptr::null_mut(),
                config: std::ptr::null_mut(),
                context: std::ptr::null_mut(),
                target: std::ptr::null_mut(),
            };
            ctx.display = (egl.get_platform_display_ext)(EGL_PLATFORM_DEVICE_EXT, angle_device, [EGL_NONE].as_ptr());
            if ctx.display.is_null() || (egl.initialize)(ctx.display, std::ptr::null_mut(), std::ptr::null_mut()) == 0 {
                ctx.display = std::ptr::null_mut();
                return Err(failed("eglInitialize"));
            }
            let attribs = [
                EGL_RED_SIZE, 8, EGL_GREEN_SIZE, 8, EGL_BLUE_SIZE, 8, EGL_ALPHA_SIZE, 8,
                EGL_SURFACE_TYPE, EGL_PBUFFER_BIT, EGL_RENDERABLE_TYPE, EGL_OPENGL_ES3_BIT, EGL_NONE,
            ];
            let mut found = 0;
            if (egl.choose_config)(ctx.display, attribs.as_ptr(), &mut ctx.config, 1, &mut found) == 0 || found < 1 {
                return Err(failed("eglChooseConfig"));
            }
            ctx.context =
                (egl.create_context)(ctx.display, ctx.config, std::ptr::null_mut(), [EGL_CONTEXT_CLIENT_VERSION, 3, EGL_NONE].as_ptr());
            if ctx.context.is_null() {
                return Err(failed("eglCreateContext"));
            }
            // No surface yet: made current with the first target.
            if (egl.make_current)(ctx.display, std::ptr::null_mut(), std::ptr::null_mut(), ctx.context) == 0 {
                return Err(failed("eglMakeCurrent"));
            }
            Ok(ctx)
        }
    }

    /// Draws into `texture` (a render target of the same device) from now on.
    pub fn set_target(&mut self, texture: &ID3D11Texture2D, (w, h): (i32, i32)) -> Result<(), String> {
        self.release_target();
        let egl = self.egl;
        unsafe {
            let attribs = [EGL_WIDTH, w, EGL_HEIGHT, h, EGL_NONE];
            let target = (egl.create_pbuffer_from_client_buffer)(
                self.display,
                EGL_D3D_TEXTURE_ANGLE,
                texture.as_raw(),
                self.config,
                attribs.as_ptr(),
            );
            if target.is_null() {
                return Err(format!("eglCreatePbufferFromClientBuffer failed (EGL error 0x{:x})", (egl.get_error)()));
            }
            self.target = target;
            if (egl.make_current)(self.display, target, target, self.context) == 0 {
                return Err(format!("eglMakeCurrent failed (EGL error 0x{:x})", (egl.get_error)()));
            }
        }
        Ok(())
    }

    /// Hands what was drawn to Direct3D's queue, before it's copied.
    pub fn flush(&self) {
        unsafe { (self.egl.gl_flush)() };
    }

    fn release_target(&mut self) {
        if self.target.is_null() {
            return;
        }
        unsafe {
            (self.egl.make_current)(self.display, std::ptr::null_mut(), std::ptr::null_mut(), self.context);
            (self.egl.destroy_surface)(self.display, self.target);
        }
        self.target = std::ptr::null_mut();
    }

    /// For mpv's get_proc_address, as its ctx.
    pub fn proc_ctx(&self) -> *mut c_void {
        self.egl.get_proc_address as *mut c_void
    }
}

impl Drop for AngleContext {
    fn drop(&mut self) {
        self.release_target();
        unsafe {
            if !self.display.is_null() {
                (self.egl.make_current)(self.display, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
                if !self.context.is_null() {
                    (self.egl.destroy_context)(self.display, self.context);
                }
                (self.egl.terminate)(self.display);
            }
            (self.egl.release_device_angle)(self.device);
        }
    }
}

/// For mpv, with AngleContext::proc_ctx as ctx.
pub extern "C" fn get_proc_address(ctx: *mut c_void, name: *const c_char) -> *mut c_void {
    let get: unsafe extern "system" fn(*const c_char) -> *mut c_void = unsafe { cast(ctx) };
    unsafe { get(name) }
}
