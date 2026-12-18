//! 防窥模式时看着本机的键盘鼠标：低级键盘、鼠标钩子（`WH_KEYBOARD_LL` / `WH_MOUSE_LL`）只看不挡，本机的输入
//! 照常交给系统（被控端自己注入的带着 [`INJECTED`] 记号，不算本机的人）。
//!
//! * 钩子只管装它的线程所在的桌面。UAC 确认框、锁屏在安全桌面上：输入桌面换了就卸下钩子、换过去、重新装上
//!   （线程上有钩子时不能切换桌面，见 `host::desktop`）。被控端以 SYSTEM 身份运行，安全桌面上也装得上；
//! * 本机的人按键、点鼠标、滚滚轮（移动鼠标不算：桌子被碰一下也会动）时告诉 `host::ending`：本机有人要用电脑，
//!   断线的控制端不再等它重连（见 `ending::local_input`）；挂机时连按 5 次 Esc 退出挂机（见
//!   `ending::esc_pressed`；按着不放的重复不算）；
//! * 钩子的回调在这个线程的消息循环里调用：回调很快就返回（只记一下有没有人按过，消息循环里再告诉 `ending`），
//!   系统也就不会因为超时把钩子摘掉。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use tracing::{info, warn};
use windows::Win32::Foundation::{HINSTANCE, LPARAM, LRESULT, WAIT_TIMEOUT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, HC_ACTION, HHOOK, KBDLLHOOKSTRUCT, LLKHF_INJECTED,
    LLMHF_INJECTED, MSG, MSLLHOOKSTRUCT, MsgWaitForMultipleObjects, PM_REMOVE, PeekMessageW,
    PostThreadMessageW, QS_ALLINPUT, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL,
    WH_MOUSE_LL, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_MOUSEHWHEEL,
    WM_MOUSEWHEEL, WM_NULL, WM_RBUTTONDOWN, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_XBUTTONDOWN,
};

use crate::host::input::INJECTED;

/// Esc 键（`VK_ESCAPE`）
const VK_ESCAPE: u32 = 0x1B;

/// 本机的人按键、点鼠标、滚滚轮：钩子里只记一下，消息循环里再告诉 `ending`（见模块说明）
static PRESSED: AtomicBool = AtomicBool::new(false);
/// 本机的人按了几下 Esc（按着不放的重复不算）：钩子里只记数，消息循环里再告诉 `ending`
static ESC: AtomicU32 = AtomicU32::new(0);
/// 本机的 Esc 现在按着没有（按着时来的 `WM_KEYDOWN` 是重复，不算）
static ESC_DOWN: AtomicBool = AtomicBool::new(false);

/// 看着本机的键盘鼠标（[`Watcher`] 开着期间）。Drop 时撤掉钩子
pub(super) struct Watcher {
    stop: Arc<AtomicBool>,
    thread_id: Arc<AtomicU32>,
    thread: Option<JoinHandle<()>>,
}

impl Watcher {
    pub fn start() -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let thread_id = Arc::new(AtomicU32::new(0));
        let (s, t) = (stop.clone(), thread_id.clone());
        let thread = std::thread::Builder::new()
            .name("airhand-privacy-input".into())
            .spawn(move || run(&s, &t))
            .map_err(|e| warn!("can't watch the local input: {e}"))
            .ok();
        info!("watching the local keyboard and mouse (they still work)");
        Self {
            stop,
            thread_id,
            thread,
        }
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let id = self.thread_id.load(Ordering::Acquire);
        if id != 0 {
            // 叫醒它的消息循环
            let _ = unsafe { PostThreadMessageW(id, WM_NULL, WPARAM(0), LPARAM(0)) };
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        info!("stopped watching the local keyboard and mouse");
    }
}

/// 装着的两个钩子
struct Hooks(Vec<HHOOK>);

impl Hooks {
    fn install() -> Self {
        let module = unsafe { GetModuleHandleW(None) }
            .ok()
            .map(|m| HINSTANCE(m.0));
        let mut hooks = Vec::new();
        for (kind, proc) in [
            (
                WH_KEYBOARD_LL,
                keyboard as unsafe extern "system" fn(i32, WPARAM, LPARAM) -> LRESULT,
            ),
            (WH_MOUSE_LL, mouse),
        ] {
            match unsafe { SetWindowsHookExW(kind, Some(proc), module, 0) } {
                Ok(h) => hooks.push(h),
                Err(e) => warn!("can't watch the local input ({kind:?}): {e}"),
            }
        }
        Self(hooks)
    }
}

impl Drop for Hooks {
    fn drop(&mut self) {
        for h in self.0.drain(..) {
            let _ = unsafe { UnhookWindowsHookEx(h) };
        }
    }
}

fn run(stop: &AtomicBool, thread_id: &AtomicU32) {
    thread_id.store(unsafe { GetCurrentThreadId() }, Ordering::Release);
    // 上一次防窥留下的不算
    PRESSED.store(false, Ordering::Relaxed);
    ESC.store(0, Ordering::Relaxed);
    ESC_DOWN.store(false, Ordering::Relaxed);
    let mut hooks: Option<Hooks> = None;
    while !stop.load(Ordering::Acquire) {
        if !crate::host::desktop::on_input_desktop() {
            // 换到安全桌面（或者从它回来）：先卸下钩子才能切换
            hooks = None;
            crate::host::desktop::follow();
        }
        if hooks.is_none() {
            hooks = Some(Hooks::install());
        }
        let r = unsafe {
            MsgWaitForMultipleObjects(
                None,
                false,
                Duration::from_millis(250).as_millis() as u32,
                QS_ALLINPUT,
            )
        };
        if r != WAIT_TIMEOUT {
            let mut msg = MSG::default();
            while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
                unsafe { DispatchMessageW(&msg) };
            }
        }
        if PRESSED.swap(false, Ordering::Relaxed) {
            crate::host::ending::local_input();
        }
        for _ in 0..ESC.swap(0, Ordering::Relaxed) {
            crate::host::ending::esc_pressed();
        }
    }
    drop(hooks);
}

/// 只记不动，事件原样放过去
unsafe extern "system" fn keyboard(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let k = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let ours = k.flags.contains(LLKHF_INJECTED) && k.dwExtraInfo == INJECTED;
        if !ours {
            match wparam.0 as u32 {
                WM_KEYDOWN | WM_SYSKEYDOWN => {
                    PRESSED.store(true, Ordering::Relaxed);
                    if k.vkCode == VK_ESCAPE && !ESC_DOWN.swap(true, Ordering::Relaxed) {
                        ESC.fetch_add(1, Ordering::Relaxed);
                    }
                }
                WM_KEYUP | WM_SYSKEYUP => {
                    if k.vkCode == VK_ESCAPE {
                        ESC_DOWN.store(false, Ordering::Relaxed);
                    }
                }
                _ => {}
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// 只记不动，事件原样放过去
unsafe extern "system" fn mouse(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let m = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
        let ours = m.flags & LLMHF_INJECTED != 0 && m.dwExtraInfo == INJECTED;
        if !ours
            && matches!(
                wparam.0 as u32,
                WM_LBUTTONDOWN
                    | WM_RBUTTONDOWN
                    | WM_MBUTTONDOWN
                    | WM_XBUTTONDOWN
                    | WM_MOUSEWHEEL
                    | WM_MOUSEHWHEEL
            )
        {
            PRESSED.store(true, Ordering::Relaxed);
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}
