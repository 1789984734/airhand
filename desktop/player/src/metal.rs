//! AppKit owns layout; a single Metal worker consumes the latest decoded frame.

use crate::{Frame, Pixels, macos::GpuFrame, redisplay::Inbox};
use anyhow::{Context, Result};
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::Arc;
use std::time::Instant;

unsafe extern "C" {
    fn ah_player_metal_open(parent: *mut c_void) -> *mut c_void;
    fn ah_player_metal_retain(surface: *mut c_void) -> *mut c_void;
    fn ah_player_metal_place(surface: *mut c_void, x: i32, y: i32, width: u32, height: u32) -> u64;
    fn ah_player_metal_overlay(surface: *mut c_void, rects: *const i32, count: usize) -> bool;
    fn ah_player_metal_hide(surface: *mut c_void);
    fn ah_player_metal_prepare(surface: *mut c_void, shader: *const u8, len: usize) -> bool;
    fn ah_player_metal_draw(
        surface: *mut c_void,
        generation: u64,
        width: u32,
        height: u32,
        rgba: *const u8,
    ) -> bool;
    fn ah_player_metal_draw_nv12(
        surface: *mut c_void,
        generation: u64,
        image: *const GpuFrame,
    ) -> bool;
    fn ah_player_metal_close(surface: *mut c_void);
}

/// A decoder-side handle. Clones never retain the view or the Metal resources.
#[derive(Clone)]
pub struct Sink(Arc<Inbox>);

impl Sink {
    /// Replace any waiting frame, or give the original frame back to the UI
    /// fallback. In particular, layout needs the first picture's dimensions
    /// before it can place the layer, even if Metal is already prepared.
    pub fn submit(&self, frame: Frame) -> Result<(), Frame> {
        let (width, height) = (frame.width, frame.height);
        if !frame.active() || !crate::valid_size(width, height) {
            return Err(frame);
        }
        let valid = match &frame.pixels {
            Pixels::Cpu(bytes) => bytes.len() == (width * height * 4) as usize,
            Pixels::Gpu(image) => image.size() == (width, height),
        };
        if !valid {
            return Err(frame);
        }
        self.0.submit(frame)
    }
}

/// The non-Send view attachment, owned and dropped on the AppKit main thread.
pub struct Presenter {
    surface: NonNull<c_void>,
    inbox: Arc<Inbox>,
}

impl Presenter {
    /// # Safety
    /// Call on the AppKit main thread with a live, layer-backed NSView pointer.
    /// The native attachment keeps only a weak reference to the view.
    pub unsafe fn new(parent: isize) -> Result<Self> {
        // SAFETY: The caller supplies the NSView; open returns a retained handle.
        let surface = NonNull::new(unsafe { ah_player_metal_open(parent as *mut c_void) })
            .context("cannot attach Metal to the content view")?;
        let presenter = Self {
            surface,
            inbox: Arc::default(),
        };
        // SAFETY: The worker needs its own +1 until any in-flight draw finishes.
        let worker = Worker {
            surface: NonNull::new(unsafe { ah_player_metal_retain(surface.as_ptr()) })
                .context("cannot retain Metal surface")?,
            inbox: presenter.inbox.clone(),
        };
        std::thread::Builder::new()
            .name("airhand-metal".into())
            .spawn(move || worker.run())?;
        Ok(presenter)
    }

    /// Set the video rectangle in backing pixels from the view's top-left.
    pub fn place(&mut self, x: i32, y: i32, width: u32, height: u32) -> Result<()> {
        if width == 0 || height == 0 {
            self.hide();
            return Ok(());
        }
        // SAFETY: Presenter holds the main-thread reference for this call.
        let generation =
            unsafe { ah_player_metal_place(self.surface.as_ptr(), x, y, width, height) };
        if !self.inbox.set_generation(generation) {
            self.hide();
            anyhow::bail!("Metal surface unavailable");
        }
        Ok(())
    }

