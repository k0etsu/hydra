//! Option A GPU-rendered mpv instance: same libmpv DLL as mpv.rs, but
//! `vo=gpu` + `wid=<overlay window>` instead of the SW render API — mpv
//! decodes AND renders on the GPU, presenting directly into the native
//! window in overlay.rs. No per-frame pixel buffer, no IPC frame transport,
//! no canvas paint — the OS compositor does what it already does best.
//!
//! Deliberately a separate, self-contained FFI layer rather than reusing
//! mpv.rs's — this is an experimental branch and keeping the two paths
//! independent means the working SW-render baseline can't regress while
//! this is being proven out.

use std::ffi::{c_void, CString};
use std::os::raw::{c_char, c_int};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use libloading::Library;

use crate::bridge::Bridge;
use crate::mpv::MpvEventMsg;
use crate::overlay::{OverlayHandle, OverlayWindow};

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

type MpvCreate = unsafe extern "C" fn() -> *mut c_void;
type MpvInitialize = unsafe extern "C" fn(*mut c_void) -> c_int;
type MpvTerminateDestroy = unsafe extern "C" fn(*mut c_void);
type MpvSetOptionString =
    unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> c_int;
type MpvSetPropertyString =
    unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> c_int;
type MpvWaitEvent = unsafe extern "C" fn(*mut c_void, f64) -> *mut MpvEvent;
type MpvCommandString = unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int;

struct LibMpvGpu {
    _lib: Library,
    create: MpvCreate,
    initialize: MpvInitialize,
    terminate_destroy: MpvTerminateDestroy,
    set_option_string: MpvSetOptionString,
    set_property_string: MpvSetPropertyString,
    wait_event: MpvWaitEvent,
    command_string: MpvCommandString,
}
unsafe impl Send for LibMpvGpu {}
unsafe impl Sync for LibMpvGpu {}

static LIBMPV_GPU: OnceLock<Arc<LibMpvGpu>> = OnceLock::new();

