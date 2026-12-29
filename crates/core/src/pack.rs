use crate::{
    Category, Library, Message, UNCATEGORIZED, fold_text, validate_category_name, validate_message,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use unicode_general_category::{GeneralCategory::*, get_general_category};

pub const PACK_FORMAT: &str = "vtt-pack";
pub const PACK_SCHEMA: u32 = 1;
pub const MAX_PACK_BYTES: usize = 1024 * 1024;
pub const MAX_PACK_CATEGORIES: usize = 20;
pub const MAX_PACK_MESSAGES: usize = 2_000;
pub const MAX_PACK_TAGS: usize = 5;
pub const PACK_PRESET_TAGS: &[&str] = &["优雅回怼", "整活玩梗"];

fn default_pack_version() -> String {
    "1.0.0".into()
}

fn default_pack_license() -> String {
    "CC0-1.0".into()
}

#[derive(Clone, Debug, Serialize, Deserialize, Eq, PartialEq)]
pub struct PackMeta {
    pub id: String,
    pub name: String,
    pub author: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default = "default_pack_version")]
    pub pack_version: String,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default = "default_pack_license")]
    pub license: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Eq, PartialEq)]
pub struct PackCategory {
    pub name: String,
    pub messages: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Eq, PartialEq)]
pub struct Pack {
    pub format: String,
    pub schema: u32,
    pub meta: PackMeta,
    pub categories: Vec<PackCategory>,
    #[serde(default)]
    pub recommended_wheel: Vec<String>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum ConflictStrategy {
    Merge,
    Rename,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackCategorySummary {
    pub index: usize,
    pub name: String,
    pub message_count: usize,
    pub conflict_category_id: Option<String>,
    pub existing_count: usize,
    pub duplicate_count: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackPreviewRow {
    pub category_index: usize,
    pub category_name: String,
    pub text: String,
    pub duplicate: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackAnalysis {
    pub categories: Vec<PackCategorySummary>,
    pub rows: Vec<PackPreviewRow>,
    pub total_messages: usize,
    pub duplicate_messages: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackImportOptions {
    pub selected_categories: Vec<usize>,
    pub conflict: ConflictStrategy,
    pub skip_duplicates: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackImportPlan {
    pub new_categories: Vec<Category>,
    pub messages: Vec<Message>,
    pub imported_category_ids: Vec<String>,
    pub recommended_wheel_ids: Vec<String>,
    pub skipped_duplicates: usize,
}

fn validate_single_line_field(
    value: &str,
    min_chars: usize,
    max_chars: usize,
    err: &'static str,
) -> Result<(), &'static str> {
    if value.trim() != value {
        return Err(err);
    }
    let count = value.chars().count();
    if count < min_chars || count > max_chars {
        return Err(err);
    }
    if value.chars().any(|ch| {
        matches!(
            get_general_category(ch),
            Control
                | Format
                | PrivateUse
                | Surrogate
                | Unassigned
                | LineSeparator
                | ParagraphSeparator
        )
    }) {
        return Err(err);
    }
    Ok(())
}

pub fn validate_pack_id(id: &str) -> Result<(), &'static str> {
    if !(1..=64).contains(&id.len())
        || id.starts_with(['-', '_'])
        || id.ends_with(['-', '_'])
        || !id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
    {
        return Err("语录包 ID 需为 1-64 位小写字母、数字、连字符或下划线");
    }
    Ok(())
}

pub fn slugify_pack_id(name: &str, fallback: &str) -> String {
    let mut slug = String::new();
    let mut prev_dash = false;
    for ch in name.chars() {
        let lower = ch.to_ascii_lowercase();
        if lower.is_ascii_lowercase() || lower.is_ascii_digit() {
            slug.push(lower);
            prev_dash = false;
        } else if !slug.is_empty() && !prev_dash {
            slug.push('-');
            prev_dash = true;
        }
        if slug.len() >= 48 {
            break;
        }
    }
    let trimmed = slug.trim_matches(['-', '_']).to_string();
    if validate_pack_id(&trimmed).is_ok() {
        trimmed
    } else {
        fallback.to_owned()
    }
}

fn unique_renamed_category(base: &str, existing_folded: &mut HashSet<String>) -> String {
    let base = base.trim();
    for suffix_num in 2usize..=9999 {
        let suffix = format!(" ({suffix_num})");
        let suffix_chars = suffix.chars().count();
        let max_prefix = 40usize.saturating_sub(suffix_chars);
        let prefix: String = base.chars().take(max_prefix).collect();
        let candidate = format!("{}{}", prefix.trim_end(), suffix);
        let folded = fold_text(&candidate);
        if candidate != "全部消息"
            && candidate != "未分类"
            && validate_category_name(&candidate).is_ok()
            && existing_folded.insert(folded)
        {
            return candidate;
        }
    }
    let fallback = format!("导入类别-{}", existing_folded.len() + 1);
    existing_folded.insert(fold_text(&fallback));
    fallback
}

impl Pack {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.format != PACK_FORMAT {
            return Err("不是有效的语录包文件（缺少 vtt-pack 标识）");
        }
        if self.schema > PACK_SCHEMA {
            return Err("语录包格式版本较新，请先更新软件后再导入");
        }
        if self.schema != PACK_SCHEMA {
            return Err("语录包格式版本不受支持");
        }
        validate_pack_id(&self.meta.id)?;
        validate_single_line_field(&self.meta.name, 1, 40, "语录包名称需为 1-40 字有效单行文本")?;
        validate_single_line_field(&self.meta.author, 1, 32, "作者名称需为 1-32 字有效单行文本")?;
        validate_single_line_field(
            &self.meta.description,
            0,
            200,
            "语录包简介不能超过 200 字，且不能包含控制字符或换行",
        )?;
        validate_single_line_field(
            &self.meta.pack_version,
            1,
            24,
            "语录包版本号需为 1-24 字有效单行文本",
        )?;
        if self.meta.pack_version.chars().any(char::is_whitespace) {
            return Err("语录包版本号不能包含空格");
        }
        if !self.meta.updated_at.is_empty() {
            validate_single_line_field(&self.meta.updated_at, 1, 32, "更新时间格式无效")?;
        }
        if !self.meta.license.is_empty() {
            validate_single_line_field(&self.meta.license, 1, 32, "许可协议字段无效")?;
        }
        if self.meta.tags.len() > MAX_PACK_TAGS {
            return Err("语录包最多只能包含 5 个标签");
        }
        let mut seen_tags = HashSet::new();
        for tag in &self.meta.tags {
            validate_single_line_field(tag, 1, 16, "标签需为 1-16 字有效单行文本")?;
            if !seen_tags.insert(fold_text(tag)) {
                return Err("语录包标签不能重复");
            }
        }
        if self.categories.is_empty() || self.categories.len() > MAX_PACK_CATEGORIES {
            return Err("语录包需包含 1-20 个分类");
        }
        let mut category_names = HashSet::new();
        let mut total_messages = 0usize;
        for category in &self.categories {
            if category.name == "全部消息" {
                return Err("语录包分类名不能使用内置名称「全部消息」");
            }
            validate_category_name(&category.name)?;
            if !category_names.insert(fold_text(&category.name)) {
                return Err("语录包内存在重复分类名");
            }
            if category.messages.is_empty() {
                return Err("语录包内不能包含空分类");
            }
            total_messages += category.messages.len();
            if total_messages > MAX_PACK_MESSAGES {
                return Err("单个语录包最多包含 2000 条消息");
            }
            for text in &category.messages {
                validate_message(text)?;
            }
        }
        if self.recommended_wheel.len() > 6 {
            return Err("推荐轮盘预设最多包含 6 个分类");
        }
        let mut wheel_seen = HashSet::new();
        for name in &self.recommended_wheel {
            let folded = fold_text(name);
            if !category_names.contains(&folded) || !wheel_seen.insert(folded) {
                return Err("推荐轮盘预设引用了无效或重复的分类名");
            }
        }
        Ok(())
    }

    pub fn message_count(&self) -> usize {
        self.categories.iter().map(|c| c.messages.len()).sum()
    }

    pub fn sample_messages(&self, limit: usize) -> Vec<String> {
        self.categories
            .iter()
            .flat_map(|c| c.messages.iter())
            .take(limit)
            .cloned()
            .collect()
    }

    pub fn share_intro(&self) -> String {
        let mut lines = Vec::new();
        lines.push(format!(
            "【语录包】{} (v{})",
            self.meta.name, self.meta.pack_version
        ));
        let tags = if self.meta.tags.is_empty() {
            "无".to_string()
        } else {
            self.meta
                .tags
                .iter()
                .map(|t| format!("#{t}"))
                .collect::<Vec<_>>()
                .join(" ")
        };
        lines.push(format!("作者：{} | 标签：{}", self.meta.author, tags));
        if !self.meta.description.is_empty() {
            lines.push(format!("简介：{}", self.meta.description));
        }
        let cat_names = self
            .categories
            .iter()
            .map(|c| c.name.as_str())
            .collect::<Vec<_>>()
            .join("、");
        lines.push(format!(
            "内容概览：{} 个分类，共 {} 条（{}）",
            self.categories.len(),
            self.message_count(),
            cat_names
        ));
        let samples = self.sample_messages(7);
        if !samples.is_empty() {
            lines.push("精选示例：".into());
            for sample in samples {
                lines.push(format!("- {sample}"));
            }
        }
        lines.push(
            "使用方式：在 ValorantToxicTamer「语录广场 → 本地导入」选择附带的 .vttpack.json 文件即可预览并合并导入。"
                .into(),
        );
        lines.join("\n")
    }

    pub fn analyze(&self, library: &Library) -> PackAnalysis {
        let existing_by_name: HashMap<String, (&str, usize)> = library
            .categories
            .iter()
            .map(|c| {
                let count = library
                    .messages
                    .iter()
                    .filter(|m| m.category == c.id)
                    .count();
                (fold_text(&c.name), (c.id.as_str(), count))
            })
            .collect();

        let mut seen_messages: HashSet<&str> =
            library.messages.iter().map(|m| m.text.as_str()).collect();

        let mut categories = Vec::with_capacity(self.categories.len());
        let mut rows = Vec::with_capacity(self.message_count());
        let mut duplicate_messages = 0usize;

        for (index, cat) in self.categories.iter().enumerate() {
            let (conflict_category_id, existing_count) = existing_by_name
                .get(&fold_text(&cat.name))
                .map_or((None, 0), |(id, count)| (Some((*id).to_owned()), *count));
            let mut cat_duplicates = 0usize;
            for text in &cat.messages {
                let duplicate = !seen_messages.insert(text.as_str());
                if duplicate {
                    cat_duplicates += 1;
                    duplicate_messages += 1;
                }
                rows.push(PackPreviewRow {
                    category_index: index,
                    category_name: cat.name.clone(),
                    text: text.clone(),
                    duplicate,
                });
            }
            categories.push(PackCategorySummary {
                index,
                name: cat.name.clone(),
                message_count: cat.messages.len(),
                conflict_category_id,
                existing_count,
                duplicate_count: cat_duplicates,
            });
        }

        let total_messages = rows.len();
        PackAnalysis {
            categories,
            rows,
            total_messages,
            duplicate_messages,
        }
    }

    pub fn plan_import(
        &self,
        library: &Library,
        options: &PackImportOptions,
        mut next_id: impl FnMut() -> String,
    ) -> Result<PackImportPlan, &'static str> {
        self.validate()?;
        let selected: HashSet<usize> = if options.selected_categories.is_empty() {
            (0..self.categories.len()).collect()
        } else {
            let mut set = HashSet::new();
            for &idx in &options.selected_categories {
                if idx >= self.categories.len() {
                    return Err("所选语录包分类超出范围");
                }
                set.insert(idx);
            }
            set
        };
        if selected.is_empty() {
            return Err("请至少选择一个分类导入");
        }

        let mut existing_by_name: HashMap<String, String> = library
            .categories
            .iter()
            .map(|c| (fold_text(&c.name), c.id.clone()))
            .collect();
        let mut existing_folded: HashSet<String> = existing_by_name.keys().cloned().collect();
        existing_folded.insert(fold_text("全部消息"));
        let mut existing_ids: HashSet<String> =
            library.categories.iter().map(|c| c.id.clone()).collect();
        let mut seen_messages: HashSet<String> =
            library.messages.iter().map(|m| m.text.clone()).collect();

        let mut new_categories = Vec::new();
        let mut messages = Vec::new();
        let mut imported_category_ids = Vec::new();
        let mut name_to_target_id: HashMap<String, String> = HashMap::new();
        let mut skipped_duplicates = 0usize;

        for (idx, cat) in self.categories.iter().enumerate() {
            if !selected.contains(&idx) {
                continue;
            }
            let folded = fold_text(&cat.name);
            let target_id = match (existing_by_name.get(&folded), options.conflict) {
                (Some(existing_id), ConflictStrategy::Merge) => existing_id.clone(),
                (Some(_), ConflictStrategy::Rename) => {
                    let renamed = unique_renamed_category(&cat.name, &mut existing_folded);
                    let id = allocate_unique_id(&mut existing_ids, &mut next_id);
                    existing_by_name.insert(fold_text(&renamed), id.clone());
                    new_categories.push(Category {
                        id: id.clone(),
                        name: renamed,
                    });
                    id
                }
                (None, _) => {
                    if cat.name == "未分类" {
                        UNCATEGORIZED.to_owned()
                    } else {
                        let id = allocate_unique_id(&mut existing_ids, &mut next_id);
                        existing_folded.insert(folded.clone());
                        existing_by_name.insert(folded.clone(), id.clone());
                        new_categories.push(Category {
                            id: id.clone(),
                            name: cat.name.clone(),
                        });
                        id
                    }
                }
            };
            name_to_target_id.insert(folded, target_id.clone());
            if !imported_category_ids.contains(&target_id) {
                imported_category_ids.push(target_id.clone());
            }

            for text in &cat.messages {
                let inserted = seen_messages.insert(text.clone());
                if !inserted && options.skip_duplicates {
                    skipped_duplicates += 1;
                    continue;
                }
                messages.push(Message {
                    text: text.clone(),
                    category: target_id.clone(),
                });
            }
        }

        let mut recommended_wheel_ids = Vec::new();
        for name in &self.recommended_wheel {
            if let Some(id) = name_to_target_id.get(&fold_text(name))
                && !recommended_wheel_ids.contains(id)
            {
                recommended_wheel_ids.push(id.clone());
            }
        }

        Ok(PackImportPlan {
            new_categories,
            messages,
            imported_category_ids,
            recommended_wheel_ids,
            skipped_duplicates,
        })
    }
}

fn allocate_unique_id(
    existing_ids: &mut HashSet<String>,
    next_id: &mut impl FnMut() -> String,
) -> String {
    loop {
        let id = next_id();
        if !id.is_empty()
            && id != crate::ALL
            && id != UNCATEGORIZED
            && existing_ids.insert(id.clone())
        {
            return id;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_pack() -> Pack {
        Pack {
            format: PACK_FORMAT.into(),
            schema: PACK_SCHEMA,
            meta: PackMeta {
                id: "calm-pack".into(),
                name: "优雅回怼示例".into(),
                author: "TimeseekerKK".into(),
                description: "测试语录包".into(),
                tags: vec!["优雅回怼".into(), "整活玩梗".into()],
                pack_version: "1.0.0".into(),
                updated_at: "2026-12-29".into(),
                license: "CC0-1.0".into(),
            },
            categories: vec![
                PackCategory {
                    name: "优雅回怼".into(),
                    messages: vec!["你这枪法很艺术".into(), "别急，下把看你发挥".into()],
                },
                PackCategory {
                    name: "整活玩梗".into(),
                    messages: vec!["这把经济局纯靠信仰".into()],
                },
            ],
            recommended_wheel: vec!["优雅回怼".into(), "整活玩梗".into()],
        }
    }

    #[test]
    fn pack_validation_rejects_invalid_fields() {
        let pack = sample_pack();
        pack.validate().unwrap();

        let mut future = sample_pack();
        future.schema = 2;
        assert!(future.validate().is_err());

        let mut bad_tag = sample_pack();
        bad_tag.meta.tags = vec!["优雅回怼".into(), "优雅回怼".into()];
        assert!(bad_tag.validate().is_err());
    }

    #[test]
    fn analyze_and_plan_import_merge_and_rename() {
        let mut lib = Library::default();
        lib.categories.push(Category {
            id: "cat-1".into(),
            name: "优雅回怼".into(),
        });
        lib.messages.push(Message {
            text: "你这枪法很艺术".into(),
            category: "cat-1".into(),
        });

        let pack = sample_pack();
        let analysis = pack.analyze(&lib);
        assert_eq!(analysis.total_messages, 3);
        assert_eq!(analysis.duplicate_messages, 1);
        assert_eq!(
            analysis.categories[0].conflict_category_id.as_deref(),
            Some("cat-1")
        );
        assert_eq!(analysis.categories[0].duplicate_count, 1);

        let mut seq = 10usize;
        let merge_plan = pack
            .plan_import(
                &lib,
                &PackImportOptions {
                    selected_categories: vec![0, 1],
                    conflict: ConflictStrategy::Merge,
                    skip_duplicates: true,
                },
                || {
                    seq += 1;
                    format!("gen-{seq}")
                },
            )
            .unwrap();
        assert_eq!(merge_plan.new_categories.len(), 1);
        assert_eq!(merge_plan.new_categories[0].name, "整活玩梗");
        assert_eq!(merge_plan.messages.len(), 2);
        assert_eq!(merge_plan.skipped_duplicates, 1);
        assert_eq!(merge_plan.recommended_wheel_ids, vec!["cat-1", "gen-11"]);

        let rename_plan = pack
            .plan_import(
                &lib,
                &PackImportOptions {
                    selected_categories: vec![0],
                    conflict: ConflictStrategy::Rename,
                    skip_duplicates: false,
                },
                || {
                    seq += 1;
                    format!("gen-{seq}")
                },
            )
            .unwrap();
        assert_eq!(rename_plan.new_categories.len(), 1);
        assert_eq!(rename_plan.new_categories[0].name, "优雅回怼 (2)");
        assert_eq!(rename_plan.messages.len(), 2);
        assert_eq!(rename_plan.skipped_duplicates, 0);
    }

    #[test]
    fn share_intro_contains_metadata_and_samples() {
        let mut pack = sample_pack();
        pack.categories[0].messages = (1..=8).map(|i| format!("示例消息{i}")).collect();
        let intro = pack.share_intro();
        assert!(intro.contains("优雅回怼示例 (v1.0.0)"));
        assert!(intro.contains("#优雅回怼 #整活玩梗"));
        assert!(intro.contains("- 示例消息1"));
        assert!(intro.contains("- 示例消息7"));
        assert!(!intro.contains("- 示例消息8"));
    }
}
