use super::*;
use crate::terminal::{
    FIRST_TERM, SessionEvent, line_height,
    tests::{open, output, primary},
};
use airhand_proto::terminal::{TermError, TermSize};
use gpui_kit::{px, size};

fn button(op: Op) -> Control {
    Control {
        term: FIRST_TERM,
        op,
    }
}

fn closed() -> SessionEvent {
    SessionEvent::closed(airhand_link::Problem::SessionEnded)
}

#[test]
fn font_keys_and_buttons_are_local_bounded_and_resize_on_the_next_event() {
    let mut term = Terminal::new();
    open(&mut term, 0, 0);
    let viewport = term.viewport.clone();
    assert_eq!(line_height(DEFAULT_FONT), px(20.));
    assert!(term.key(8, &primary("+")).is_none());
    assert_eq!(term.font_size, DEFAULT_FONT);
    for key in ["=", "shift-=", "+"] {
        assert!(term.key(7, &primary(key)).is_none());
    }
    assert_eq!(term.font_size, 18);
    assert_eq!(line_height(term.font_size), px(24.));
    viewport.measure(
        size(px(880.), px(600.)),
        px(11.),
        line_height(term.font_size),
    );
    let tick = SessionEvent::TerminalAvailable { terminals: vec![] };
    assert_eq!(
        term.event(7, &tick),
        [Command::TerminalResize {
            sid: 7,
            term: FIRST_TERM,
            size: TermSize { cols: 80, rows: 25 }
        }]
    );
    assert!(term.event(7, &tick).is_empty());
    for _ in 0..40 {
        assert!(term.control(7, button(Op::Larger)).is_none());
    }
    assert_eq!(term.font_size, MAX_FONT);
    for _ in 0..40 {
        assert!(term.key(7, &primary("-")).is_none());
    }
    assert_eq!(term.font_size, MIN_FONT);
    assert!(term.key(7, &primary("0")).is_none());
    assert_eq!(term.font_size, DEFAULT_FONT);
    assert!(Rc::ptr_eq(&term.viewport, &viewport));
    for label in ["+", "=", "-", "0", "ctrl-alt-q->@"] {
        assert!(matches!(
            term.key(7, &Keystroke::parse(label).unwrap()),
            Some(Command::TerminalInput { .. })
        ));
    }
}

#[test]
fn end_requires_live_input_and_a_separate_confirmation() {
    let mut term = Terminal::new();
    open(&mut term, 0, 2);
    assert!(term.control(7, button(Op::RequestEnd)).is_none());
    assert!(matches!(term.phase, Phase::Open)); // Still replaying.
    term.event(7, &output("ok", 2));
    assert!(term.control(7, button(Op::Confirm)).is_none());
    assert!(term.key(7, &primary("shift-e")).is_none());
    assert!(!term.accepts_input(7));
    assert!(term.paste(7, "pwd").is_none());
    assert!(term.key(7, &Keystroke::parse("enter").unwrap()).is_none());
    assert!(matches!(
        term.event(7, &output("more", 4)).as_slice(),
        [Command::TerminalAck { offset: 6, .. }]
    ));
    assert!(term.key(7, &Keystroke::parse("escape").unwrap()).is_none());
    assert!(term.accepts_input(7));
    assert!(term.control(7, button(Op::Confirm)).is_none());
    assert!(term.control(7, button(Op::RequestEnd)).is_none());
    assert!(term.control(8, button(Op::Confirm)).is_none());
    assert_eq!(
        term.key(7, &primary("shift-enter")),
        Some(Command::TerminalClose {
            sid: 7,
            term: FIRST_TERM
        })
    );
    assert!(matches!(term.phase, Phase::Stopped));
    assert!(term.resume.is_none());
    assert!(term.control(7, button(Op::Confirm)).is_none());
    assert!(term.event(7, &closed()).is_empty());
    assert!(term.start(8).is_empty());
    assert!(term.key(7, &primary("shift-n")).is_none());
    assert!(matches!(
        term.key(8, &primary("shift-n")),
        Some(Command::TerminalOpen {
            sid: 8,
            term: 2,
            resume: None,
            ..
        })
    ));
}

#[test]
fn disconnect_with_confirmation_pending_detaches_and_preserves_resume() {
    let mut term = Terminal::new();
    open(&mut term, 0, 0);
    term.event(7, &output("hello", 5));
    term.control(7, button(Op::RequestEnd));
    term.cancel_confirmation();
    assert!(term.accepts_input(7));
    term.control(7, button(Op::RequestEnd));
    assert!(term.event(7, &closed()).is_empty());
    assert!(matches!(
        term.start(8).as_slice(),
        [Command::TerminalOpen { resume: Some(r), .. }] if r.offset == 5
    ));
    assert!(term.control(8, button(Op::Confirm)).is_none());
}

#[test]
fn reopen_clears_modes_and_fences_old_controls_output_and_exit() {
    let mut term = Terminal::new();
    open(&mut term, 0, 0);
    term.key(7, &primary("+"));
    term.event(7, &output("\x1b[?1h\x1b[?1002h", 13));
    let old = term.viewport.clone();
    term.control(7, button(Op::RequestEnd));
    let exited = SessionEvent::TerminalExited {
        term: FIRST_TERM,
        code: Some(0),
    };
    term.event(7, &exited);
    assert!(term.control(7, button(Op::Confirm)).is_none());
    let size = TermSize { cols: 92, rows: 28 };
    term.viewport.measured.set(size);
    assert_eq!(
        term.control(7, button(Op::New)),
        Some(Command::TerminalOpen {
            sid: 7,
            term: 2,
            resume: None,
            size,
        })
    );
    assert!(!Rc::ptr_eq(&term.viewport, &old));
    assert_eq!(term.font_size, DEFAULT_FONT + 1);
    let failed = SessionEvent::TerminalFailed {
        term: 2,
        error: TermError::SpawnFailed,
        detail: None,
    };
    term.event(7, &failed);
    assert!(term.control(7, button(Op::New)).is_none());
    assert!(matches!(
        term.key(7, &primary("shift-n")),
        Some(Command::TerminalOpen { term: 3, .. })
    ));
    assert!(term.event(7, &failed).is_empty());
    term.event(
        7,
        &SessionEvent::TerminalOpened {
            term: 3,
            token: "cd".repeat(16),
            offset: 0,
            number: 42,
            replay: 0,
        },
    );
    assert!(term.event(7, &exited).is_empty());
    assert!(term.event(7, &output("late", 4)).is_empty());
    assert!(term.control(7, button(Op::RequestEnd)).is_none());
    assert!(term.accepts_input(7));
    assert!(!term.viewport.screen.borrow().mouse_reporting());
    assert_eq!(
        term.key(7, &Keystroke::parse("up").unwrap()),
        Some(Command::TerminalInput {
            sid: 7,
            term: 3,
            data: "\x1b[A".into()
        })
    );
}
