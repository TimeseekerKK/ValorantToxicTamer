//! The checked-in catalog is compared with the Python tool definitions in mcp_check.py.
use serde_json::Value;
use std::sync::LazyLock;

pub const PERMISSIONS: [&str; 10] = [
    "status",
    "read",
    "write",
    "categories",
    "control",
    "backup",
    "delete",
    "restore",
    "settings",
    "send",
];
pub type Permissions = [bool; PERMISSIONS.len()];
pub const DEFAULT: Permissions = [
    true, true, false, false, false, false, false, false, false, false,
];

static TOOLS: LazyLock<Vec<(String, Value)>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("tools.json")).expect("embedded MCP catalog")
});

pub fn allowed(grants: &Permissions, permission: &str) -> bool {
    PERMISSIONS
        .iter()
        .position(|&p| p == permission)
        .is_some_and(|i| grants[i])
}
// Never echo a client-supplied tool name into history or diagnostics.
pub fn known_name(name: &str) -> &'static str {
    if name == "tools/list" {
        return "tools/list";
    }
    TOOLS
        .iter()
        .find(|(_, tool)| tool["name"] == name)
        .and_then(|(_, tool)| tool["name"].as_str())
        .unwrap_or("unknown")
}
pub fn list(grants: &Permissions) -> Value {
    Value::Array(
        TOOLS
            .iter()
            .filter(|(p, _)| allowed(grants, p))
            .map(|(_, v)| v.clone())
            .collect(),
    )
}
pub fn check(grants: &Permissions, name: &str, args: &Value) -> Result<&'static str, &'static str> {
    let (permission, tool) = TOOLS
        .iter()
        .find(|(_, v)| v["name"] == name)
        .ok_or("未知工具。")?;
    if !allowed(grants, permission) {
        return Err("此工具未获授权。");
    }
    if !valid(&tool["inputSchema"], args) {
        return Err("参数缺失、类型错误、超出范围或包含未知字段。");
    }
    Ok(permission)
}
// Validate the closed JSON schema subset used by this catalog.
fn valid(schema: &Value, v: &Value) -> bool {
    let bounds = |n: usize, min: &str, max: &str| {
        (schema[min].as_u64().unwrap_or(0)..=schema[max].as_u64().unwrap_or(4096))
            .contains(&(n as u64))
    };
    match schema["type"].as_str() {
        Some("object") => v.as_object().is_some_and(|obj| {
            let fields = &schema["properties"];
            schema["required"].as_array().is_some_and(|keys| {
                keys.iter()
                    .all(|key| key.as_str().is_some_and(|k| obj.contains_key(k)))
            }) && obj
                .iter()
                .all(|(k, val)| fields.get(k).is_some_and(|s| valid(s, val)))
        }),
        Some("array") => v.as_array().is_some_and(|a| {
            bounds(a.len(), "minItems", "maxItems") && a.iter().all(|i| valid(&schema["items"], i))
        }),
        Some("string") => v.as_str().is_some_and(|s| {
            bounds(s.chars().count(), "minLength", "maxLength")
                && schema["enum"].as_array().is_none_or(|a| a.contains(v))
        }),
        Some("boolean") => v.is_boolean(),
        Some("integer" | "number") => {
            (schema["type"] != "integer" || v.is_i64() || v.is_u64())
                && v.as_f64().is_some_and(|n| {
                    n >= schema["minimum"].as_f64().unwrap_or(0.)
                        && n <= schema["maximum"].as_f64().unwrap_or(i32::MAX as f64)
                })
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn only_explicitly_granted_tools_accept_valid_arguments() {
        let all = [true; 10];
        assert_eq!(list(&DEFAULT).as_array().unwrap().len(), 6);
        assert_eq!(list(&all).as_array().unwrap().len(), 23);
        for (i, p) in PERMISSIONS.iter().enumerate() {
            let mut only = [false; 10];
            only[i] = true;
            for (group, t) in TOOLS.iter() {
                assert_eq!(list(&only).as_array().unwrap().contains(t), group == p);
            }
        }
        assert!(check(&DEFAULT, "add_messages", &json!({"messages":["A"]})).is_err());
        assert!(check(&all, "update_settings", &json!({"autostart":true})).is_err());
        assert!(check(&all, "update_settings", &json!({"team_hotkey":"F12"})).is_err());
        assert!(
            check(
                &all,
                "update_messages",
                &json!({"revision":"x","changes":[{"row":1.1,"text":"A"}]})
            )
            .is_err()
        );
        assert!(check(&all, "add_messages", &json!({"messages":vec!["A";501]})).is_err());
        assert!(check(&all, "send_next", &json!({"channel":"all","confirm":true})).is_err());
    }
}
