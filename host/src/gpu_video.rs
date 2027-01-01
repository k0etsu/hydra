//! The GPU renderer: mpv decodes and draws on the GPU, and the result is a
//! layer of the window right below the page, which is see-through where the
//! video goes (host.rs). No window per tile to keep in place, and no frames
//! sent through the page.
//!
//! mpv can draw into someone else's texture only with OpenGL, while Windows
//! composes the window with Direct3D 11. The WGL_NV_DX_interop2 extension
//! (which NVIDIA, AMD and Intel all have) shares one texture between the two:
//! mpv draws into it, and it's then copied to the layer's swap chain.
//!
//! All of this runs on the player's own thread, except for the layer itself,
//! which belongs to the window's thread (host::submit_dcomp_task).

use std::ffi::c_void;
use std::os::raw::{c_char, c_int};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use windows::core::Interface;
use windows::Win32::Foundation::{HANDLE, HMODULE};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Multithread, ID3D11Texture2D,
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
    D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
};
use windows::Win32::Graphics::DirectComposition::IDCompositionVisual;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGIAdapter, IDXGIAdapter3, IDXGIDevice, IDXGIFactory2, IDXGISwapChain1, DXGI_MEMORY_SEGMENT_GROUP_LOCAL,
    DXGI_PRESENT, DXGI_QUERY_VIDEO_MEMORY_INFO, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG,
    DXGI_SWAP_EFFECT_FLIP_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT,
};

use crate::angle::{self, AngleContext};
use crate::ipc::Bridge;
use crate::gl::{self, GlContext};
use crate::host;
use crate::mpv::{
    RenderParam, Renderer, RENDER_PARAM_API_TYPE, RENDER_PARAM_OPENGL_FBO, RENDER_PARAM_OPENGL_INIT_PARAMS,
};
use crate::player::{self, hwdec_option, Player, PlayerThread, Video};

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

// ─── The player ─────────────────────────────────────────────────────────────

/// mpv_opengl_init_params
#[repr(C)]
struct OpenGlInitParams {
    get_proc_address: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void,
    get_proc_address_ctx: *mut c_void,
}

/// mpv_opengl_fbo
#[repr(C)]
struct OpenGlFbo {
    fbo: c_int,
    w: c_int,
    h: c_int,
    internal_format: c_int,
}

#[derive(Clone)]
pub struct GpuVideo {
    layer: usize,
    /// The size asked for last, until the player's thread gets to it.
    new_size: Arc<Mutex<Option<(i32, i32)>>>,
}

impl GpuVideo {
    /// Nothing is visible until the first set_bounds.
    pub fn start(dll: &Path, bridge: &Bridge, events: u32) -> Result<Player, String> {
        static NEXT_LAYER: AtomicUsize = AtomicUsize::new(1);
        let video = GpuVideo { layer: NEXT_LAYER.fetch_add(1, Ordering::Relaxed), new_size: Arc::default() };
        let worker = video.clone();
        player::spawn(dll, bridge, events, Video::Gpu(video), move |thread| worker.run(thread))
    }

    /// In pixels from the top left of the window's content. The position
    /// changes right away, the size with the next frame.
    pub fn set_bounds(&self, x: i32, y: i32, w: i32, h: i32) {
        Layer::move_to(self.layer, x, y);
        *self.new_size.lock().unwrap() = Some((w.max(1), h.max(1)));
    }

