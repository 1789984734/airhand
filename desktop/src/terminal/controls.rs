//! Window-local controls. Buttons and shortcuts go through the same checks;
//! a click from an old frame must not affect a replacement shell.

use std::rc::Rc;

use airhand_link::controller::{Command, TerminalResume};
use gpui_kit::component::{
    Disableable,
    button::{Button, ButtonVariants},
};
use gpui_kit::{App, Div, ElementId, Keystroke, Window, div, prelude::*};

use super::{DEFAULT_FONT, Phase, Terminal, Viewport};
use crate::ui::{TEXT, row, session_material, shade, tr};

const MIN_FONT: u8 = 8;
const MAX_FONT: u8 = 28;
const PAGE_SIZE: usize = 8;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy)]
pub(crate) struct Control {
    term: u32,
    op: Op,
}

#[derive(Clone, Copy)]
enum Op {
    Smaller,
    Larger,
    Reset,
    Resume(usize),
    Page(usize),
    New,
    RequestEnd,
    Cancel,
    Confirm,
}

impl Terminal {
    pub(crate) fn cancel_confirmation(&mut self) {
        if matches!(self.phase, Phase::ConfirmEnd) {
            self.phase = Phase::Open;
            self.bind_pointer();
        }
    }

    pub(crate) fn control(&mut self, sid: u32, control: Control) -> Option<Command> {
        if self.sid != Some(sid) || self.term != control.term {
            return None;
        }
        match control.op {
            Op::Smaller => self.font_size = (self.font_size - 1).max(MIN_FONT),
            Op::Larger => self.font_size = (self.font_size + 1).min(MAX_FONT),
            Op::Reset => self.font_size = DEFAULT_FONT,
            Op::Page(start) => {
                if let Phase::Choosing(choices) = &self.phase
                    && start < choices.len()
                {
                    self.choice_start = start;
                }
            }
            Op::Resume(index) => {
                let Phase::Choosing(choices) = &self.phase else {
                    return None;
                };
                self.resume = Some(TerminalResume {
                    token: choices.get(index)?.token.clone(),
                    offset: 0,
                });
                return Some(self.open(sid));
            }
            Op::New if matches!(self.phase, Phase::Choosing(_) | Phase::Stopped) => {
                if matches!(self.phase, Phase::Stopped) {
                    // Fence late output, exit and pointer events, and discard
                    // the old PTY's parser state, scrollback and mouse modes.
                    self.term = self.term.checked_add(1)?;
                    self.size = self.viewport.measured.get();
                    self.viewport = Rc::new(Viewport::new(self.size));
                }
                self.resume = None;
                return Some(self.open(sid));
            }
            Op::RequestEnd if self.accepts_input(sid) => {
                let release = self.release_pointer(sid);
                self.phase = Phase::ConfirmEnd;
                self.bind_pointer();
                return release;
            }
            Op::Cancel => self.cancel_confirmation(),
            Op::Confirm if matches!(self.phase, Phase::ConfirmEnd) => {
                // Close has no Exited acknowledgement. Do not reattach on a
                // transport retry or announce that the host received it.
                self.stop(tr("已请求结束远程终端。", "Shell termination requested.").into());
                return Some(Command::TerminalClose {
                    sid,
                    term: self.term,
                });
            }
            _ => (),
        }
        None
    }

    pub(super) fn shortcut(&self, key: &Keystroke) -> Option<Control> {
        let m = key.modifiers;
        let primary = !m.alt
            && !m.function
            && if cfg!(target_os = "macos") {
                m.platform && !m.control
            } else {
                m.control && !m.platform
            };
        let op = match key.key.as_str() {
            "escape" | "esc" if matches!(self.phase, Phase::ConfirmEnd) => Op::Cancel,
            "enter" | "return" | "numpadenter"
                if primary && m.shift && matches!(self.phase, Phase::ConfirmEnd) =>
            {
                Op::Confirm
            }
            _ if matches!(self.phase, Phase::ConfirmEnd) => return None,
            "+" | "=" | "numpadadd" if primary => Op::Larger,
            "-" | "numpadsubtract" if primary && !m.shift => Op::Smaller,
            "0" | "numpad0" if primary && !m.shift => Op::Reset,
            "e" | "E" if primary && m.shift => Op::RequestEnd,
            "n" | "N" if primary && m.shift && matches!(self.phase, Phase::Stopped) => Op::New,
            key if matches!(self.phase, Phase::Choosing(_)) && !m.modified() => match key {
                "n" => Op::New,
                "pageup" => Op::Page(self.choice_start.saturating_sub(PAGE_SIZE)),
                "pagedown" => Op::Page(self.choice_start + PAGE_SIZE),
                _ => {
                    let index = key.parse::<usize>().ok()?.checked_sub(1)?;
                    if index >= PAGE_SIZE {
                        return None;
                    }
                    Op::Resume(self.choice_start + index)
                }
            },
            _ => return None,
        };
        Some(Control {
            term: self.term,
            op,
        })
    }

