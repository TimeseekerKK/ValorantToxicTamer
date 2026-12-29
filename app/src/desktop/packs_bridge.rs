//! Desktop bridge state and RPC helpers for the community quote packs hub.
use super::*;
use crate::packs::{self, PackIndex};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
};
use vtt_core::{
    ALL, Change, ConflictStrategy, Library, PACK_FORMAT, PACK_PRESET_TAGS, PACK_SCHEMA, Pack,
    PackAnalysis, PackCategory, PackImportOptions, PackMeta, UNCATEGORIZED, WheelSettings,
    fold_text, slugify_pack_id,
};

struct LoadedPreview {
    source: String,
    label: String,
    pack_id_for_cache: Option<String>,
    snapshot: Arc<Library>,
    pack: Pack,
    analysis: PackAnalysis,
}

pub(super) struct WebPacks {
    index_worker: Option<JoinHandle<std::result::Result<PackIndex, String>>>,
    index_cancel: Arc<AtomicBool>,
    index: Option<PackIndex>,
    index_error: Option<String>,
    cache: HashMap<String, Pack>,
    preview_worker: Option<JoinHandle<std::result::Result<LoadedPreview, String>>>,
    preview_cancel: Arc<AtomicBool>,
    preview_loading_source: Option<String>,
    preview_loading_label: Option<String>,
    preview: Option<LoadedPreview>,
    preview_error: Option<String>,
}

impl Drop for WebPacks {
    fn drop(&mut self) {
        self.index_cancel.store(true, Ordering::Relaxed);
        self.preview_cancel.store(true, Ordering::Relaxed);
    }
}

impl WebPacks {
    pub(super) fn new() -> Self {
        Self {
            index_worker: None,
            index_cancel: Arc::new(AtomicBool::new(false)),
            index: None,
            index_error: None,
            cache: HashMap::new(),
            preview_worker: None,
            preview_cancel: Arc::new(AtomicBool::new(false)),
            preview_loading_source: None,
            preview_loading_label: None,
            preview: None,
            preview_error: None,
        }
    }

    pub(super) fn poll(&mut self, app: &mut Desktop) {
        if let Some(worker) = &self.index_worker
            && worker.is_finished()
        {
            let res = self
                .index_worker
                .take()
                .expect("index worker")
                .join()
                .unwrap_or_else(|_| Err("加载语录广场目录的任务异常退出。".into()));
            match res {
                Ok(index) => {
                    self.index = Some(index);
                    self.index_error = None;
                    app.journal.event("packs", "广场目录已加载");
                }
                Err(e) => {
                    self.index_error = Some(e);
                    app.journal.event("packs", "广场目录加载失败");
                }
            }
        }
        if let Some(worker) = &self.preview_worker
            && worker.is_finished()
        {
            let res = self
                .preview_worker
                .take()
                .expect("preview worker")
                .join()
                .unwrap_or_else(|_| Err("加载语录包预览的任务异常退出。".into()));
            self.preview_loading_source = None;
            self.preview_loading_label = None;
            match res {
                Ok(loaded) => {
                    if let Some(id) = &loaded.pack_id_for_cache {
                        self.cache.insert(id.clone(), loaded.pack.clone());
                    }
                    self.preview = Some(loaded);
                    self.preview_error = None;
                }
                Err(e) => {
                    self.preview = None;
                    self.preview_error = Some(e);
                }
            }
        }
    }

    pub(super) fn start_fetch_index(&mut self, app: &mut Desktop) -> Result<()> {
        if self.index_worker.is_some() {
            return Ok(());
        }
        self.index_error = None;
        self.index_cancel = Arc::new(AtomicBool::new(false));
        let cancel = Arc::clone(&self.index_cancel);
        app.journal.event("packs", "开始加载广场目录");
        let worker = thread::Builder::new()
            .name("vtt-packs-index".into())
            .spawn(move || packs::fetch_index(&cancel).map_err(|e| e.to_string()))?;
        self.index_worker = Some(worker);
        Ok(())
    }

