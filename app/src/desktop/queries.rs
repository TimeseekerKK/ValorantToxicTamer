use super::{Desktop, Result};
use serde_json::{Value, json};
use vtt_core::ALL;
use vtt_storage::snapshots;

impl Desktop {
    // Arguments have already passed the tool's closed schema.
    pub(super) fn query(&self, name: &str, args: &Value) -> Result<Value> {
        let local = self.local.as_ref().ok_or("未打开消息库。")?;
        let service = self.mcp.as_ref().ok_or("服务已停止。")?;
        let session = &self.view.session;
        let lib = session.library();
        let row = |i: usize| {
            let msg = &lib.messages[i];
            json!({"row":i,"text":msg.text,"category":msg.category})
        };
        let result = match name {
            "get_status" => {
                let (category, position, count) = session
                    .progress()
                    .map(|(c, p, n)| (Some(c), p, n))
                    .unwrap_or((None, 0, 0));
                json!({"paused":self.sender.paused(),"busy":self.sender.busy(),"cooldown_remaining":self.sender.cooldown_remaining().as_secs_f64(),
                    "categories":session.selected(),"category":category,"position":position,"count":count,"last_send_request":service.last_send})
            }
            "get_settings" => json!({"settings":local.config,"wheel":local.wheel}),
            "list_categories" => {
                json!({"categories":lib.categories.iter().map(|c|json!({"id":c.id,"name":c.name,"count":session.count(&c.id)})).collect::<Vec<_>>()})
            }
            "preview_messages" => {
                json!({"messages":session.preview(5).into_iter().map(row).collect::<Vec<_>>()})
            }
            "list_messages" | "search_messages" => {
                let category = args["category"].as_str().unwrap_or(ALL);
                if lib.category_name(category).is_none() {
                    return Err("类别不存在。".into());
                }
                let query = args["query"].as_str().unwrap_or("");
                let offset = args["offset"].as_u64().unwrap_or(0) as usize;
                let limit = args["limit"].as_u64().unwrap_or(50) as usize;
                let rows = lib.search_exact(query, category);
                json!({"total":rows.len(),"messages":rows.into_iter().skip(offset).take(limit).map(row).collect::<Vec<_>>()})
            }
            "list_backups" => {
                let ids = snapshots::list(&local.dir)?;
                let can_undo = service
                    .undo
                    .as_ref()
                    .is_some_and(|(rev, id)| *rev == session.revision() && ids.contains(id));
                json!({"backups":ids,"can_undo":can_undo})
            }
            _ => return Err("未授权的工具。".into()),
        };
        Ok(result)
    }
}
