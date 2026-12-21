//! The software renderer: mpv draws into memory and every frame goes to the
//! page, which paints it on a canvas (Tile.vue). Much more work than the GPU
//! renderer (gpu_video.rs), but it asks nothing of the graphics driver.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine;

use crate::bridge::Bridge;
use crate::mpv::{
    RenderParam, Renderer, RENDER_PARAM_API_TYPE, RENDER_PARAM_SW_FORMAT, RENDER_PARAM_SW_POINTER,
    RENDER_PARAM_SW_SIZE, RENDER_PARAM_SW_STRIDE,
};
use crate::player::{self, hwdec_option, Player, PlayerThread, Video};

/// After this long, a frame the page never confirmed counts as lost: big
/// messages to it have been seen to get dropped.
const LOST_AFTER: Duration = Duration::from_millis(750);

#[derive(Clone)]
pub struct SwVideo {
    size: Arc<Mutex<(u32, u32)>>,
    /// The page is still busy with the last frame. The next one waits.
    pending: Arc<AtomicBool>,
}

impl SwVideo {
    pub fn start(dll: &Path, bridge: &Bridge, frames: u32, events: u32) -> Result<Player, String> {
        let video = SwVideo { size: Arc::new(Mutex::new((1, 1))), pending: Arc::default() };
        let worker = video.clone();
        player::spawn(dll, bridge, events, Video::Sw(video), move |thread| worker.run(thread, frames))
    }

    pub fn set_size(&self, width: u32, height: u32) {
        *self.size.lock().unwrap() = (width.max(1), height.max(1));
    }

    /// The page has painted the last frame.
    pub fn frame_consumed(&self) {
        self.pending.store(false, Ordering::Relaxed);
    }

    fn run(&self, thread: &PlayerThread, frames: u32) -> Result<(), String> {
        // Decoders that copy frames back to regular memory, where this draws.
        // First the one every modern GPU has: nvdec-copy takes a little less
        // CPU, but four times the video memory (see gpu_video.rs).
        let hwdec = hwdec_option("d3d11va-copy,nvdec-copy,dxva2-copy");
        let mpv = thread.create_mpv(&[("hwdec", &hwdec)])?;
        let renderer = Renderer::new(&mpv, &[RenderParam::new(RENDER_PARAM_API_TYPE, c"sw".as_ptr())])?;
        let mut events = thread.ready(&mpv);
        let mut pixels: Vec<u8> = Vec::new();
        let mut sent = Instant::now();

        while thread.running() {
            events.pump(&mpv);
            let busy = self.pending.load(Ordering::Relaxed) && sent.elapsed() < LOST_AFTER;
            if events.loaded && renderer.has_frame() && !busy {
                let (width, height) = *self.size.lock().unwrap();
                let stride = width as usize * 4;
                pixels.resize(stride * height as usize, 0);
                let drawn = renderer.draw(&[
                    RenderParam::new(RENDER_PARAM_SW_SIZE, &[width as i32, height as i32]),
                    RenderParam::new(RENDER_PARAM_SW_FORMAT, c"rgba".as_ptr()),
                    RenderParam::new(RENDER_PARAM_SW_STRIDE, &stride),
                    RenderParam::new(RENDER_PARAM_SW_POINTER, pixels.as_mut_ptr()),
                ]);
                if drawn {
                    renderer.report_swap();
                    self.pending.store(true, Ordering::Relaxed);
                    sent = Instant::now();
                    // Base64, as messages to the page are JSON. Compressing
                    // frames as JPEG took more CPU than it saved.
                    let data = base64::engine::general_purpose::STANDARD.encode(&pixels);
                    thread.send(frames, serde_json::json!({ "width": width, "height": height, "data": data }));
                }
            }
            std::thread::sleep(Duration::from_millis(8));
        }
        Ok(())
    }
}