    pub(super) fn close_preview(&mut self) {
        self.preview_cancel.store(true, Ordering::Relaxed);
        self.preview_worker = None;
        self.preview_loading_source = None;
        self.preview_loading_label = None;
        self.preview = None;
        self.preview_error = None;
    }

    pub(super) fn start_preview_online(&mut self, app: &mut Desktop, id: &str) -> Result<()> {
        let entry = self
            .index
            .as_ref()
            .and_then(|idx| idx.packs.iter().find(|p| p.id == id))
            .cloned()
            .ok_or("未在广场目录中找到该语录包，请先刷新列表。")?;
        self.close_preview();
        let snapshot = app.view.session.snapshot();
        if let Some(cached) = self.cache.get(id).cloned() {
            let analysis = cached.analyze(&snapshot);
            self.preview = Some(LoadedPreview {
                source: "online".into(),
                label: entry.name,
                pack_id_for_cache: None,
                snapshot,
                pack: cached,
                analysis,
            });
            return Ok(());
        }
        self.preview_cancel = Arc::new(AtomicBool::new(false));
        let cancel = Arc::clone(&self.preview_cancel);
        let label = entry.name.clone();
        let pack_id = entry.id.clone();
        self.preview_loading_source = Some("online".into());
        self.preview_loading_label = Some(label.clone());
        let worker = thread::Builder::new()
            .name("vtt-packs-detail".into())
            .spawn(move || {
                let pack = packs::fetch_pack(&entry, &cancel).map_err(|e| e.to_string())?;
                let analysis = pack.analyze(&snapshot);
                Ok(LoadedPreview {
                    source: "online".into(),
                    label,
                    pack_id_for_cache: Some(pack_id),
                    snapshot,
                    pack,
                    analysis,
                })
            })?;
        self.preview_worker = Some(worker);
        Ok(())
    }

    pub(super) fn start_preview_local_file(
        &mut self,
        app: &mut Desktop,
        path: PathBuf,
    ) -> Result<()> {
        self.close_preview();
        let snapshot = app.view.session.snapshot();
        self.preview_cancel = Arc::new(AtomicBool::new(false));
        let cancel = Arc::clone(&self.preview_cancel);
        let label = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        self.preview_loading_source = Some("local".into());
        self.preview_loading_label = Some(label.clone());
        let worker = thread::Builder::new()
            .name("vtt-packs-local".into())
            .spawn(move || {
                let file = fs::File::open(&path).map_err(|e| e.to_string())?;
                let pack = vtt_storage::read_pack(file, || cancel.load(Ordering::Relaxed))
                    .map_err(|e| e.to_string())?;
                let analysis = pack.analyze(&snapshot);
                Ok(LoadedPreview {
                    source: "local".into(),
                    label,
                    pack_id_for_cache: None,
                    snapshot,
                    pack,
                    analysis,
                })
            })?;
        self.preview_worker = Some(worker);
        Ok(())
    }

    pub(super) fn load_preview_local_text(
        &mut self,
        app: &mut Desktop,
        filename: String,
        content: &str,
    ) -> Result<()> {
        self.close_preview();
        let snapshot = app.view.session.snapshot();
        let pack = vtt_storage::read_pack_bytes(content.as_bytes())?;
        let analysis = pack.analyze(&snapshot);
        self.preview = Some(LoadedPreview {
            source: "local".into(),
            label: filename,
            pack_id_for_cache: None,
            snapshot,
            pack,
            analysis,
        });
        Ok(())
    }

    pub(super) fn refresh_preview_analysis(&mut self, app: &Desktop) {
        if let Some(loaded) = self.preview.as_mut() {
            let current = app.view.session.snapshot();
            if !Arc::ptr_eq(&loaded.snapshot, &current) {
                loaded.analysis = loaded.pack.analyze(&current);
                loaded.snapshot = current;
            }
        }
    }

