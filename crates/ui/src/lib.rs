use std::collections::BTreeSet;
use vtt_core::{ALL, Session, Wheel};
mod layout;
mod navigation;
mod renderer;
pub use layout::*;
pub use navigation::Navigation;
pub use renderer::*;

/// RGB values shared by the Direct2D surface and native dialog controls.
pub mod palette {
    pub const BG: u32 = 0xe7e3db;
    pub const PANEL: u32 = 0xf6f4ef;
    pub const FIELD: u32 = 0xffffff;
    pub const LINE: u32 = 0xc9c3b8;
    pub const INK: u32 = 0x111822;
    pub const MUTED: u32 = 0x64707d;
    pub const ACCENT: u32 = 0xff4655;
    pub const MINT: u32 = 0xff4655;
}

pub struct View {
    pub layout: Layout,
    pub filter: String,
    pub marked: BTreeSet<usize>,
    pub local: bool,
    pub enabled: bool,
    pub paused: bool,
    pub status: String,
    pub keys: String,
    pub font_size: u8,
    pub session: Session,
    pub rows: Vec<usize>,
    pub top: usize,
    // Positions in the filtered results. Marks always use library row IDs.
    cursor: Option<usize>,
    anchor: Option<usize>,
    pub query: String,
    pub wheel: Wheel,
    folded_revision: Option<u64>,
    folded_texts: Vec<String>,
}

pub struct EmptySearch {
    pub clear: [f32; 4],
    pub all: Option<[f32; 4]>,
}

impl View {
    pub fn new(session: Session, presets: &[String]) -> Self {
        let rows = session.library().search("", ALL);
        let wheel = Wheel::new(&session, presets);
        Self {
            layout: Layout::default(),
            filter: ALL.into(),
            marked: BTreeSet::new(),
            local: false,
            enabled: false,
            paused: false,
            status: "长按左 Alt 试用浮动轮盘，回车确认选择，Esc 取消。".into(),
            keys: String::new(),
            font_size: 13,
            session,
            rows,
            top: 0,
            cursor: None,
            anchor: None,
            query: String::new(),
            wheel,
            folded_revision: None,
            folded_texts: Vec::new(),
        }
    }

    pub fn search(&mut self, query: String) {
        self.query = query;
        self.refilter();
    }

    fn refilter(&mut self) {
        self.clear_focus();
        self.marked.clear();
        let trimmed = self.query.trim();
        let lib = self.session.library();
        if trimmed.is_empty() {
            self.rows = lib
                .messages
                .iter()
                .enumerate()
                .filter_map(|(i, m)| (self.filter == ALL || self.filter == m.category).then_some(i))
                .collect();
        } else {
            let revision = self.session.revision();
            if self.folded_revision != Some(revision) {
                self.folded_texts = lib
                    .messages
                    .iter()
                    .map(|m| vtt_core::fold_text(&m.text))
                    .collect();
                self.folded_revision = Some(revision);
            }
            let key = vtt_core::fold_text(trimmed);
            self.rows = lib
                .messages
                .iter()
                .zip(self.folded_texts.iter())
                .enumerate()
                .filter_map(|(i, (m, folded))| {
                    ((self.filter == ALL || self.filter == m.category) && folded.contains(&key))
                        .then_some(i)
                })
                .collect();
        }
        self.top = 0;
    }

    pub fn set_filter(&mut self, category: String) {
        self.filter = category;
        self.refilter();
    }

    pub fn set_filter_and_query(&mut self, category: String, query: String) {
        if self.filter != category || self.query != query {
            self.filter = category;
            self.query = query;
            self.refilter();
        }
    }

    pub fn result_count(&self) -> String {
        let found = self.rows.len();
        if self.query.trim().is_empty() {
            format!("共 {found} 条")
        } else {
            format!("{found} / {} 条", self.session.count(&self.filter))
        }
    }

    pub fn empty_search(&self, layout: Layout) -> Option<EmptySearch> {
        if !self.rows.is_empty() || self.query.trim().is_empty() {
            return None;
        }
        let cx = 29. + layout.list_width / 2.;
        let y = ROW_Y + layout.row_height * layout.rows as f32 / 2.;
        let scoped = self.local && self.filter != ALL;
        Some(EmptySearch {
            clear: [cx - if scoped { 141. } else { 64. }, y, 128., 40.],
            all: scoped.then_some([cx + 1., y, 140., 40.]),
        })
    }

