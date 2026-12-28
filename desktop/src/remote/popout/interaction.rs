//! This window only owns the presses it forwarded. An up outside the
//! picture finishes a drag; an up after a reset must not affect a new drag.
use super::*;

pub(super) enum Event<'a> {
    KeyDown(&'a Keystroke, bool),
    KeyUp(&'a Keystroke),
    Modifiers(Modifiers),
    #[cfg(windows)]
    Shortcuts,
    Move(Point<Pixels>),
    Down(Point<Pixels>, MouseButton),
    Up(Point<Pixels>, MouseButton),
    Scroll(Point<Pixels>, ScrollDelta),
}

#[derive(Default)]
pub(super) struct LocalInput {
    pub keyboard: Keyboard,
    pub(super) exclusion: Option<VideoRect>,
    pressed: input::MouseButtons,
}

impl LocalInput {
    pub(super) fn release(&mut self) -> Vec<InputEvent> {
        let held = self.keyboard.pressed() || !self.pressed.is_empty();
        *self = Self::default();
        if held {
            vec![InputEvent::ReleaseAll]
        } else {
            vec![]
        }
    }

    pub(super) fn events(
        &mut self,
        event: Event<'_>,
        allowed: bool,
        rect: Option<VideoRect>,
        stream: u8,
        options: input::KeyOptions,
    ) -> Vec<InputEvent> {
        if !allowed {
            // The session handles revocations. Do not send even a release
            // from this view once the permission or target has changed.
            *self = Self::default();
            return Vec::new();
        }
        let Some(rect) = rect else {
            return self.release();
        };
        let position = |point| {
            if self.exclusion.is_some_and(|r| r.contains(point)) {
                return None;
            }
            let mut tiles = [None; MAX_STREAMS as usize];
            *tiles.get_mut(stream as usize)? = Some(rect);
            hit_test(&tiles, point)
        };
        match event {
            Event::Move(point) => position(point).into_iter().collect(),
            Event::Scroll(point, delta) => match position(point) {
                Some(at) => vec![at, input::wheel(delta)],
                None => Vec::new(),
            },
            Event::Down(point, button) => {
                if let Some(at) = position(point)
                    && let Some(down) = self.pressed.edge(button, true)
                {
                    return vec![at, down];
                }
                Vec::new()
            }
            Event::Up(point, button) => match self.pressed.edge(button, false) {
                Some(up) => position(point).into_iter().chain([up]).collect(),
                None => Vec::new(),
            },
            Event::KeyDown(key, held) => self.keyboard.key_event(key, true, held, options),
            Event::KeyUp(key) => self.keyboard.key_event(key, false, false, options),
            Event::Modifiers(mods) => self.keyboard.modifiers_changed(mods, options),
            #[cfg(windows)]
            Event::Shortcuts => self.keyboard.shortcuts(options),
        }
    }
}