    pub(super) fn state_json(&self, app: &Desktop) -> Value {
        let index_status = if self.index_worker.is_some() {
            "loading"
        } else if self.index_error.is_some() {
            "error"
        } else if self.index.is_some() {
            "ready"
        } else {
            "idle"
        };
        let packs_json = self.index.as_ref().map_or_else(
            || json!([]),
            |idx| {
                json!(
                    idx.packs
                        .iter()
                        .map(|p| {
                            json!({
                                "id": p.id,
                                "name": p.name,
                                "author": p.author,
                                "description": p.description,
                                "tags": p.tags,
                                "pack_version": p.pack_version,
                                "updated_at": p.updated_at,
                                "category_count": p.category_count,
                                "message_count": p.message_count,
                                "category_names": p.category_names,
                                "sample_messages": p.sample_messages,
                                "size": p.size,
                            })
                        })
                        .collect::<Vec<_>>()
                )
            },
        );
        let preview_json = if self.preview_worker.is_some() {
            json!({
                "status": "loading",
                "source": self.preview_loading_source,
                "label": self.preview_loading_label,
            })
        } else if let Some(err) = &self.preview_error {
            json!({
                "status": "error",
                "error": err,
            })
        } else if let Some(loaded) = &self.preview {
            let stale = !Arc::ptr_eq(&loaded.snapshot, &app.view.session.snapshot());
            let categories: Vec<Value> = loaded
                .analysis
                .categories
                .iter()
                .map(|c| {
                    json!({
                        "index": c.index,
                        "name": c.name,
                        "message_count": c.message_count,
                        "conflict": c.conflict_category_id.is_some(),
                        "existing_count": c.existing_count,
                        "duplicate_count": c.duplicate_count,
                    })
                })
                .collect();
            json!({
                "status": "ready",
                "source": loaded.source,
                "label": loaded.label,
                "stale": stale,
                "meta": loaded.pack.meta,
                "recommended_wheel": loaded.pack.recommended_wheel,
                "categories": categories,
                "total_messages": loaded.analysis.total_messages,
                "duplicate_messages": loaded.analysis.duplicate_messages,
                "share_intro": loaded.pack.share_intro(),
            })
        } else {
            json!({"status": "idle"})
        };

        json!({
            "index_url": packs::INDEX_URL,
            "repository": packs::REPOSITORY,
            "preset_tags": PACK_PRESET_TAGS,
            "index_status": index_status,
            "index_error": self.index_error,
            "generated_at": self.index.as_ref().map(|i| i.generated_at.as_str()).unwrap_or(""),
            "packs": packs_json,
            "preview": preview_json,
        })
    }

