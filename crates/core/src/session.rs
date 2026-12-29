use crate::{ALL, Category, Library, Message, UNCATEGORIZED};
use std::collections::{HashMap, HashSet};
use std::io::{self, Error, ErrorKind};
use std::sync::Arc;

#[derive(Default)]
struct Cursor {
    rows: Vec<usize>,
    position: usize,
}

pub enum Change {
    Create(Category),
    Rename(String, String),
    Remove(String),
    Append(String, Vec<String>),
    Edit(Vec<(usize, String)>),
    Replace(usize, Message),
    Delete(Vec<usize>),
    /// Clear a whole category (or ALL), independently of the list search.
    Clear(String),
    Move(Vec<usize>, String),
    Swap(usize, usize),
    Restore(Library),
    ImportPack {
        categories: Vec<Category>,
        messages: Vec<Message>,
    },
}

pub struct Session {
    library: Arc<Library>,
    groups: HashMap<String, Cursor>,
    selected: Vec<String>,
    turn: usize,
    revision: u64,
}

impl Session {
    pub fn new(library: Library) -> Result<Self, &'static str> {
        library.validate()?;
        let groups = Self::index(&library);
        Ok(Self {
            library: Arc::new(library),
            groups,
            selected: vec![],
            turn: 0,
            revision: 0,
        })
    }

    fn index(library: &Library) -> HashMap<String, Cursor> {
        let mut groups: HashMap<_, _> = library
            .categories
            .iter()
            .map(|c| (c.id.clone(), Cursor::default()))
            .collect();
        for (i, m) in library.messages.iter().enumerate() {
            groups
                .get_mut(&m.category)
                .expect("validated category")
                .rows
                .push(i);
        }
        groups.insert(
            ALL.into(),
            Cursor {
                rows: (0..library.messages.len()).collect(),
                position: 0,
            },
        );
        groups
    }
    pub fn library(&self) -> &Library {
        &self.library
    }
    /// Readers can keep the exact committed version without copying message strings.
    pub fn snapshot(&self) -> Arc<Library> {
        Arc::clone(&self.library)
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// A failed validation or disk write must leave every live cursor intact.
    pub fn apply(
        &mut self,
        change: Change,
        persist: impl FnOnce(&Library) -> io::Result<()>,
    ) -> io::Result<bool> {
        self.apply_with_previous(change, |_, candidate| persist(candidate))
    }

    pub fn apply_with_previous(
        &mut self,
        change: Change,
        persist: impl FnOnce(&Library, &Library) -> io::Result<()>,
    ) -> io::Result<bool> {
        let mut next = self.library().clone();
        let mut reset = HashSet::new();
        let bad_row = || Error::new(ErrorKind::InvalidInput, "消息行不存在");
        let bad_category = || Error::new(ErrorKind::InvalidInput, "类别不存在或无法修改内置类别");
        match change {
            Change::Restore(value) => {
                next = value;
                reset.extend(self.groups.keys().cloned());
            }
            Change::ImportPack {
                categories,
                messages,
            } => {
                for mut category in categories {
                    category.name = category.name.trim().into();
                    reset.insert(category.id.clone());
                    next.categories.push(category);
                }
                if !messages.is_empty() {
                    reset.insert(ALL.into());
                }
                for message in messages {
                    reset.insert(message.category.clone());
                    next.messages.push(message);
                }
            }
            Change::Create(mut category) => {
                category.name = category.name.trim().into();
                next.categories.push(category)
            }
            Change::Rename(id, name) => {
                if id == UNCATEGORIZED {
                    return Err(bad_category());
                }
                next.categories
                    .iter_mut()
                    .find(|c| c.id == id)
                    .ok_or_else(bad_category)?
                    .name = name.trim().into();
            }
            Change::Remove(id) => {
                if id == UNCATEGORIZED || id == ALL || !self.groups.contains_key(&id) {
                    return Err(bad_category());
                }
                next.categories.retain(|c| c.id != id);
                next.selected_categories.retain(|c| c != &id);
                for m in &mut next.messages {
                    if m.category == id {
                        m.category = UNCATEGORIZED.into()
                    }
                }
                reset.insert(UNCATEGORIZED.into());
            }
            Change::Append(mut id, texts) => {
                if id == ALL {
                    id = UNCATEGORIZED.into()
                }
                if !self.groups.contains_key(&id) {
                    return Err(bad_category());
                }
                next.messages.extend(texts.into_iter().map(|text| Message {
                    text,
                    category: id.clone(),
                }));
                reset.extend([id, ALL.into()]);
            }
            Change::Replace(row, message) => {
                let previous = next.messages.get_mut(row).ok_or_else(bad_row)?;
                reset.extend([
                    ALL.into(),
                    previous.category.clone(),
                    message.category.clone(),
                ]);
                *previous = message;
            }
            Change::Edit(edits) => {
                for (row, text) in edits {
                    let m = next.messages.get_mut(row).ok_or_else(bad_row)?;
                    reset.insert(m.category.clone());
                    m.text = text;
                }
                reset.insert(ALL.into());
            }
            Change::Clear(id) => {
                if !self.groups.contains_key(&id) {
                    return Err(bad_category());
                }
                if id == ALL {
                    next.messages.clear();
                    reset.extend(self.groups.keys().cloned());
                } else {
                    next.messages.retain(|m| m.category != id);
                    reset.extend([id, ALL.into()]);
                }
            }
            Change::Delete(rows) => {
                let rows: HashSet<_> = rows.into_iter().collect();
                for &i in &rows {
                    reset.insert(next.messages.get(i).ok_or_else(bad_row)?.category.clone());
                }
                next.messages = next
                    .messages
                    .into_iter()
                    .enumerate()
                    .filter_map(|(i, m)| (!rows.contains(&i)).then_some(m))
                    .collect();
                reset.insert(ALL.into());
            }
            Change::Move(rows, id) => {
                if id == ALL || !self.groups.contains_key(&id) {
                    return Err(bad_category());
                }
                for i in rows {
                    let m = next.messages.get_mut(i).ok_or_else(bad_row)?;
                    reset.insert(std::mem::replace(&mut m.category, id.clone()));
                }
                reset.extend([id, ALL.into()]);
            }
            Change::Swap(a, b) => {
                for i in [a, b] {
                    reset.insert(next.messages.get(i).ok_or_else(bad_row)?.category.clone());
                }
                next.messages.swap(a, b);
                reset.insert(ALL.into());
            }
        }
        if next == *self.library {
            return Ok(false);
        }
        next.validate()
            .map_err(|e| Error::new(ErrorKind::InvalidData, e))?;
        let mut groups = Self::index(&next);
        for (id, group) in &mut groups {
            if !reset.contains(id)
                && let Some(old) = self.groups.get(id)
            {
                group.position = old.position % group.rows.len().max(1);
            }
        }
        persist(&self.library, &next)?;
        self.library = Arc::new(next);
        self.groups = groups;
        self.revision += 1;
        Ok(true)
    }
    pub fn selected(&self) -> &[String] {
        &self.selected
    }
    pub fn available(&self, id: &str) -> bool {
        self.groups.get(id).is_some_and(|g| !g.rows.is_empty())
    }
    pub fn count(&self, id: &str) -> usize {
        self.groups.get(id).map_or(0, |g| g.rows.len())
    }
    /// Current category, one-based position and size. An invalid selection cannot send.
    pub fn progress(&self) -> Option<(&str, usize, usize)> {
        self.preview(1).first()?;
        let id = self.selected.get(self.turn).map_or(ALL, String::as_str);
        let group = &self.groups[id];
        Some((id, group.position + 1, group.rows.len()))
    }

    pub fn select(&mut self, ids: &[String]) -> Result<(), &'static str> {
        let mut seen = HashSet::new();
        if ids
            .iter()
            .any(|id| id == ALL || !seen.insert(id) || !self.available(id))
        {
            return Err("轮盘只能选择有效且有消息的类别，每个类别只能选择一次");
        }
        self.selected = ids.to_vec();
        self.turn = 0;
        Ok(())
    }

    fn rows(&self, order: &[String], turn: usize, count: usize) -> Vec<usize> {
        if order.iter().any(|id| !self.available(id)) || !self.available(ALL) {
            return vec![];
        }
        let len = order.len().max(1);
        (0..count)
            .map(|n| {
                let id = order.get((turn + n) % len).map_or(ALL, String::as_str);
                let group = &self.groups[id];
                group.rows[(group.position + n / len) % group.rows.len()]
            })
            .collect()
    }

    pub fn preview(&self, count: usize) -> Vec<usize> {
        self.rows(&self.selected, self.turn, count)
    }
    pub fn draft_preview(&self, order: &[String]) -> Vec<usize> {
        self.rows(order, 0, 5)
    }

    pub fn advance(&mut self) -> Option<usize> {
        let row = *self.preview(1).first()?;
        let id = self.selected.get(self.turn).map_or(ALL, String::as_str);
        let group = self.groups.get_mut(id)?;
        group.position = (group.position + 1) % group.rows.len();
        self.turn = (self.turn + 1) % self.selected.len().max(1);
        Some(row)
    }
}
