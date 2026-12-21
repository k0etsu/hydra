//! The part of libmpv's C API that Hydra uses, loaded from libmpv-2.dll at
//! runtime, behind safe types. What Hydra does with it is in player.rs.

use std::ffi::{c_void, CStr, CString};
use std::os::raw::{c_char, c_double, c_int};
use std::path::Path;
use std::sync::{Arc, OnceLock};

use libloading::Library;

type Handle = *mut c_void;

const EVENT_NONE: c_int = 0;
const EVENT_LOG_MESSAGE: c_int = 2;
const EVENT_END_FILE: c_int = 7;
const EVENT_FILE_LOADED: c_int = 8;
const EVENT_PROPERTY_CHANGE: c_int = 22;

const END_FILE_REASON_ERROR: c_int = 4;

const RENDER_PARAM_INVALID: c_int = 0;
pub const RENDER_PARAM_API_TYPE: c_int = 1;
pub const RENDER_PARAM_OPENGL_INIT_PARAMS: c_int = 2;
pub const RENDER_PARAM_OPENGL_FBO: c_int = 3;
pub const RENDER_PARAM_SW_SIZE: c_int = 17;
pub const RENDER_PARAM_SW_FORMAT: c_int = 18;
pub const RENDER_PARAM_SW_STRIDE: c_int = 19;
pub const RENDER_PARAM_SW_POINTER: c_int = 20;
const RENDER_UPDATE_FRAME: u64 = 1;

#[repr(C)]
struct RawEvent {
    event_id: c_int,
    error: c_int,
    reply_userdata: u64,
    data: *mut c_void,
}

#[repr(C)]
struct RawProperty {
    name: *const c_char,
    format: c_int,
    data: *mut c_void,
}