    pub(super) fn preview_page(
        &self,
        category_index: Option<usize>,
        query: &str,
        only_new: bool,
        offset: usize,
        limit: usize,
    ) -> Result<Value> {
        let loaded = self.preview.as_ref().ok_or("当前没有可预览的语录包。")?;
        let key = fold_text(query.trim());
        let matched: Vec<(usize, &vtt_core::PackPreviewRow)> = loaded
            .analysis
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| {
                category_index.is_none_or(|idx| row.category_index == idx)
                    && (!only_new || !row.duplicate)
                    && (key.is_empty() || fold_text(&row.text).contains(&key))
            })
            .collect();
        let total = matched.len();
        let limit = limit.clamp(1, 100);
        let offset = offset.min(total);
        let items: Vec<Value> = matched
            .into_iter()
            .skip(offset)
            .take(limit)
            .map(|(index, row)| {
                json!({
                    "row": index + 1,
                    "category_index": row.category_index,
                    "category_name": row.category_name,
                    "text": row.text,
                    "duplicate": row.duplicate,
                })
            })
            .collect();
        Ok(json!({
            "total": total,
            "offset": offset,
            "limit": limit,
            "items": items,
        }))
    }

    pub(super) fn commit_import(
        &mut self,
        hwnd: HWND,
        app: &mut Desktop,
        params: &Value,
    ) -> Result<Value> {
        if !app.view.local {
            return Err("只读预览模式不支持导入语录包。".into());
        }
        let Some(loaded) = self.preview.as_ref() else {
            return Err("没有可导入的语录包预览。".into());
        };
        if !Arc::ptr_eq(&loaded.snapshot, &app.view.session.snapshot()) {
            return Err("预览期间本地消息库已变化，请刷新预览后再导入。".into());
        }
        let selected_categories: Vec<usize> = params
            .get("selected_categories")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_u64)
                    .map(|v| v as usize)
                    .collect()
            })
            .unwrap_or_default();
        let conflict = match params.get("conflict").and_then(Value::as_str) {
            Some("rename") => ConflictStrategy::Rename,
            _ => ConflictStrategy::Merge,
        };
        let skip_duplicates = params
            .get("skip_duplicates")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let apply_wheel = params
            .get("apply_wheel")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        let options = PackImportOptions {
            selected_categories,
            conflict,
            skip_duplicates,
        };
        let mut id_error: Option<String> = None;
        let plan =
            loaded.pack.plan_import(
                app.view.session.library(),
                &options,
                || match new_category_id() {
                    Ok(id) => id,
                    Err(e) => {
                        id_error = Some(e.to_string());
                        String::new()
                    }
                },
            );
        if let Some(err) = id_error {
            return Err(err.into());
        }
        let plan = plan?;
        let new_cat_count = plan.new_categories.len();
        let added_msg_count = plan.messages.len();
        let skipped_duplicates = plan.skipped_duplicates;
        let first_category_id = plan.imported_category_ids.first().cloned();
        let wheel_ids = plan.recommended_wheel_ids.clone();
        let pack_name = loaded.pack.meta.name.clone();

        if new_cat_count == 0 && added_msg_count == 0 {
            return Err("所选分类中的所有消息均已存在，没有新增内容。".into());
        }

        app.change(Change::ImportPack {
            categories: plan.new_categories,
            messages: plan.messages,
        })?;

        let mut wheel_applied = false;
        if apply_wheel && !wheel_ids.is_empty() {
            let current_enabled = app.local.as_ref().is_some_and(|l| l.wheel.enabled);
            let mut merged = wheel_ids;
            if let Some(local) = app.local.as_ref() {
                for existing in &local.wheel.categories {
                    if merged.len() >= 6 {
                        break;
                    }
                    if !merged.contains(existing)
                        && app.view.session.library().category_name(existing).is_some()
                    {
                        merged.push(existing.clone());
                    }
                }
            }
            merged.truncate(6);
            if app
                .set_presets(
                    hwnd,
                    WheelSettings {
                        enabled: current_enabled,
                        categories: merged,
                    },
                )
                .is_ok()
            {
                wheel_applied = true;
            }
        }

        app.view.status = format!(
            "已导入语录包「{pack_name}」：新增 {added_msg_count} 条消息（新建 {new_cat_count} 个类别，跳过 {skipped_duplicates} 条重复）。"
        );
        self.refresh_preview_analysis(app);
        Ok(json!({
            "added_messages": added_msg_count,
            "new_categories": new_cat_count,
            "skipped_duplicates": skipped_duplicates,
            "first_category_id": first_category_id,
            "wheel_applied": wheel_applied,
        }))
    }
}

pub(super) struct ExportBundle {
    pub pack: Pack,
    pub pack_json: String,
    pub compact_json: String,
    pub share_intro: String,
    pub submit_link: packs::SubmitLink,
}