fn get_libmpv(dll_path: &PathBuf) -> Result<Arc<LibMpvGpu>, String> {
    if let Some(lib) = LIBMPV_GPU.get() {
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
    let api = Arc::new(LibMpvGpu {
        create: sym!(b"mpv_create\0"),
        initialize: sym!(b"mpv_initialize\0"),
        terminate_destroy: sym!(b"mpv_terminate_destroy\0"),
        set_option_string: sym!(b"mpv_set_option_string\0"),
        set_property_string: sym!(b"mpv_set_property_string\0"),
        wait_event: sym!(b"mpv_wait_event\0"),
        command_string: sym!(b"mpv_command_string\0"),
        _lib: lib,
    });
    let _ = LIBMPV_GPU.set(api.clone());
    Ok(api)
}

fn cstr(s: &str) -> CString {
    CString::new(s).unwrap_or_default()
}

#[derive(Clone, Copy)]
struct RawHandle(*mut c_void);
unsafe impl Send for RawHandle {}
unsafe impl Sync for RawHandle {}

pub struct MpvGpuInstance {
    handle: Arc<Mutex<RawHandle>>,
    running: Arc<AtomicBool>,
    overlay: Arc<Mutex<Option<OverlayHandle>>>,
    dll_path: PathBuf,
}

impl MpvGpuInstance {
    pub fn spawn(dll_path: PathBuf, bridge: Bridge, events_channel: u32) -> Result<Self, String> {
        let handle = Arc::new(Mutex::new(RawHandle(std::ptr::null_mut())));
        let overlay: Arc<Mutex<Option<OverlayHandle>>> = Arc::new(Mutex::new(None));
        let running = Arc::new(AtomicBool::new(true));

        let handle_for_thread = handle.clone();
        let overlay_for_thread = overlay.clone();
        let running_for_thread = running.clone();
        let dll_path_for_thread = dll_path.clone();
        let (init_tx, init_rx) = std::sync::mpsc::channel::<Result<(), String>>();

        thread::spawn(move || {
            // The overlay window's message pump must run on this same
            // thread (Win32 requirement), so it's created here rather than
            // by the caller.
            let window = match OverlayWindow::new() {
                Ok(w) => w,
                Err(e) => {
                    let _ = init_tx.send(Err(format!("overlay window creation failed: {e}")));
                    return;
                }
            };
            window.show();
            *overlay_for_thread.lock().unwrap() = Some(window.handle());

            let api = match get_libmpv(&dll_path_for_thread) {
                Ok(a) => a,
                Err(e) => {
                    let _ = init_tx.send(Err(e));
                    return;
                }
            };

            let mpv = unsafe { (api.create)() };
            if mpv.is_null() {
                let _ = init_tx.send(Err("mpv_create failed".into()));
                return;
            }

            let wid = format!("{}", window.handle().0);
            let opts: &[(&str, &str)] = &[
                ("keep-open", "yes"),
                ("idle", "yes"),
                ("config", "no"),
                ("terminal", "no"),
                ("osc", "no"),
                ("osd-level", "0"),
                ("input-default-bindings", "no"),
                ("input-vo-keyboard", "no"),
                // The whole point of this path: real hardware decode AND
                // GPU-composited output, via mpv's normal windowed
                // renderer — no SW readback, no per-frame IPC.
                ("hwdec", "auto"),
                ("vo", "gpu"),
                ("wid", &wid),
                ("framedrop", "vo"),
                ("cache", "yes"),
                ("demuxer-max-bytes", "128MiB"),
                ("demuxer-max-back-bytes", "64MiB"),
                ("cache-pause", "no"),
            ];
            for (k, v) in opts {
                unsafe {
                    (api.set_option_string)(mpv, cstr(k).as_ptr(), cstr(v).as_ptr());
                }
            }

            let init_err = unsafe { (api.initialize)(mpv) };
            if init_err != 0 {
                let _ = init_tx.send(Err(format!("mpv_initialize failed: {init_err}")));
                return;
            }

            *handle_for_thread.lock().unwrap() = RawHandle(mpv);
            let _ = init_tx.send(Ok(()));

            while running_for_thread.load(Ordering::Relaxed) {
                window.pump_messages();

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
                            bridge.send_event(
                                events_channel,
                                serde_json::to_value(MpvEventMsg::FileLoaded).unwrap(),
                            );
                        }
                        MPV_EVENT_END_FILE => {
                            let reason = if ev.data.is_null() {
                                None
                            } else {
                                Some(unsafe { (*(ev.data as *const MpvEventEndFile)).reason })
                            };
                            if reason == Some(MPV_END_FILE_REASON_ERROR) {
                                bridge.send_event(
                                    events_channel,
                                    serde_json::to_value(MpvEventMsg::FileEnded).unwrap(),
                                );
                            }
                        }
                        _ => {}
                    }
                }

                thread::sleep(Duration::from_millis(8));
            }

            unsafe { (api.terminate_destroy)(mpv) };
            // `window` drops here, destroying the native overlay window.
        });

        init_rx
            .recv()
            .map_err(|e| format!("mpv gpu worker thread died before init: {e}"))??;

        Ok(Self {
            handle,
            running,
            overlay,
            dll_path,
        })
    }

    fn with_handle<R>(&self, f: impl FnOnce(*mut c_void) -> R) -> Option<R> {
        let h = self.handle.lock().unwrap().0;
        if h.is_null() {
            None
        } else {
            Some(f(h))
        }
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

    /// Absolute screen coordinates, physical pixels — see commands.rs for
    /// how the frontend computes these from the tile's DOM rect plus the
    /// main window's screen position.
    pub fn set_bounds(&self, x: i32, y: i32, w: i32, h: i32) {
        eprintln!("[mpv_gpu] set_bounds x={x} y={y} w={w} h={h}");
        if let Some(handle) = *self.overlay.lock().unwrap() {
            crate::overlay::set_window_bounds(handle, x, y, w, h);
        }
    }

    pub fn quit(&self) {
        self.running.store(false, Ordering::Relaxed);
    }
}

impl Drop for MpvGpuInstance {
    fn drop(&mut self) {
        self.quit();
    }
}