    fn run(&self, thread: &PlayerThread) -> Result<(), String> {
        let (device, context) = create_device()?;
        let adapter = adapter_of(&device)?;
        // A decoder picked in Settings goes for every tile, past the budget.
        let chosen = player::chosen_hwdec();
        let nvdec = if chosen.is_none() { NvdecSlot::take(&adapter) } else { None };
        let uses_nvdec = |hwdec: &str| hwdec.split(',').any(|d| d == "nvdec");
        let wants_nvdec = chosen.as_deref().map_or(nvdec.is_some(), uses_nvdec);
        // Without nvdec: ANGLE, where d3d11va hands its frames over directly,
        // if Settings ask for it, else a copy.
        if !wants_nvdec && crate::data::angle() {
            match AngleContext::new(&device)
                .and_then(|angle| AngleSurface::new(angle, device.clone(), context.clone(), &adapter))
            {
                Ok(mut surface) => {
                    let init = OpenGlInitParams {
                        get_proc_address: angle::get_proc_address,
                        get_proc_address_ctx: surface.angle.proc_ctx(),
                    };
                    let hwdec = hwdec_option("d3d11va,d3d11va-copy");
                    return self.play(thread, &mut surface, &hwdec, "auto", init);
                }
                Err(e) => crate::log!("[gpu_video] ANGLE didn't start ({e}); OpenGL with d3d11va-copy instead"),
            }
        }
        // Taken down in reverse order: mpv goes before what it draws with.
        let gl = GlContext::new()?;
        let mut surface = Surface::new(&gl, device, context, &adapter)?;
        let hwdec = hwdec_option(if nvdec.is_some() { "nvdec,d3d11va-copy" } else { "d3d11va-copy" });
        // Which ways of handing decoded frames to OpenGL mpv sets up. For
        // nvdec that means loading CUDA, whether or not it ends up used.
        let interop = if uses_nvdec(&hwdec) { "cuda" } else { "no" };
        let init =
            OpenGlInitParams { get_proc_address: gl::get_proc_address, get_proc_address_ctx: gl.opengl32.0 };
        self.play(thread, &mut surface, &hwdec, interop, init)
    }

    /// mpv decoding with `hwdec` and drawing into `surface` until the tile
    /// goes.
    fn play(
        &self,
        thread: &PlayerThread,
        surface: &mut impl Target,
        hwdec: &str,
        interop: &str,
        init: OpenGlInitParams,
    ) -> Result<(), String> {
        let _layer = Layer::new(self.layer, surface.swap_chain());
        let mpv = thread.create_mpv(&[("hwdec", hwdec), ("gpu-hwdec-interop", interop)])?;
        let renderer = Renderer::new(
            &mpv,
            &[
                RenderParam::new(RENDER_PARAM_API_TYPE, c"opengl".as_ptr()),
                RenderParam::new(RENDER_PARAM_OPENGL_INIT_PARAMS, &init),
            ],
        )?;
        let mut events = thread.ready(&mpv);

        while thread.running() {
            events.pump(&mpv);

            // A new size is drawn even without a new frame: a paused video
            // would otherwise keep its old picture, stretched.
            let new_size = self.new_size.lock().unwrap().take().filter(|&size| size != surface.size());
            if let Some(size) = new_size {
                if let Err(e) = surface.resize(size) {
                    events.fail();
                    return Err(e);
                }
            }
            if events.loaded && (renderer.has_frame() || new_size.is_some()) {
                surface.draw(|fbo, (w, h)| {
                    let fbo = OpenGlFbo { fbo: fbo as c_int, w, h, internal_format: 0 };
                    renderer.draw(&[RenderParam::new(RENDER_PARAM_OPENGL_FBO, &fbo)]);
                    renderer.report_swap();
                });
            }
            std::thread::sleep(Duration::from_millis(8));
        }
        Ok(())
    }
}

// ─── The layer in the window ────────────────────────────────────────────────

// Only the window's thread touches the layers themselves; everyone else goes
// by their number.
thread_local! {
    static VISUALS: std::cell::RefCell<std::collections::HashMap<usize, IDCompositionVisual>> =
        std::cell::RefCell::default();
}

/// A player's layer, removed when dropped.
struct Layer(usize);

