use std::time::{Duration, Instant};
use vtt_core::{Category, Library, Message, Session, UNCATEGORIZED, sender::*};

#[derive(Default)]
struct Fake {
    events: Vec<String>,
    partial: bool,
    lose_focus: bool,
    modifier: bool,
}
impl Input for Fake {
    fn foreground(&self) -> bool {
        !self.lose_focus || self.events.is_empty()
    }
    fn modifiers(&self) -> bool {
        self.modifier
    }
    fn press(&mut self, keys: &[Key]) -> Outcome {
        self.events.push(format!("down {keys:?}"));
        if self.partial {
            Err("partial".into())
        } else {
            Ok(())
        }
    }
    fn release(&mut self, k: Key) -> Outcome {
        self.events.push(format!("up {k:?}"));
        Ok(())
    }
    fn character(&mut self, ch: char) -> Outcome {
        self.events.push(ch.to_string());
        Ok(())
    }
}
#[test]
fn two_channels_follow_original_sequence() {
    use Channel::*;
    for channel in [Team, All] {
        let mut api = Fake::default();
        let mut delays = Vec::new();
        submit(&mut api, channel, "中🙂", |ms| {
            if ms > 0 {
                delays.push(ms)
            }
            false
        })
        .unwrap();
        if channel == All {
            assert_eq!(delays, [80, 30, 150, 50, 30]);
            assert_eq!(
                api.events,
                [
                    "down [Shift, Enter]",
                    "up Enter",
                    "up Shift",
                    "中",
                    "🙂",
                    "down [Enter]",
                    "up Enter"
                ]
            );
        } else {
            assert_eq!(delays, [30, 150, 50, 30]);
            assert_eq!(
                api.events,
                [
                    "down [Enter]",
                    "up Enter",
                    "中",
                    "🙂",
                    "down [Enter]",
                    "up Enter"
                ]
            );
        }
    }
}
#[test]
fn cleanup_on_partial_input_focus_loss_and_cancellation() {
    for mut api in [
        Fake {
            partial: true,
            ..Default::default()
        },
        Fake {
            lose_focus: true,
            ..Default::default()
        },
        Fake::default(),
    ] {
        assert!(submit(&mut api, Channel::All, "不可发送", |ms| ms == 80).is_err());
        assert_eq!(api.events, ["down [Shift, Enter]", "up Enter", "up Shift"]);
    }
    let mut api = Fake {
        modifier: true,
        ..Default::default()
    };
    assert!(submit(&mut api, Channel::Team, "x", |_| false).is_err());
    assert!(api.events.is_empty());
}

fn session() -> Session {
    Session::new(Library {
        messages: ["一", "二"]
            .into_iter()
            .map(|s| Message {
                text: s.into(),
                category: UNCATEGORIZED.into(),
            })
            .collect(),
        ..Default::default()
    })
    .unwrap()
}
fn complete(sender: &mut Sender, session: &mut Session) -> Outcome {
    let start = Instant::now();
    loop {
        if let Some(result) = sender.poll(session) {
            return result;
        }
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(1))
    }
}
#[test]
fn only_success_advances_and_channels_share_busy_pause_and_cooldown() {
    let mut s = session();
    let mut sender = Sender::default();
    let cooldown = Duration::from_secs(10);
    let fake = || Ok(Fake::default());
    sender.pause(true).unwrap();
    assert!(sender.start(&s, Channel::All, cooldown, fake).is_err());
    sender.pause(false).unwrap();
    assert!(
        sender
            .start::<Fake>(&s, Channel::Team, cooldown, || Err("outside".into()))
            .is_err()
    );
    sender.start(&s, Channel::Team, cooldown, fake).unwrap();
    assert!(sender.start(&s, Channel::All, cooldown, fake).is_err());
    assert!(sender.pause(true).is_err());
    assert_eq!(s.preview(1), [0]);
    complete(&mut sender, &mut s).unwrap();
    assert_eq!(s.preview(1), [1]);
    assert!(sender.start(&s, Channel::All, cooldown, fake).is_err());
    assert!(sender.poll(&mut s).is_none());
}

#[test]
fn worker_failure_and_stop_preserve_position() {
    let mut s = session();
    let mut sender = Sender::default();
    sender
        .start(&s, Channel::All, Duration::ZERO, || {
            Ok(Fake {
                lose_focus: true,
                ..Default::default()
            })
        })
        .unwrap();
    assert!(complete(&mut sender, &mut s).is_err());
    assert_eq!(s.preview(1), [0]);
    sender
        .start(&s, Channel::Team, Duration::ZERO, || Ok(Fake::default()))
        .unwrap();
    sender.stop();
    assert!(!sender.busy());
    assert_eq!(s.preview(1), [0]);
}

#[test]
fn changing_selection_during_send_does_not_skip_new_category_first_row() {
    let mut s = Session::new(Library {
        categories: vec![
            Category {
                id: UNCATEGORIZED.into(),
                name: "未分类".into(),
            },
            Category {
                id: "a".into(),
                name: "A".into(),
            },
            Category {
                id: "b".into(),
                name: "B".into(),
            },
        ],
        messages: vec![
            Message {
                text: "a1".into(),
                category: "a".into(),
            },
            Message {
                text: "b1".into(),
                category: "b".into(),
            },
            Message {
                text: "b2".into(),
                category: "b".into(),
            },
        ],
        selected_categories: vec![],
        ..Library::default()
    })
    .unwrap();
    s.select(&["a".into()]).unwrap();
    let mut sender = Sender::default();
    sender
        .start(&s, Channel::Team, Duration::ZERO, || Ok(Fake::default()))
        .unwrap();
    s.select(&["b".into()]).unwrap();
    assert_eq!(s.preview(1), [1]);
    complete(&mut sender, &mut s).unwrap();
    assert_eq!(s.preview(1), [1]);
}