    pub(super) fn controls(
        &self,
        sid: u32,
        dispatch: impl Fn(&Control, &mut Window, &mut App) + 'static,
    ) -> Div {
        let dispatch = Rc::new(dispatch);
        let button = |id: ElementId, op, title: &str, shortcut: &str| {
            let control = Control {
                term: self.term,
                op,
            };
            let dispatch = dispatch.clone();
            let hint = format!("{title} ({shortcut})");
            Button::new(id)
                .compact()
                .ghost()
                .label(title.to_owned())
                .accessibility_label(hint.clone())
                .tooltip(hint)
                .on_click(move |_, w, cx| dispatch(&control, w, cx))
        };
        let (primary, shifted) = if cfg!(target_os = "macos") {
            ("⌘", "⌘⇧")
        } else {
            ("Ctrl+", "Ctrl+Shift+")
        };
        let mut bar = row()
            .w_full()
            .flex_none()
            .px_4()
            .py_2()
            .bg(session_material())
            .text_color(shade(TEXT));
        if matches!(self.phase, Phase::ConfirmEnd) {
            // Place confirmation at the opposite end from the request button
            // so even a quick double click can't stop a shell.
            return bar
                .child(
                    button(
                        "terminal-confirm".into(),
                        Op::Confirm,
                        tr("确认结束", "End shell"),
                        &format!("{shifted}Enter"),
                    )
                    .danger(),
                )
                .child(div().flex_1().min_w_0().child(tr(
                    "结束远程终端会停止其中的程序。如需保留，请取消后选择“断开”。",
                    "This stops programs in the remote shell. To keep them running, cancel and choose Disconnect.",
                )))
                .child(button(
                    "terminal-cancel".into(),
                    Op::Cancel,
                    tr("取消", "Cancel"),
                    "Esc",
                ));
        }
        let new = tr("新建终端", "New shell");
        if let Phase::Choosing(choices) = &self.phase {
            bar = bar.flex_wrap().child(tr("接回终端", "Resume shell"));
            let start = self.choice_start;
            if start > 0 {
                bar = bar.child(button(
                    "terminal-prev".into(),
                    Op::Page(start - PAGE_SIZE),
                    tr("上一页", "Previous"),
                    "PageUp",
                ));
            }
            for (index, choice) in choices.iter().skip(start).take(PAGE_SIZE).enumerate() {
                let key = (index + 1).to_string();
                bar = bar.child(
                    button(
                        ("terminal-resume", index).into(),
                        Op::Resume(start + index),
                        &format!("{} #{}", tr("接回终端", "Resume shell"), choice.number),
                        &key,
                    )
                    .label(format!("[{key}] #{}", choice.number)),
                );
            }
            if start + PAGE_SIZE < choices.len() {
                bar = bar.child(button(
                    "terminal-next".into(),
                    Op::Page(start + PAGE_SIZE),
                    tr("下一页", "Next"),
                    "PageDown",
                ));
            }
            return bar.child(
                button("terminal-new".into(), Op::New, new, "N").label(format!("[N] {new}")),
            );
        }
        bar = bar
            .child(tr("字号", "Font size"))
            .child(
                button(
                    "terminal-smaller".into(),
                    Op::Smaller,
                    tr("减小终端字号", "Decrease terminal font size"),
                    &format!("{primary}−"),
                )
                .label("−")
                .disabled(self.font_size == MIN_FONT),
            )
            .child(
                button(
                    "terminal-reset".into(),
                    Op::Reset,
                    &format!(
                        "{} · {} px",
                        tr("重置终端字号，当前", "Reset terminal font size, currently"),
                        self.font_size
                    ),
                    &format!("{primary}0"),
                )
                .label(format!("{} px", self.font_size)),
            )
            .child(
                button(
                    "terminal-larger".into(),
                    Op::Larger,
                    tr("增大终端字号", "Increase terminal font size"),
                    &format!("{primary}+"),
                )
                .label("+")
                .disabled(self.font_size == MAX_FONT),
            )
            .child(div().flex_1());
        match self.phase {
            Phase::Open => bar.child(
                button(
                    "terminal-end".into(),
                    Op::RequestEnd,
                    tr("结束远程终端…", "End remote shell…"),
                    &format!("{shifted}E"),
                )
                .disabled(!self.accepts_input(sid)),
            ),
            Phase::Stopped => bar.child(
                button("terminal-new".into(), Op::New, new, &format!("{shifted}N")).primary(),
            ),
            _ => bar,
        }
    }
}
