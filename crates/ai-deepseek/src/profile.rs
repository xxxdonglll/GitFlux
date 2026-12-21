//! An immutable selection shared by every request in a single task.
use ai_core::{Access, Authorization, Connection, ModelInfo, Request};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Profile {
    model: &'static str,
    effort: &'static str,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            model: Self::FLASH,
            effort: Self::HIGH,
        }
    }
}

impl Profile {
    pub const FLASH: &str = "deepseek-flash";
    pub const PRO: &str = "deepseek-v4-pro";
    pub const OFF: &str = "none";
    pub const LOW: &str = "low";
    pub const HIGH: &str = "high";
    pub const MAX: &str = "max";

    /// Official definitions for offline use and older ID-only model lists.
    pub fn models() -> Vec<ModelInfo> {
        [
            (Self::FLASH, "DeepSeek V4.1 Flash"),
            (Self::PRO, "DeepSeek V4 Pro"),
        ]
        .into_iter()
        .map(|(id, name)| ModelInfo {
            id: id.into(),
            name: name.into(),
            efforts: vec![Self::OFF, Self::LOW, Self::HIGH, Self::MAX],
            default_effort: Self::HIGH,
        })
        .collect()
    }

    pub fn from_ids(model: Option<&str>, effort: Option<&str>) -> Result<Self> {
        let model = match model {
            None | Some(Self::FLASH) => Self::FLASH,
            Some(Self::PRO) => Self::PRO,
            _ => anyhow::bail!(i18n::ui().unknown_model),
        };
        let effort = match effort {
            Some(Self::OFF) => Self::OFF,
            Some(Self::LOW) => Self::LOW,
            // Only old DeepSeek preferences may contain this compatibility alias.
            None | Some(Self::HIGH | "medium") => Self::HIGH,
            Some(Self::MAX) => Self::MAX,
            _ => anyhow::bail!(i18n::ui().unknown_effort),
        };
        Ok(Self { model, effort })
    }

    pub fn model(self) -> &'static str {
        self.model
    }
    pub fn effort(self) -> &'static str {
        self.effort
    }

    pub(super) fn connection(self) -> Connection<'static> {
        Connection {
            service: "deepseek",
            credential: "GitFlux/DeepSeek/default",
            model: self.model,
            authorization: Authorization::ApiKey,
        }
    }

    pub(super) fn timeout_secs(self) -> u64 {
        match self.effort {
            Self::OFF => 90,
            Self::MAX => 240,
            _ => 180,
        }
    }

    pub(super) fn payload(self, req: Request<'_>) -> Value {
        // Reasoning and final content share an output budget. Keep a local ceiling.
        let max_tokens = match self.effort {
            Self::OFF => 8192,
            Self::MAX => 32768,
            _ => 16384,
        };
        json!({
            "model": self.model,
            "stream": false,
            "response_format": {"type": "json_object"},
            "reasoning_effort": self.effort,
            "max_tokens": max_tokens,
            "messages": [
                {"role": "system", "content": req.instruction},
                {"role": "user", "content": req.data}
            ]
        })
    }

    pub(super) fn parse_access(response: &Value) -> Result<Access> {
        let list = response["data"]
            .as_array()
            .context(i18n::ui().invalid_deepseek_response)?;
        let mut models = Vec::new();
        for mut model in Self::models() {
            let Some(item) = list.iter().find(|m| m["id"] == model.id) else {
                continue;
            };
            if let Some(support) = item.get("effort").filter(|x| !x.is_null()) {
                // 'none' turns thinking off, so it is not in supported_levels.
                let mut levels = vec![Self::OFF];
                for level in support["supported_levels"]
                    .as_array()
                    .context(i18n::ui().invalid_deepseek_response)?
                {
                    let id = level
                        .as_str()
                        .context(i18n::ui().invalid_deepseek_response)?;
                    if let Some(&native) = model.efforts.iter().find(|&&v| v == id)
                        && !levels.contains(&native)
                    {
                        levels.push(native);
                    }
                }
                let default = support["default_level"]
                    .as_str()
                    .unwrap_or(model.default_effort);
                ensure!(default != Self::OFF, i18n::ui().invalid_deepseek_response);
                model.default_effort = levels
                    .iter()
                    .copied()
                    .find(|&v| v == default)
                    .context(i18n::ui().no_valid_default_effort_check_the_model)?;
                model.efforts = levels;
            }
            models.push(model);
        }
        Ok(Access {
            models,
            remaining: None,
        })
    }
}
