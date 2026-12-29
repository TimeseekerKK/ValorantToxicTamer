use caseless::default_case_fold_str;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use unicode_general_category::{GeneralCategory::*, get_general_category};

pub const ALL: &str = "all";
pub const UNCATEGORIZED: &str = "uncategorized";

#[derive(Clone, Debug, Serialize, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Category {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Message {
    pub text: String,
    pub category: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Library {
    pub version: u8,
    pub categories: Vec<Category>,
    pub messages: Vec<Message>,
    // Kept for compatibility. Current selection belongs to Session.
    pub selected_categories: Vec<String>,
}

impl Default for Library {
    fn default() -> Self {
        Self {
            version: 2,
            categories: vec![Category {
                id: UNCATEGORIZED.into(),
                name: "未分类".into(),
            }],
            messages: vec![],
            selected_categories: vec![ALL.into()],
        }
    }
}

pub fn fold_text(text: &str) -> String {
    default_case_fold_str(text)
}

pub fn validate_message(text: &str) -> Result<(), &'static str> {
    if text.trim().is_empty()
        || text.chars().any(|c| {
            matches!(
                get_general_category(c),
                Control | Surrogate | LineSeparator | ParagraphSeparator
            )
        })
    {
        return Err("消息必须是非空单行文本，不能包含控制字符");
    }
    Ok(())
}

pub fn validate_category_name(name: &str) -> Result<(), &'static str> {
    if name.trim() != name
        || !(1..=40).contains(&name.chars().count())
        || name.chars().any(|ch| {
            matches!(
                get_general_category(ch),
                Control | Format | PrivateUse | Surrogate | Unassigned
            )
        })
    {
        return Err("类别名称无效");
    }
    Ok(())
}

impl Library {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.version != 2 {
            return Err("消息库版本不受支持");
        }
        let mut ids = HashSet::new();
        let mut names = HashSet::from(["全部消息".to_owned()]);
        for c in &self.categories {
            if c.id.is_empty()
                || c.id == ALL
                || !ids.insert(c.id.as_str())
                || !names.insert(default_case_fold_str(&c.name))
                || (c.id == UNCATEGORIZED) != (c.name == "未分类")
            {
                return Err("类别重复或内置类别无效");
            }
            validate_category_name(&c.name)?;
        }
        if !ids.contains(UNCATEGORIZED) {
            return Err("缺少未分类类别");
        }
        for m in &self.messages {
            if !ids.contains(m.category.as_str()) {
                return Err("消息所属类别不存在");
            }
            validate_message(&m.text)?;
        }
        let mut seen = HashSet::new();
        for id in &self.selected_categories {
            if !seen.insert(id)
                || !(ids.contains(id.as_str())
                    || (id == ALL && self.selected_categories.len() == 1))
            {
                return Err("历史发送类别无效");
            }
        }
        Ok(())
    }

    pub fn search(&self, query: &str, category: &str) -> Vec<usize> {
        self.search_exact(query.trim(), category)
    }

    pub fn search_exact(&self, query: &str, category: &str) -> Vec<usize> {
        let key = default_case_fold_str(query);
        self.messages
            .iter()
            .enumerate()
            .filter_map(|(i, m)| {
                ((category == ALL || category == m.category)
                    && (key.is_empty() || default_case_fold_str(&m.text).contains(&key)))
                .then_some(i)
            })
            .collect()
    }

    pub fn category_name(&self, id: &str) -> Option<&str> {
        if id == ALL {
            return Some("全部消息");
        }
        self.categories
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.name.as_str())
    }
}