#[repr(C)]
struct RawLogMessage {
    prefix: *const c_char,
    level: *const c_char,
    text: *const c_char,
    log_level: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct RenderParam {
    kind: c_int,
    data: *mut c_void,
}

impl RenderParam {
    /// data must point to what mpv's render.h asks for with this kind, and
    /// stay valid for the call it's passed to.
    pub fn new<T>(kind: c_int, data: *const T) -> Self {
        RenderParam { kind, data: data as *mut c_void }
    }
}

macro_rules! api {
    ($($field:ident = $symbol:literal: fn($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        struct Api {
            $($field: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)*
            _lib: Library,
        }

        impl Api {
            fn load(dll: &Path) -> Result<Self, String> {
                let lib = unsafe { Library::new(dll) }.map_err(|e| format!("failed to load {}: {e}", dll.display()))?;
                Ok(Api {
                    $($field: unsafe { *lib.get($symbol).map_err(|e| format!("libmpv-2.dll: {e}"))? },)*
                    _lib: lib,
                })
            }
        }
    };
}

api! {
    create = b"mpv_create\0": fn() -> Handle;
    initialize = b"mpv_initialize\0": fn(Handle) -> c_int;
    terminate_destroy = b"mpv_terminate_destroy\0": fn(Handle);
    set_option_string = b"mpv_set_option_string\0": fn(Handle, *const c_char, *const c_char) -> c_int;
    set_property_string = b"mpv_set_property_string\0": fn(Handle, *const c_char, *const c_char) -> c_int;
    get_property_string = b"mpv_get_property_string\0": fn(Handle, *const c_char) -> *mut c_char;
    free = b"mpv_free\0": fn(*mut c_void);
    observe_property = b"mpv_observe_property\0": fn(Handle, u64, *const c_char, c_int) -> c_int;
    request_log_messages = b"mpv_request_log_messages\0": fn(Handle, *const c_char) -> c_int;
    wait_event = b"mpv_wait_event\0": fn(Handle, c_double) -> *mut RawEvent;
    command_string = b"mpv_command_string\0": fn(Handle, *const c_char) -> c_int;
    render_context_create = b"mpv_render_context_create\0": fn(*mut Handle, Handle, *const RenderParam) -> c_int;
    render_context_update = b"mpv_render_context_update\0": fn(Handle) -> u64;
    render_context_render = b"mpv_render_context_render\0": fn(Handle, *const RenderParam) -> c_int;
    render_context_report_swap = b"mpv_render_context_report_swap\0": fn(Handle);
    render_context_free = b"mpv_render_context_free\0": fn(Handle);
}

/// Loaded once and kept for good.
fn api(dll: &Path) -> Result<&'static Api, String> {
    static API: OnceLock<Api> = OnceLock::new();
    if let Some(api) = API.get() {
        return Ok(api);
    }
    let _ = API.set(Api::load(dll)?);
    Ok(API.get().unwrap())
}

fn cstr(s: &str) -> CString {
    CString::new(s).unwrap_or_default()
}

unsafe fn text(s: *const c_char) -> String {
    if s.is_null() { String::new() } else { unsafe { CStr::from_ptr(s) }.to_string_lossy().into_owned() }
}

/// How an observed property is reported.
#[derive(Clone, Copy)]
pub enum Format {
    String = 1,
    Flag = 3,
    Double = 5,
}

pub enum Value {
    /// The property isn't available right now.
    None,
    String(String),
    Flag(bool),
    Double(f64),
}

pub enum Event {
    /// An error mpv reported (Mpv::request_errors).
    Error { source: String, text: String },
    FileLoaded,
    EndFile { failed: bool },
    Property { name: String, value: Value },
    Other,
}

/// One mpv player. It's gone once everyone sharing it has let go of it.
pub struct Mpv {
    api: &'static Api,
    handle: Handle,
}

// libmpv's client functions may be called from any thread. next_event is the
// exception: only the player's own thread uses it.
unsafe impl Send for Mpv {}
unsafe impl Sync for Mpv {}

impl Mpv {
    pub fn new(dll: &Path, options: &[(&str, &str)]) -> Result<Arc<Self>, String> {
        let api = api(dll)?;
        let handle = unsafe { (api.create)() };
        if handle.is_null() {
            return Err("mpv_create failed".into());
        }
        let mpv = Mpv { api, handle };
        for (name, value) in options {
            // An option this mpv doesn't know is no reason not to play.
            let code = unsafe { (api.set_option_string)(handle, cstr(name).as_ptr(), cstr(value).as_ptr()) };
            if code != 0 {
                crate::log!("[mpv] option {name}={value} rejected ({code})");
            }
        }
        match unsafe { (api.initialize)(handle) } {
            0 => Ok(Arc::new(mpv)),
            code => Err(format!("mpv_initialize failed ({code})")),
        }
    }

    pub fn set(&self, name: &str, value: &str) -> Result<(), String> {
        match unsafe { (self.api.set_property_string)(self.handle, cstr(name).as_ptr(), cstr(value).as_ptr()) } {
            0 => Ok(()),
            code => Err(format!("mpv rejected {name}={value} (error {code})")),
        }
    }

    /// None if it's unavailable or empty.
    pub fn get(&self, name: &str) -> Option<String> {
        unsafe {
            let value = (self.api.get_property_string)(self.handle, cstr(name).as_ptr());
            if value.is_null() {
                return None;
            }
            let copy = text(value);
            (self.api.free)(value as *mut c_void);
            Some(copy).filter(|v| !v.is_empty())
        }
    }

    pub fn command(&self, command: &str) {
        unsafe { (self.api.command_string)(self.handle, cstr(command).as_ptr()) };
    }

    /// Reports the property now and whenever it changes, as Event::Property.
    pub fn observe(&self, name: &str, format: Format) {
        unsafe { (self.api.observe_property)(self.handle, 0, cstr(name).as_ptr(), format as c_int) };
    }

    /// Reports mpv's error messages as Event::Error.
    pub fn request_errors(&self) {
        unsafe { (self.api.request_log_messages)(self.handle, cstr("error").as_ptr()) };
    }

    /// The next waiting event, if any. For the player's own thread only.
    pub fn next_event(&self) -> Option<Event> {
        unsafe {
            let raw = (self.api.wait_event)(self.handle, 0.0).as_ref()?;
            if raw.event_id == EVENT_NONE {
                return None;
            }
            if raw.event_id == EVENT_FILE_LOADED {
                return Some(Event::FileLoaded);
            }
            if raw.data.is_null() {
                return Some(Event::Other);
            }
            Some(match raw.event_id {
                EVENT_LOG_MESSAGE => {
                    let message = &*(raw.data as *const RawLogMessage);
                    Event::Error { source: text(message.prefix), text: text(message.text).trim_end().to_string() }
                }
                // The reason is the event data's first field. The others (end
                // of file, stop, redirect) come up in normal use.
                EVENT_END_FILE => Event::EndFile { failed: *(raw.data as *const c_int) == END_FILE_REASON_ERROR },
                EVENT_PROPERTY_CHANGE => {
                    let property = &*(raw.data as *const RawProperty);
                    Event::Property { name: text(property.name), value: value(property) }
                }
                _ => Event::Other,
            })
        }
    }
}

unsafe fn value(property: &RawProperty) -> Value {
    if property.data.is_null() {
        return Value::None;
    }
    unsafe {
        match property.format {
            f if f == Format::String as c_int => Value::String(text(*(property.data as *const *const c_char))),
            f if f == Format::Flag as c_int => Value::Flag(*(property.data as *const c_int) != 0),
            f if f == Format::Double as c_int => Value::Double(*(property.data as *const c_double)),
            _ => Value::None,
        }
    }
}

impl Drop for Mpv {
    fn drop(&mut self) {
        unsafe { (self.api.terminate_destroy)(self.handle) };
    }
}

/// Draws an mpv's video. With OpenGL, the context has to be current for
/// every call, dropping included.
pub struct Renderer<'a> {
    mpv: &'a Mpv,
    context: Handle,
}

impl<'a> Renderer<'a> {
    pub fn new(mpv: &'a Mpv, params: &[RenderParam]) -> Result<Self, String> {
        let mut context = std::ptr::null_mut();
        match unsafe { (mpv.api.render_context_create)(&mut context, mpv.handle, terminated(params).as_ptr()) } {
            0 => Ok(Renderer { mpv, context }),
            code => Err(format!("mpv_render_context_create failed ({code})")),
        }
    }

    /// Whether there's a new frame to draw.
    pub fn has_frame(&self) -> bool {
        unsafe { (self.mpv.api.render_context_update)(self.context) & RENDER_UPDATE_FRAME != 0 }
    }

    /// Draws the current frame; false if mpv couldn't.
    pub fn draw(&self, params: &[RenderParam]) -> bool {
        unsafe { (self.mpv.api.render_context_render)(self.context, terminated(params).as_ptr()) == 0 }
    }

    /// Tells mpv the frame is on screen, for its timing.
    pub fn report_swap(&self) {
        unsafe { (self.mpv.api.render_context_report_swap)(self.context) };
    }
}

fn terminated(params: &[RenderParam]) -> Vec<RenderParam> {
    let end = RenderParam { kind: RENDER_PARAM_INVALID, data: std::ptr::null_mut() };
    params.iter().copied().chain([end]).collect()
}

impl Drop for Renderer<'_> {
    fn drop(&mut self) {
        unsafe { (self.mpv.api.render_context_free)(self.context) };
    }
}
