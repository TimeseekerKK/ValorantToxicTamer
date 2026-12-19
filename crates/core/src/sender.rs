//! One shared sender for both channels. Only the UI thread advances the session.
use crate::Session;
use std::{
    sync::mpsc::{self, Receiver, RecvTimeoutError},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub enum Channel {
    Team,
    All,
}
#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub enum Key {
    Enter,
    Shift,
}
pub type Outcome = Result<(), String>;

pub trait Input {
    fn foreground(&self) -> bool;
    fn modifiers(&self) -> bool;
    fn press(&mut self, keys: &[Key]) -> Outcome;
    fn release(&mut self, key: Key) -> Outcome;
    fn character(&mut self, ch: char) -> Outcome;
}

pub fn submit(
    target: &mut impl Input,
    channel: Channel,
    text: &str,
    mut cancelled: impl FnMut(u64) -> bool,
) -> Outcome {
    use Key::*;
    let mut held = vec![];
    let mut guard = |api: &dyn Input, delay, modifiers| -> Outcome {
        if cancelled(delay) {
            return Err("已取消输入".into());
        }
        if !api.foreground() {
            return Err("前台窗口已变化".into());
        }
        if modifiers && api.modifiers() {
            return Err("请先松开 Shift、Ctrl、Alt 和 Win".into());
        }
        Ok(())
    };
    let result = (|| {
        guard(target, 0, true)?;
        if channel == Channel::All {
            held.push(Shift)
        }
        // A partial SendInput batch may have pressed either or both keys.
        held.push(Enter);
        target.press(&held)?;
        guard(target, if channel == Channel::All { 80 } else { 30 }, false)?;
        target.release(Enter)?;
        held.pop();
        if channel == Channel::All {
            guard(target, 30, false)?;
            target.release(Shift)?;
            held.pop();
        }
        guard(target, 150, false)?;
        for ch in text.chars() {
            guard(target, 0, true)?;
            target.character(ch)?;
        }
        guard(target, 50, true)?;
        held.push(Enter);
        target.press(&held)?;
        guard(target, 30, false)?;
        target.release(Enter)?;
        held.pop();
        Ok(())
    })();
    let mut failed = false;
    for key in held.into_iter().rev() {
        failed |= target.release(key).is_err();
    }
    if failed {
        Err("按键释放失败，请手动按下再松开 Enter 和 Shift".into())
    } else {
        result
    }
}

struct Pending {
    cancel: mpsc::Sender<()>,
    worker: JoinHandle<(Instant, Outcome)>,
    cooldown: Duration,
    revision: u64,
    selected: Vec<String>,
    expected_row: usize,
}

#[derive(Default)]
pub struct Sender {
    paused: bool,
    pending: Option<Pending>,
    ready: Option<Instant>,
}

impl Sender {
    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }
    pub fn paused(&self) -> bool {
        self.paused
    }
    pub fn cooldown_remaining(&self) -> Duration {
        self.ready.map_or(Duration::ZERO, |until| {
            until.saturating_duration_since(Instant::now())
        })
    }
    pub fn pause(&mut self, value: bool) -> Outcome {
        if self.busy() {
            return Err("本条输入尚未结束".into());
        }
        self.paused = value;
        Ok(())
    }

    pub fn start<T: Input + Send + 'static>(
        &mut self,
        session: &Session,
        channel: Channel,
        cooldown: Duration,
        target: impl FnOnce() -> Result<T, String>,
    ) -> Outcome {
        if self.paused {
            return Err("已暂停发送".into());
        }
        if self.busy() || self.ready.is_some_and(|until| Instant::now() < until) {
            return Err("正在输入或冷却中".into());
        }
        let row = session
            .preview(1)
            .first()
            .copied()
            .ok_or("没有可用消息，请检查所选类别")?;
        let mut api = target()?;
        if api.modifiers() {
            return Err("请先松开修饰键".into());
        }
        let text = session.library().messages[row].text.clone();
        let (cancel, rx) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("vtt-sender".into())
            .spawn(move || {
                let result = submit(&mut api, channel, &text, |ms| interrupted(&rx, ms));
                (Instant::now(), result)
            })
            .map_err(|err| err.to_string())?;
        self.pending = Some(Pending {
            worker,
            cancel,
            cooldown,
            revision: session.revision(),
            selected: session.selected().to_vec(),
            expected_row: row,
        });
        Ok(())
    }

    pub fn poll(&mut self, session: &mut Session) -> Option<Outcome> {
        if !self.pending.as_ref()?.worker.is_finished() {
            return None;
        }
        let task = self.pending.take()?;
        let (end, result) = task
            .worker
            .join()
            .unwrap_or_else(|_| (Instant::now(), Err("输入线程异常".into())));
        self.ready = end.checked_add(task.cooldown);
        if result.is_ok()
            && session.revision() == task.revision
            && session.selected() == task.selected.as_slice()
            && session.preview(1).first().copied() == Some(task.expected_row)
        {
            session.advance();
        }
        Some(result)
    }
    pub fn stop(&mut self) {
        if let Some(task) = self.pending.take() {
            let _ = task.cancel.send(());
            let _ = task.worker.join();
        }
    }
}
impl Drop for Sender {
    fn drop(&mut self) {
        self.stop()
    }
}
fn interrupted(rx: &Receiver<()>, ms: u64) -> bool {
    if ms == 0 {
        return !matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty));
    }
    !matches!(
        rx.recv_timeout(Duration::from_millis(ms)),
        Err(RecvTimeoutError::Timeout)
    )
}