impl Layer {
    fn new(key: usize, swap_chain: &IDXGISwapChain1) -> Self {
        let content = swap_chain.clone();
        host::submit_dcomp_task(move |device, root, page| match unsafe { device.CreateVisual() } {
            Ok(visual) => unsafe {
                let _ = visual.SetContent(&content);
                // Right below the page. Without naming a layer to go below,
                // the position isn't reliable.
                let _ = root.AddVisual(&visual, false, page);
                let _ = device.Commit();
                VISUALS.with_borrow_mut(|v| v.insert(key, visual));
            },
            Err(e) => crate::log!("[gpu_video] CreateVisual failed: {e}"),
        });
        Layer(key)
    }

    fn move_to(key: usize, x: i32, y: i32) {
        host::submit_dcomp_task(move |device, _root, _page| {
            VISUALS.with_borrow(|v| {
                if let Some(visual) = v.get(&key) {
                    unsafe {
                        let _ = visual.SetOffsetX2(x as f32);
                        let _ = visual.SetOffsetY2(y as f32);
                        let _ = device.Commit();
                    }
                }
            });
        });
    }
}

impl Drop for Layer {
    fn drop(&mut self) {
        let key = self.0;
        host::submit_dcomp_task(move |device, root, _page| {
            if let Some(visual) = VISUALS.with_borrow_mut(|v| v.remove(&key)) {
                unsafe {
                    let _ = root.RemoveVisual(&visual);
                    let _ = device.Commit();
                }
            }
        });
    }
}

// ─── What mpv draws into ────────────────────────────────────────────────────

/// What a tile's mpv draws into (OpenGL's framebuffer `fbo`), and the swap
/// chain of its layer that it's shown with.
trait Target {
    fn swap_chain(&self) -> &IDXGISwapChain1;
    fn size(&self) -> (i32, i32);
    fn resize(&mut self, size: (i32, i32)) -> Result<(), String>;
    /// Has `render` draw into the framebuffer it's given, and shows that.
    fn draw(&self, render: impl FnOnce(u32, (i32, i32)));
}

/// The tile's own Direct3D device: its layer's swap chain, and the decoder's
/// with ANGLE. Video support is only needed for that; cards without it
/// still get one.
fn create_device() -> Result<(ID3D11Device, ID3D11DeviceContext), String> {
    let create = |flags| unsafe {
        let (mut device, mut context) = (None, None);
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            flags,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )
        .map(|()| (device.unwrap(), context.unwrap()))
    };
    create(D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT)
        .or_else(|_| create(D3D11_CREATE_DEVICE_BGRA_SUPPORT))
        .map_err(|e| format!("D3D11CreateDevice failed: {e}"))
}

fn adapter_of(device: &ID3D11Device) -> Result<IDXGIAdapter, String> {
    let dxgi: IDXGIDevice = device.cast().map_err(|e| format!("cast to IDXGIDevice failed: {e}"))?;
    unsafe { dxgi.GetAdapter() }.map_err(|e| format!("GetAdapter failed: {e}"))
}

fn composition_swap_chain(device: &ID3D11Device, adapter: &IDXGIAdapter) -> Result<IDXGISwapChain1, String> {
    unsafe {
        let factory: IDXGIFactory2 = adapter.GetParent().map_err(|e| format!("GetParent (factory) failed: {e}"))?;
        factory
            .CreateSwapChainForComposition(
                device,
                &DXGI_SWAP_CHAIN_DESC1 {
                    Width: 1,
                    Height: 1,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                    BufferCount: 2,
                    Scaling: DXGI_SCALING_STRETCH,
                    SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                    AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                    ..Default::default()
                },
                None,
            )
            .map_err(|e| format!("CreateSwapChainForComposition failed: {e}"))
    }
}