    pub fn mark_all(&mut self) {
        self.marked = self.rows.iter().copied().collect();
    }

    pub fn reset_wheel(&mut self) {
        self.wheel = Wheel::new(&self.session, &self.wheel.options);
    }

    pub fn choose(&mut self, ids: &[String]) -> Result<(), &'static str> {
        self.session.select(ids)?;
        self.reset_wheel();
        self.status = match ids.len() {
            0 => "已切回全部消息，沿用此前进度。",
            1 => "已锁定一个类别。",
            _ => "已应用轮盘中的交替顺序。",
        }
        .into();
        Ok(())
    }

    pub fn mode_label(&self) -> String {
        let selected = self.session.selected();
        if selected.is_empty() {
            return "全部消息".into();
        }
        let mode = if selected.len() == 1 {
            "锁定"
        } else {
            "交替"
        };
        let names = selected
            .iter()
            .map(|id| {
                self.session
                    .library()
                    .category_name(id)
                    .unwrap_or("已删除类别")
            })
            .collect::<Vec<_>>()
            .join(" → ");
        format!("{mode} · {names}")
    }

    pub fn progress_label(&self) -> String {
        let Some((id, position, total)) = self.session.progress() else {
            return if self.session.selected().is_empty() {
                "暂无消息".into()
            } else {
                "所选类别已删除或没有消息，请重新选择".into()
            };
        };
        let name = self
            .session
            .library()
            .category_name(id)
            .unwrap_or("已删除类别");
        format!("{position} / {total}  ·  {name}")
    }

    // An incomplete or unavailable draft must not display unrelated active rows.
    fn wheel_preview(&self, overlay: bool) -> (&'static str, Vec<usize>) {
        if let Some(ids) = self.wheel.selection(&self.session) {
            let mode = match ids.len() {
                0 => "预览全部消息",
                1 => "预览锁定类别",
                _ => "预览交替顺序",
            };
            (mode, self.session.draft_preview(ids))
        } else if self.wheel.sorting {
            ("请至少选择两个类别", vec![])
        } else if self.wheel.hover.is_some() {
            ("该类别暂无消息", vec![])
        } else if overlay {
            ("移动鼠标选择类别", vec![])
        } else {
            ("当前顺序", self.session.preview(5))
        }
    }

    pub fn resize(&mut self, layout: Layout) {
        self.layout = layout;
        self.reveal_cursor();
        self.scroll(0);
    }

    pub fn scroll(&mut self, lines: isize) {
        self.top = self
            .top
            .saturating_add_signed(lines)
            .min(self.rows.len().saturating_sub(self.layout.rows));
        if self
            .cursor
            .is_some_and(|i| i < self.top || i >= self.top + self.layout.rows)
        {
            // Keep the anchor so Shift-click can span multiple pages, but
            // never let Enter or Delete target an off-screen cursor.
            self.cursor = None;
        }
    }
    pub fn row_at(&self, x: f32, y: f32) -> Option<usize> {
        self.rows
            .get(self.top + self.layout.row_index(x, y)?)
            .copied()
    }
    pub fn reload(&mut self, presets: &[String]) {
        self.clear_focus();
        self.marked.clear();
        if self.session.library().category_name(&self.filter).is_none() {
            self.filter = ALL.into()
        }
        self.rows = self.session.library().search(&self.query, &self.filter);
        self.scroll(0);
        self.wheel = Wheel::new(&self.session, presets);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vtt_core::{Category, Change, Library, Message, UNCATEGORIZED};
    #[test]
    fn wheel_drafts_and_active_progress_are_independent() {
        let mut lib = Library::default();
        for id in ["A", "B", "空"] {
            lib.categories.push(Category {
                id: id.into(),
                name: id.into(),
            });
        }
        for (text, category) in [("A1", "A"), ("B1", "B"), ("A2", "A"), ("B2", "B")] {
            lib.messages.push(Message {
                text: text.into(),
                category: category.into(),
            });
        }
        let mut view = View::new(
            Session::new(lib).unwrap(),
            &["A".into(), "B".into(), "空".into()],
        );
        view.session.advance();
        assert_eq!(view.progress_label(), "2 / 4  ·  全部消息");
        assert!(view.wheel_preview(true).1.is_empty());
        assert_eq!(view.wheel_preview(false).1, [1, 2, 3, 0, 1]);
        view.wheel.hover = Some(2);
        assert!(view.wheel_preview(false).1.is_empty());
        view.wheel.hover = Some(1);
        assert_eq!(view.wheel_preview(true).1, [1, 3, 1, 3, 1]);
        view.wheel.click(&view.session, true);
        assert!(view.wheel_preview(false).1.is_empty());
        view.wheel.hover = Some(0);
        view.wheel.click(&view.session, true);
        assert_eq!(view.wheel_preview(true).1, [1, 0, 3, 2, 1]);
        let order = view.wheel.order.clone();
        view.choose(&order).unwrap();
        assert_eq!(view.mode_label(), "交替 · B → A");
        view.session.advance();
        let current = view.session.preview(5);
        assert_eq!(current, [0, 3, 2, 1, 0]);
        view.wheel.hover = Some(3);
        assert_eq!(view.wheel_preview(false).1, [1, 2, 3, 0, 1]);
        view.reset_wheel();
        assert_eq!(view.wheel_preview(false).1, current);
        view.choose(&[]).unwrap();
        assert_eq!(view.session.advance(), Some(1));
        view.choose(&["B".into()]).unwrap();
        assert_eq!(view.progress_label(), "2 / 2  ·  B");
        assert_eq!(view.session.preview(1), [3]);
    }
    #[test]
    fn filtered_selection_maps_to_library_rows_without_switching_sender() {
        let mut lib = Library::default();
        lib.categories.push(Category {
            id: "a".into(),
            name: "测试".into(),
        });
        lib.messages = (0..30)
            .map(|n| Message {
                text: format!("消息{n}"),
                category: if n % 2 == 0 { "a" } else { UNCATEGORIZED }.into(),
            })
            .collect();
        let mut view = View::new(Session::new(lib).unwrap(), &[]);
        view.filter = "a".into();
        view.search(String::new());
        view.scroll(2);
        assert_eq!(view.row_at(200., ROW_Y + 3.), Some(4));
        assert_eq!(view.session.preview(2), [0, 1]);
        view.marked.extend([4, 6]);
        view.session
            .apply(
                Change::Move(view.marked.iter().copied().collect(), UNCATEGORIZED.into()),
                |_| Ok(()),
            )
            .unwrap();
        view.reload(&[]);
        assert!(view.marked.is_empty());
        assert_eq!(view.rows.len(), 13);
        assert_eq!(view.row_at(200., ROW_Y + 3.), Some(8));
        view.session
            .apply(Change::Remove("a".into()), |_| Ok(()))
            .unwrap();
        view.reload(&[]);
        assert_eq!(view.filter, ALL);
        assert_eq!(view.rows.len(), 30);
    }

    #[test]
    fn set_filter_and_query_refreshes_fold_cache_after_revision_change() {
        let mut lib = Library::default();
        lib.categories.push(Category {
            id: "a".into(),
            name: "A".into(),
        });
        lib.messages = vec![
            Message {
                text: "Hello Mid".into(),
                category: "a".into(),
            },
            Message {
                text: "Push Site".into(),
                category: UNCATEGORIZED.into(),
            },
        ];
        let mut view = View::new(Session::new(lib).unwrap(), &[]);
        view.set_filter_and_query("a".into(), "HELLO".into());
        assert_eq!(view.rows, [0]);
        assert_eq!(view.folded_revision, Some(0));

        view.session
            .apply(Change::Edit(vec![(0, "Hold Flank".into())]), |_| Ok(()))
            .unwrap();
        view.set_filter_and_query("a".into(), "flank".into());
        assert_eq!(view.rows, [0]);
        assert_eq!(view.folded_revision, Some(1));

        view.set_filter_and_query("a".into(), "hello".into());
        assert!(view.rows.is_empty());
    }
}