    pub fn overlay(
        &mut self,
        mask: crate::overlay::Cutouts,
        _notify: Option<crate::overlay::Notify>,
    ) -> Result<()> {
        let mut rects = [[0i32; 5]; 3];
        let mut count = 0;
        for m in mask.iter() {
            let [x, y, w, h] = m.rect;
            rects[count] = [x, y, w, h, m.radius];
            count += 1;
        }
        // SAFETY: a synchronous main-thread call; each rect has five i32s.
        if !unsafe { ah_player_metal_overlay(self.surface.as_ptr(), rects.as_ptr().cast(), count) }
        {
            anyhow::bail!("Metal overlay surface unavailable");
        }
        Ok(())
    }

    pub fn hide(&mut self) {
        self.inbox.set_generation(0);
        // SAFETY: Only the main-thread owner changes the layer hierarchy.
        unsafe { ah_player_metal_hide(self.surface.as_ptr()) };
    }

    pub fn sink(&self) -> Sink {
        Sink(self.inbox.clone())
    }
}

impl Drop for Presenter {
    fn drop(&mut self) {
        self.inbox.close();
        // SAFETY: Detach synchronously, without joining a potentially blocked GPU.
        unsafe { ah_player_metal_close(self.surface.as_ptr()) };
    }
}

struct Worker {
    surface: NonNull<c_void>,
    inbox: Arc<Inbox>,
}

// SAFETY: Only this worker uses the queue, pipelines and texture cache. The
// bridge confines NSView and layer-tree changes to the main thread.
unsafe impl Send for Worker {}

impl Worker {
    fn run(self) {
        let shader = include_bytes!("metal/video.metal");
        let surface = self.surface.as_ptr();
        // SAFETY: The worker holds a +1 reference and shader is static.
        if !unsafe { ah_player_metal_prepare(surface, shader.as_ptr(), shader.len()) } {
            return;
        }
        self.inbox.ready();
        while let Some((generation, mut picture)) = self.inbox.recv() {
            if !picture.active() {
                continue;
            }
            let frame = &mut picture.frame;
            let start = Instant::now();
            // SAFETY: submit validated the dimensions. The bridge waits for
            // GPU completion before returning, so both the pixel buffer and
            // its CVMetalTexture views stay alive until the last GPU read.
            let drawn = unsafe {
                match &frame.pixels {
                    Pixels::Gpu(image) => ah_player_metal_draw_nv12(surface, generation, image),
                    Pixels::Cpu(bytes) => ah_player_metal_draw(
                        surface,
                        generation,
                        frame.width,
                        frame.height,
                        bytes.as_ptr(),
                    ),
                }
            };
            let end = Instant::now();
            if !drawn {
                self.inbox.close();
                picture.failed();
                break;
            }
            if let Some(ticket) = frame.ticket.take() {
                ticket.presented(start, start, end, frame.is_gpu());
            }
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        // On rendering failure, expose the UI fallback even without another layout.
        self.inbox.close();
        // SAFETY: Consume the worker's reference; detach is dispatched to AppKit.
        unsafe { ah_player_metal_close(self.surface.as_ptr()) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(red: u8) -> Frame {
        Frame::rgba(1, 1, vec![red, 0, 0, 255])
    }

    #[test]
    fn first_picture_bootstraps_layout_even_if_metal_is_already_ready() {
        fn check_sink<T: Send + Sync + Clone>() {}
        check_sink::<Sink>();
        let sink = Sink(Arc::default());
        sink.0.ready();
        let first = sink.submit(frame(1)).unwrap_err();
        assert_eq!((first.width, first.height), (1, 1));
        assert_eq!(first.into_rgba().unwrap(), [1, 0, 0, 255]);
        assert!(sink.0.set_generation(1));
        assert!(sink.submit(frame(2)).is_ok());
    }

    #[test]
    fn malformed_frames_never_reach_metal() {
        let sink = Sink(Arc::default());
        sink.0.ready();
        assert!(sink.0.set_generation(1));
        assert!(sink.submit(Frame::rgba(1, 1, vec![1, 0, 0])).is_err());
        let mut oversized = frame(2);
        oversized.width = u32::MAX;
        oversized.height = u32::MAX;
        assert!(sink.submit(oversized).is_err());
    }
}