/// A texture of the swap chain's size for mpv to draw into, then copied into
/// the swap chain.
fn render_texture(device: &ID3D11Device, (w, h): (i32, i32)) -> Result<ID3D11Texture2D, String> {
    let mut texture = None;
    unsafe {
        device.CreateTexture2D(
            &D3D11_TEXTURE2D_DESC {
                Width: w as u32,
                Height: h as u32,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
                ..Default::default()
            },
            None,
            Some(&mut texture),
        )
    }
    .map_err(|e| format!("CreateTexture2D failed: {e}"))?;
    Ok(texture.unwrap())
}

/// Regular OpenGL: the layer's swap chain, and the texture shared between
/// Direct3D and OpenGL that's copied into it.
struct Surface<'a> {
    gl: &'a GlContext,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    swap_chain: IDXGISwapChain1,
    /// The Direct3D device, as OpenGL knows it.
    dx_device: HANDLE,
    fbo: u32,
    target: Option<SharedTexture>,
    size: (i32, i32),
}

/// Has the swap chain's size, so it's made anew for every resize.
struct SharedTexture {
    texture: ID3D11Texture2D,
    gl_texture: u32,
    object: HANDLE,
}

impl<'a> Surface<'a> {
    fn new(
        gl: &'a GlContext,
        device: ID3D11Device,
        context: ID3D11DeviceContext,
        adapter: &IDXGIAdapter,
    ) -> Result<Self, String> {
        let swap_chain = composition_swap_chain(&device, adapter)?;
        unsafe {
            let dx_device = (gl.fns.dx_open_device)(device.as_raw());
            if dx_device.is_invalid() {
                return Err("wglDXOpenDeviceNV failed".into());
            }
            let mut fbo = 0;
            (gl.fns.gen_framebuffers)(1, &mut fbo);
            let size = (1, 1);
            let mut surface = Surface { gl, device, context, swap_chain, dx_device, fbo, target: None, size };
            surface.target = Some(surface.share_texture(size)?);
            Ok(surface)
        }
    }

    /// Makes a texture and attaches it to the framebuffer.
    fn share_texture(&self, size: (i32, i32)) -> Result<SharedTexture, String> {
        let fns = &self.gl.fns;
        let texture = render_texture(&self.device, size)?;
        unsafe {
            let mut gl_texture = 0;
            (fns.gen_textures)(1, &mut gl_texture);
            let object = (fns.dx_register_object)(
                self.dx_device,
                texture.as_raw(),
                gl_texture,
                gl::TEXTURE_2D,
                gl::WGL_ACCESS_WRITE_DISCARD_NV,
            );
            if object.is_invalid() {
                (fns.delete_textures)(1, &gl_texture);
                return Err("wglDXRegisterObjectNV failed".into());
            }

            // OpenGL can use the texture only while it's locked, even just to
            // attach it: the framebuffer would count as unsupported.
            (fns.bind_framebuffer)(gl::FRAMEBUFFER, self.fbo);
            let locked = (fns.dx_lock_objects)(self.dx_device, 1, &object);
            (fns.framebuffer_texture_2d)(gl::FRAMEBUFFER, gl::COLOR_ATTACHMENT0, gl::TEXTURE_2D, gl_texture, 0);
            let status = (fns.check_framebuffer_status)(gl::FRAMEBUFFER);
            if locked != 0 {
                (fns.dx_unlock_objects)(self.dx_device, 1, &object);
            }
            if status != gl::FRAMEBUFFER_COMPLETE {
                (fns.dx_unregister_object)(self.dx_device, object);
                (fns.delete_textures)(1, &gl_texture);
                return Err(format!("incomplete framebuffer: 0x{status:x}"));
            }
            Ok(SharedTexture { texture, gl_texture, object })
        }
    }

    fn release_target(&mut self) {
        if let Some(target) = self.target.take() {
            unsafe {
                (self.gl.fns.dx_unregister_object)(self.dx_device, target.object);
                (self.gl.fns.delete_textures)(1, &target.gl_texture);
            }
        }
    }
}

