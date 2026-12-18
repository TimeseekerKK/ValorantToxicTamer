use super::View;

#[derive(Clone, Copy)]
pub enum Navigation {
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
}

impl View {
    pub fn focused_row(&self) -> Option<usize> {
        self.rows.get(self.top + self.focused_slot()?).copied()
    }

    pub fn focused_slot(&self) -> Option<usize> {
        self.cursor?
            .checked_sub(self.top)
            .filter(|&slot| slot < self.layout.rows)
    }

    pub fn clear_focus(&mut self) {
        self.cursor = None;
        self.anchor = None;
    }

    pub(super) fn reveal_cursor(&mut self) {
        if let Some(index) = self.cursor {
            self.top = self
                .top
                .clamp((index + 1).saturating_sub(self.layout.rows), index);
        }
    }

    fn focus(&mut self, index: usize, extend: bool) {
        if extend && self.local {
            let anchor = *self.anchor.get_or_insert(index);
            self.marked = self.rows[anchor.min(index)..=anchor.max(index)]
                .iter()
                .copied()
                .collect();
        } else {
            self.anchor = Some(index);
        }
        self.cursor = Some(index);
        self.reveal_cursor();
        // A stale hover must not claim Enter after navigation. Keep a wheel
        // order the user has explicitly started until they apply or cancel it.
        if !self.wheel.sorting {
            self.wheel.hover = None;
        }
    }

    pub fn focus_row(&mut self, row: usize, extend: bool) {
        if let Ok(index) = self.rows.binary_search(&row) {
            self.focus(index, extend);
        }
    }

    pub fn toggle_mark(&mut self, row: usize) {
        let Ok(index) = self.rows.binary_search(&row) else {
            return;
        };
        if !self.local {
            return;
        }
        self.focus(index, false);
        if !self.marked.insert(row) {
            self.marked.remove(&row);
        }
    }

    pub fn navigate(&mut self, movement: Navigation, extend: bool) {
        let Some(last) = self.rows.len().checked_sub(1) else {
            return;
        };
        let page = self.layout.rows;
        let bottom = (self.top + page - 1).min(last);
        let pos = self.cursor;
        let next = match movement {
            Navigation::Home => 0,
            Navigation::End => last,
            Navigation::Up => pos.map_or(bottom, |i| i.saturating_sub(1)),
            Navigation::Down => pos.map_or(self.top, |i| (i + 1).min(last)),
            Navigation::PageUp => pos.map_or(self.top, |i| i.saturating_sub(page)),
            Navigation::PageDown => pos.map_or(bottom, |i| (i + page).min(last)),
        };
        self.focus(next, extend);
    }
}

#[cfg(test)]
mod tests {
    use super::{Navigation::*, *};
    use crate::Layout;
    use vtt_core::{Library, Message, Session, UNCATEGORIZED};

    fn filtered() -> View {
        let messages = (0..80)
            .map(|i| Message {
                text: format!("{} {i}", if i % 2 == 0 { "甲" } else { "乙" }),
                category: UNCATEGORIZED.into(),
            })
            .collect();
        let mut view = View::new(
            Session::new(Library {
                messages,
                ..Library::default()
            })
            .unwrap(),
            &[],
        );
        view.local = true;
        view.search("乙".into());
        view
    }

    #[test]
    fn range_tracks_filtered_order_across_pages_and_shrinks() {
        let mut view = filtered();
        view.session.advance();
        let before = view.session.preview(5);
        view.navigate(Down, false);
        assert_eq!(view.focused_row(), Some(1));
        view.navigate(PageDown, true);
        assert_eq!(view.focused_row(), Some(19));
        assert_eq!(view.top, 1);
        assert_eq!(view.marked, (1..=19).step_by(2).collect());
        view.navigate(Up, true);
        assert!(!view.marked.contains(&19));
        view.navigate(PageUp, true);
        assert_eq!(view.marked, [1].into());
        view.toggle_mark(7);
        view.focus_row(3, true);
        assert_eq!(view.marked, [3, 5, 7].into());
        view.focus_row(11, true);
        assert_eq!(view.marked, [7, 9, 11].into());
        view.toggle_mark(2);
        assert_eq!(view.focused_row(), Some(11));
        assert_eq!(view.session.preview(5), before);
    }

    #[test]
    fn resize_keeps_focus_but_manual_scroll_cannot_target_hidden_rows() {
        let mut view = filtered();
        view.resize(Layout::new(1440, 900, 96));
        view.navigate(End, false);
        assert_eq!(view.focused_row(), Some(79));
        view.resize(Layout::default());
        assert_eq!(view.focused_slot(), Some(view.layout.rows - 1));
        view.scroll(-1);
        assert_eq!(view.focused_row(), None);
        view.focus_row(71, true);
        assert_eq!(view.marked, [71, 73, 75, 77, 79].into());
        view.search("甲".into());
        view.navigate(Home, true);
        assert_eq!(view.marked, [0].into());
        view.search("无匹配".into());
        view.navigate(End, true);
        assert!(view.focused_row().is_none() && view.marked.is_empty());
    }
}
