//! Optional consumers of the same decoded frame. Normal playback goes
//! straight to the native sink without GPU readback or a frame copy.
use super::{Frame, Media, RenderImage, SessionUpdate, Updates};
use airhand_host::runtime::screen::Screen;
use airhand_proto::session::CameraState;
use std::sync::{Arc, Mutex, Weak};
use tokio::sync::watch;

type Image = Option<Arc<RenderImage>>;

/// The single pop-out window for one display owns the subscription.
pub struct Mirror {
    pub rx: watch::Receiver<Image>,
    feed: Weak<Feed>,
}

impl Drop for Mirror {
    fn drop(&mut self) {
        // A task awaiting changed() may have cloned rx. Only the window's
        // Mirror owns the lease; task cleanup must not keep video running.
        if let Some(feed) = self.feed.upgrade()
            && feed.mirror.lock().unwrap().take().is_some()
        {
            feed.changed(false);
        }
    }
}

/// Scoped to a single assignment of a stream number. Retiring the decoder
/// closes the pop-out and unplugs the virtual screen. A reused stream
/// can never feed a window or recording opened for the previous display.
pub(super) struct Feed {
    stream: u8,
    updates: Updates,
    mirror: Mutex<Option<Arc<watch::Sender<Image>>>>,
    screen: Mutex<Option<Screen>>,
}

impl Feed {
    pub(super) fn new(stream: u8, updates: Updates) -> Arc<Self> {
        Arc::new(Self {
            stream,
            updates,
            mirror: Mutex::default(),
            screen: Mutex::default(),
        })
    }

    fn changed(&self, joined: bool) {
        let _ = self.updates.post(SessionUpdate::OutputChanged {
            stream: self.stream,
            joined,
        });
    }

    fn mirror(self: &Arc<Self>) -> Option<Mirror> {
        let mut slot = self.mirror.lock().unwrap();
        if slot.is_some() {
            return None;
        }
        let (tx, rx) = watch::channel(None);
        *slot = Some(Arc::new(tx));
        drop(slot);
        self.changed(true);
        Some(Mirror {
            rx,
            feed: Arc::downgrade(self),
        })
    }

    fn has_output(&self) -> bool {
        self.mirror.lock().unwrap().is_some() || self.screen.lock().unwrap().is_some()
    }

    pub(super) fn retire(&self) {
        // A decode or readback already in progress may still hold a strong
        // reference. Window lifetime must not depend on its completion.
        let mirror = self.mirror.lock().unwrap().take();
        let screen = self.screen.lock().unwrap().take();
        if mirror.is_some() || screen.is_some() {
            self.changed(false);
        }
    }

    fn copy(&self, frame: &Frame) {
        // Do not retain a window's sender across a potentially slow GPU
        // readback. Retirement closes watchers even during that operation.
        let mirror = self.mirror.lock().unwrap().as_ref().map(Arc::downgrade);
        let screen = self.screen.lock().unwrap().as_ref().is_some_and(|s| {
            matches!(
                s.state(),
                CameraState::Available | CameraState::Ready | CameraState::Streaming
            )
        });
        if mirror.is_none() && !screen {
            return;
        }
        let (w, h) = (frame.width, frame.height);
        let Ok(rgba) = frame.snapshot_rgba() else {
            tracing::warn!("secondary output readback failed");
            return;
        };
        if screen {
            let submit = |pixels| {
                if let Some(s) = self.screen.lock().unwrap().as_ref() {
                    s.submit(w, h, pixels);
                }
            };
            if mirror.is_none() {
                return submit(rgba);
            }
            submit(rgba.clone());
        }
        if let Some(tx) = mirror
            && let Some(image) = image::RgbaImage::from_raw(w, h, rgba)
        {
            let image = crate::ui::render_image(image);
            if let Some(tx) = tx.upgrade() {
                tx.send_replace(Some(image));
            }
        }
    }

    pub(super) fn presenter<F: Fn(Frame) + Send + 'static>(
        self: &Arc<Self>,
        present: F,
    ) -> impl FnMut(Frame) + Send + 'static + use<F> {
        // Move the sink once, on the first mirror or OBS readback. Keeping a
        // single writer prevents a slow copy from overtaking a newer frame.
        let (latest, rx) = async_channel::bounded(1);
        let mut direct = Some((present, rx));
        let target = Arc::downgrade(self);
        move |frame: Frame| {
            let Some(feed) = target.upgrade() else { return };
            if let Some((present, _)) = &direct
                && !feed.has_output()
            {
                return present(frame);
            }
            if let Some((present, rx)) = direct.take() {
                let target = target.clone();
                if let Err(error) = airhand_player::spawn_presenter(feed.stream, move || {
                    while let Ok(frame) = rx.recv_blocking() {
                        let Some(feed) = target.upgrade() else { break };
                        feed.copy(&frame);
                        present(frame);
                    }
                }) {
                    feed.updates.close(super::SessionEvent::Closed {
                        reason: super::Problem::failed(error),
                        recovery: super::Retry::Stop,
                    });
                    return;
                }
            }
            // Never block the decoder or accumulate pictures during readback.
            let _ = latest.force_send(frame);
        }
    }
}

