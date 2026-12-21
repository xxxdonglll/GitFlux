use super::*;
use ai_core::ModelInfo;
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 160
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._:/".contains(&b))
}
pub fn effort(v: &str) -> Option<&'static str> {
    ["none", "minimal", "low", "medium", "high", "xhigh", "max"]
        .into_iter()
        .find(|&s| s == v)
}
pub fn parse(v: &Value) -> Result<Access> {
    let mut models = Vec::new();
    for item in v["models"]
        .as_array()
        .context(i18n::ui().invalid_chatgpt_response)?
    {
        if item["visibility"] != "list" {
            continue;
        }
        let Some(id) = item["slug"].as_str().filter(|s| valid_id(s)) else {
            continue;
        };
        if models.iter().any(|m: &ModelInfo| m.id == id) {
            continue;
        }
        let name = item["display_name"]
            .as_str()
            .filter(|s| !s.trim().is_empty() && s.len() <= 160 && !s.chars().any(char::is_control))
            .unwrap_or(id);
        let mut levels = Vec::new();
        if let Some(values) = item["supported_reasoning_levels"]
            .as_array()
            .or_else(|| item["supported_reasoning_efforts"].as_array())
        {
            for value in values {
                if let Some(e) = value["effort"]
                    .as_str()
                    .or_else(|| value.as_str())
                    .and_then(effort)
                    && !levels.contains(&e)
                {
                    levels.push(e)
                }
            }
        }
        let default = item["default_reasoning_level"]
            .as_str()
            .or_else(|| item["default_reasoning_effort"].as_str())
            .and_then(effort)
            .filter(|e| levels.contains(e))
            .unwrap_or(DEFAULT);
        if default == DEFAULT {
            levels.insert(0, DEFAULT)
        }
        models.push(ModelInfo {
            id: id.into(),
            name: name.into(),
            efforts: levels,
            default_effort: default,
        });
    }
    ensure!(!models.is_empty(), i18n::ui().no_subscription_models);
    Ok(Access {
        models,
        remaining: None,
    })
}
