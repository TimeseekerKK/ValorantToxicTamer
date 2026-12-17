use crate::{ALL, Session};
use std::f32::consts::TAU;

#[derive(Default)]
pub struct Wheel {
    pub options: Vec<String>,
    pub hover: Option<usize>,
    pub order: Vec<String>,
    pub sorting: bool,
    x: f32,
    y: f32,
}

impl Wheel {
    pub fn new(session: &Session, presets: &[String]) -> Self {
        let mut options: Vec<_> = presets
            .iter()
            .filter(|id| session.library().category_name(id).is_some() && *id != ALL)
            .take(6)
            .cloned()
            .collect();
        options.push(ALL.into());
        Self {
            options,
            ..Self::default()
        }
    }

    pub fn move_by(&mut self, dx: f32, dy: f32) {
        self.x += dx;
        self.y += dy;
        let distance = self.x.hypot(self.y);
        if distance > 106.0 {
            self.x *= 106.0 / distance;
            self.y *= 106.0 / distance;
        }
        self.hover = if distance < if self.hover.is_some() { 19.0 } else { 26.0 }
            || self.options.is_empty()
        {
            None
        } else {
            let n = self.options.len() as isize;
            let angle = self.x.atan2(-self.y);
            Some(((angle / TAU * n as f32 + 0.5).floor() as isize).rem_euclid(n) as usize)
        }
    }

    pub fn point_at(&mut self, x: f32, y: f32) {
        self.move_by(x - self.x, y - self.y);
    }

    pub fn click(&mut self, session: &Session, left: bool) {
        let Some(id) = self.hover.and_then(|index| self.options.get(index)) else {
            return;
        };
        if id == ALL || !session.available(id) {
            return;
        }
        if left {
            if !self.order.contains(id) {
                self.order.push(id.clone())
            }
            self.sorting = true;
        } else {
            self.order.retain(|other| other != id)
        }
    }

    pub fn selection(&self, session: &Session) -> Option<&[String]> {
        if self.sorting {
            return (self.order.len() >= 2).then_some(&self.order);
        }
        let id = self.options.get(self.hover?)?;
        if id == ALL {
            Some(&[])
        } else {
            session.available(id).then_some(std::slice::from_ref(id))
        }
    }
}