impl Media {
    fn screen_feed(&self) -> Option<Arc<Feed>> {
        Some(self.video[0].lock().unwrap().as_ref()?.feed.clone())
    }

    pub fn mirror(&self, stream: u8) -> Option<Mirror> {
        self.video
            .get(stream as usize)?
            .lock()
            .unwrap()
            .as_ref()?
            .feed
            .mirror()
    }

    pub fn has_output(&self) -> bool {
        self.video.iter().any(|s| {
            s.lock()
                .unwrap()
                .as_ref()
                .is_some_and(|slot| slot.feed.has_output())
        })
    }

    pub fn screen_state(&self) -> Option<CameraState> {
        Some(self.screen_feed()?.screen.lock().unwrap().as_ref()?.state())
    }

    pub fn screen(&self, size: Option<(u32, u32)>) -> anyhow::Result<()> {
        let feed = self
            .screen_feed()
            .ok_or_else(|| anyhow::anyhow!("no active video"))?;
        let next = size.map(|(w, h)| Screen::start(w, h)).transpose()?;
        *feed.screen.lock().unwrap() = next;
        feed.changed(size.is_some());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::mpsc, time::Duration};

    #[test]
    fn popout_owns_the_subscription_even_when_a_task_clones_the_receiver() {
        let (tx, _inbox) = Updates::channel(8);
        let feed = Feed::new(0, tx);
        assert!(!feed.has_output());
        let window = feed.mirror().unwrap();
        assert!(feed.has_output());
        assert!(feed.mirror().is_none());
        let waiter = window.rx.clone();
        drop(window);
        assert!(waiter.is_closed());
        assert!(!feed.has_output());

        let reopened = feed.mirror().unwrap();
        let pending = Arc::downgrade(feed.mirror.lock().unwrap().as_ref().unwrap());
        feed.retire();
        assert!(pending.upgrade().is_none());
        assert!(!feed.has_output());
        assert!(reopened.rx.is_closed());
    }

    #[test]
    fn playback_is_direct_until_a_secondary_output_needs_readback() {
        let (tx, _inbox) = Updates::channel(8);
        let feed = Feed::new(0, tx);
        let (sent, rx) = mpsc::channel();
        let (resume, paused) = mpsc::channel();
        let timeout = Duration::from_secs(3);
        let mut present = feed.presenter(move |frame| {
            let value = frame.into_rgba().unwrap()[0];
            sent.send((value, std::thread::current().id())).unwrap();
            if value == 1 {
                paused.recv_timeout(timeout).unwrap();
            }
        });
        let frame = |n| Frame::from_rgba(2, 2, vec![n; 16]).unwrap();
        let caller = std::thread::current().id();
        present(frame(0));
        assert_eq!(rx.try_recv().unwrap(), (0, caller));

        let mirror = feed.mirror().unwrap();
        present(frame(1));
        let (value, worker) = rx.recv_timeout(timeout).unwrap();
        assert_eq!(value, 1);
        assert_ne!(worker, caller);
        for n in 2..=120 {
            present(frame(n));
        }
        drop(mirror);
        present(frame(121));
        resume.send(()).unwrap();
        assert_eq!(rx.recv_timeout(timeout).unwrap(), (121, worker));
        drop(present);
        assert_eq!(
            rx.recv_timeout(timeout),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );
    }

    #[test]
    fn popout_receives_each_frame_without_replaying_it_to_the_main_sink() {
        let (tx, _inbox) = Updates::channel(8);
        let feed = Feed::new(0, tx);
        let mut window = feed.mirror().unwrap();
        let (sent, rx) = mpsc::channel();
        let mut present = feed.presenter(move |frame| {
            sent.send(frame.into_rgba().unwrap()[0]).unwrap();
        });
        for value in [12, 34] {
            present(Frame::from_rgba(8, 8, vec![value; 256]).unwrap());
            assert_eq!(rx.recv_timeout(Duration::from_secs(3)).unwrap(), value);
            let current = window.rx.borrow_and_update();
            assert_eq!(current.as_ref().unwrap().as_bytes(0).unwrap()[0], value);
        }
        assert!(rx.try_recv().is_err());
        drop(present);
        feed.retire();
        assert!(window.rx.is_closed());
    }
}