pub(super) fn build_export_pack(app: &Desktop, params: &Value) -> Result<ExportBundle> {
    let lib = app.view.session.library();
    let category_ids: Vec<String> = params
        .get("category_ids")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    if category_ids.is_empty() {
        return Err("请至少勾选一个要打包的分类。".into());
    }

    let name = params
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_owned();
    let author = params
        .get("author")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_owned();
    let description = params
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_owned();
    let pack_version = params
        .get("pack_version")
        .and_then(Value::as_str)
        .unwrap_or("1.0.0")
        .trim()
        .to_owned();
    let uncategorized_name = params
        .get("uncategorized_name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_owned();
    let raw_id = params
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_owned();
    let include_wheel = params
        .get("include_wheel")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let agreed_compliance = params
        .get("agreed_compliance")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let agreed_license = params
        .get("agreed_license")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let mut tags: Vec<String> = params
        .get("tags")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let mut seen_tags = HashSet::new();
    tags.retain(|t| seen_tags.insert(fold_text(t)));

    let mut seen_ids = HashSet::new();
    let mut categories = Vec::new();
    let mut id_to_exported_name: HashMap<String, String> = HashMap::new();
    for cat_id in &category_ids {
        if cat_id == ALL || !seen_ids.insert(cat_id.as_str()) {
            continue;
        }
        let Some(cat) = lib.categories.iter().find(|c| &c.id == cat_id) else {
            return Err("所选分类中存在已删除的类别。".into());
        };
        let exported_name = if cat.id == UNCATEGORIZED && !uncategorized_name.is_empty() {
            uncategorized_name.clone()
        } else {
            cat.name.clone()
        };
        let messages: Vec<String> = lib
            .messages
            .iter()
            .filter(|m| m.category == cat.id)
            .map(|m| m.text.clone())
            .collect();
        if messages.is_empty() {
            return Err(format!("分类「{}」没有消息，无法打包。", cat.name).into());
        }
        id_to_exported_name.insert(cat.id.clone(), exported_name.clone());
        categories.push(PackCategory {
            name: exported_name,
            messages,
        });
    }

    let mut recommended_wheel = Vec::new();
    if include_wheel && let Some(local) = app.local.as_ref() {
        for wheel_id in &local.wheel.categories {
            if let Some(exported_name) = id_to_exported_name.get(wheel_id)
                && !recommended_wheel.contains(exported_name)
                && recommended_wheel.len() < 6
            {
                recommended_wheel.push(exported_name.clone());
            }
        }
    }

    let fallback_id = {
        let mut bytes = [0u8; 4];
        let _ = getrandom::fill(&mut bytes);
        format!(
            "pack-{:02x}{:02x}{:02x}{:02x}",
            bytes[0], bytes[1], bytes[2], bytes[3]
        )
    };
    let is_owner = author.eq_ignore_ascii_case(packs::OWNER);
    let id = if is_owner {
        if raw_id.is_empty() {
            slugify_pack_id(&name, &fallback_id)
        } else {
            raw_id
        }
    } else {
        fallback_id
    };
    let updated_at = current_utc_date();

    let pack = Pack {
        format: PACK_FORMAT.into(),
        schema: PACK_SCHEMA,
        meta: PackMeta {
            id,
            name,
            author,
            description,
            tags,
            pack_version: if pack_version.is_empty() {
                "1.0.0".into()
            } else {
                pack_version
            },
            updated_at,
            license: "CC0-1.0".into(),
        },
        categories,
        recommended_wheel,
    };
    pack.validate()?;
    let mut pack_json = serde_json::to_string_pretty(&pack)?;
    pack_json.push('\n');
    if pack_json.len() > vtt_core::MAX_PACK_BYTES {
        return Err("生成的语录包超过 1 MiB 大小上限，请减少部分消息后重试。".into());
    }
    let compact_json = serde_json::to_string(&pack)?;
    let share_intro = pack.share_intro();
    let submit_link = packs::build_submit_link(&pack, agreed_compliance, agreed_license);
    Ok(ExportBundle {
        pack,
        pack_json,
        compact_json,
        share_intro,
        submit_link,
    })
}

fn current_utc_date() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let days = (secs / 86_400) as i64;
    // Civil date from days since 1970-01-01 (Howard Hinnant algorithm).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    format!("{year:04}-{m:02}-{d:02}")
}