impl Target for Surface<'_> {
    fn swap_chain(&self) -> &IDXGISwapChain1 {
        &self.swap_chain
    }

    fn size(&self) -> (i32, i32) {
        self.size
    }

    fn resize(&mut self, size: (i32, i32)) -> Result<(), String> {
        self.release_target();
        unsafe {
            // Nothing may still refer to the old buffers.
            self.context.ClearState();
            self.context.Flush();
        }
        resize_buffers(&self.swap_chain, size)?;
        self.target = Some(self.share_texture(size)?);
        self.size = size;
        Ok(())
    }

    fn draw(&self, render: impl FnOnce(u32, (i32, i32))) {
        let Some(target) = &self.target else { return };
        let fns = &self.gl.fns;
        unsafe {
            (fns.dx_lock_objects)(self.dx_device, 1, &target.object);
            render(self.fbo, self.size);
            (fns.dx_unlock_objects)(self.dx_device, 1, &target.object);
        }
        present(&self.swap_chain, &self.context, &target.texture);
    }
}

fn resize_buffers(swap_chain: &IDXGISwapChain1, (w, h): (i32, i32)) -> Result<(), String> {
    unsafe { swap_chain.ResizeBuffers(2, w as u32, h as u32, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SWAP_CHAIN_FLAG(0)) }
        .map_err(|e| format!("ResizeBuffers({w}x{h}) failed: {e}"))
}

/// Copies what was drawn into the swap chain, and shows it.
fn present(swap_chain: &IDXGISwapChain1, context: &ID3D11DeviceContext, texture: &ID3D11Texture2D) {
    unsafe {
        if let Ok(buffer) = swap_chain.GetBuffer::<ID3D11Texture2D>(0) {
            context.CopyResource(&buffer, texture);
        }
        let _ = swap_chain.Present(1, DXGI_PRESENT(0));
    }
}

/// ANGLE: draws with Direct3D into a texture of the tile's own device, which
/// is copied into the layer's swap chain. The decoder shares the device.
struct AngleSurface {
    // Before the device: ANGLE is still using it.
    angle: AngleContext,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    swap_chain: IDXGISwapChain1,
    texture: ID3D11Texture2D,
    size: (i32, i32),
}

impl AngleSurface {
    fn new(
        mut angle: AngleContext,
        device: ID3D11Device,
        context: ID3D11DeviceContext,
        adapter: &IDXGIAdapter,
    ) -> Result<Self, String> {
        // The decoder works on the device from threads of its own.
        if let Ok(multithread) = device.cast::<ID3D11Multithread>() {
            let _ = unsafe { multithread.SetMultithreadProtected(true) };
        }
        let swap_chain = composition_swap_chain(&device, adapter)?;
        let size = (1, 1);
        let texture = render_texture(&device, size)?;
        angle.set_target(&texture, size)?;
        Ok(AngleSurface { angle, device, context, swap_chain, texture, size })
    }
}

impl Target for AngleSurface {
    fn swap_chain(&self) -> &IDXGISwapChain1 {
        &self.swap_chain
    }

    fn size(&self) -> (i32, i32) {
        self.size
    }

    // No ClearState here: ANGLE keeps track of what it set on the device,
    // and draws only into its own texture.
    fn resize(&mut self, size: (i32, i32)) -> Result<(), String> {
        self.angle.flush();
        resize_buffers(&self.swap_chain, size)?;
        let texture = render_texture(&self.device, size)?;
        self.angle.set_target(&texture, size)?;
        self.texture = texture;
        self.size = size;
        Ok(())
    }

    fn draw(&self, render: impl FnOnce(u32, (i32, i32))) {
        render(0, self.size);
        self.angle.flush();
        present(&self.swap_chain, &self.context, &self.texture);
    }
}

impl Drop for Surface<'_> {
    fn drop(&mut self) {
        self.release_target();
        unsafe {
            (self.gl.fns.dx_close_device)(self.dx_device);
            (self.gl.fns.delete_framebuffers)(1, &self.fbo);
        }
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
