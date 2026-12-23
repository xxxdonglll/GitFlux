//! RPC requests stay bound to the single active turn. Only the pending UI
//! holds command details. They never enter the activity history or journal.
use super::*;
pub type Interaction = std::sync::Arc<dyn Fn(Notice) -> Result<Answer> + Send + Sync>;
pub enum Notice {
    Activity(String),
    Ask(Question),
}
#[derive(Clone)]
pub struct Question {
    pub title: String,
    pub detail: String,
    pub choices: Vec<String>,
    pub text: bool,
    pub secret: bool,
}
#[derive(Debug, PartialEq)]
pub enum Answer {
    Choice(usize),
    Text(String),
    Ack,
}

impl Rpc {
    pub(super) fn activity(&self, message: &str) -> Result<()> {
        if let Some(ui) = &self.interact {
            let message = message.trim();
            if !message.is_empty() {
                ui(Notice::Activity(message.chars().take(1600).collect()))?;
            }
        }
        Ok(())
    }
    fn ask(
        &self,
        title: &str,
        detail: String,
        choices: Vec<String>,
        text: bool,
        secret: bool,
    ) -> Result<Answer> {
        let err = i18n::ui().agent_protocol;
        ensure!(text || !choices.is_empty(), err);
        let count = choices.len();
        let answer = self.interact.as_ref().context(err)?(Notice::Ask(Question {
            title: title.into(),
            detail,
            choices,
            text,
            secret,
        }))?;
        ensure!(
            matches!(&answer, Answer::Choice(i) if *i<count)
                || matches!(&answer, Answer::Text(v) if text && !v.trim().is_empty()),
            err
        );
        Ok(answer)
    }
    fn choose(&self, title: &str, detail: String, choices: Vec<String>) -> Result<usize> {
        match self.ask(title, detail, choices, false, false)? {
            Answer::Choice(i) => Ok(i),
            _ => bail!(i18n::ui().agent_protocol),
        }
    }
    pub(super) fn respond(&self, method: &str, p: &Value) -> Result<Value> {
        let err = i18n::ui().agent_protocol;
        let live = &self.cancel.as_ref().context(err)?["params"];
        match self.kind {
            Kind::Codex => ensure!(
                id(&live["threadId"])? == id(&p["threadId"])?
                    && id(&live["turnId"])? == id(&p["turnId"])?,
                err
            ),
            Kind::Dsh => ensure!(id(&live["sessionId"])? == id(&p["sessionId"])?, err),
        }
        let t = i18n::ui();
        let detail = || serde_json::to_string_pretty(p).unwrap_or_default();
        let result = match (self.kind, method) {
            (Kind::Dsh, "session/request_permission") => {
                let opts = p["options"].as_array().context(err)?;
                let names = opts
                    .iter()
                    .map(|v| Ok(format!("{} · {}", id(&v["name"])?, id(&v["kind"])?)))
                    .collect::<Result<Vec<_>>>()?;
                let i = self.choose(
                    t.agent_wait,
                    serde_json::to_string_pretty(&p["toolCall"])?,
                    names,
                )?;
                json!({"outcome":{"outcome":"selected","optionId":id(&opts[i]["optionId"])?}})
            }
            (
                Kind::Codex,
                "item/commandExecution/requestApproval" | "item/fileChange/requestApproval",
            ) => {
                let defaults = vec![
                    json!("accept"),
                    json!("acceptForSession"),
                    json!("decline"),
                    json!("cancel"),
                ];
                let opts = p["availableDecisions"].as_array().unwrap_or(&defaults);
                let i = self.choose(
                    t.agent_wait,
                    detail(),
                    opts.iter()
                        .map(|v| {
                            v.as_str()
                                .map(str::to_owned)
                                .unwrap_or_else(|| v.to_string())
                        })
                        .collect(),
                )?;
                json!({"decision":opts[i]})
            }
            (Kind::Codex, "item/permissions/requestApproval") => {
                ensure!(p["permissions"].is_object(), err);
                let i = self.choose(
                    t.agent_wait,
                    detail(),
                    vec![t.agent_allow_turn.into(), t.agent_reject.into()],
                )?;
                json!({"permissions":if i==0{p["permissions"].clone()}else{json!({})},"scope":"turn"})
            }
            (Kind::Codex, "item/tool/requestUserInput" | "tool/requestUserInput") => {
                let mut answers = json!({});
                for q in p["questions"].as_array().context(err)? {
                    let key = id(&q["id"])?;
                    ensure!(answers.get(key).is_none(), err);
                    let mut values = vec![];
                    let mut options = vec![];
                    for opt in q["options"].as_array().into_iter().flatten() {
                        let label = opt["label"].as_str().context(err)?;
                        values.push(label);
                        options.push(format!(
                            "{}  {}",
                            label,
                            opt["description"].as_str().unwrap_or_default()
                        ));
                    }
                    let text = options.is_empty() || q["isOther"] == true;
                    let a = self.ask(
                        q["header"].as_str().unwrap_or(t.agent_wait),
                        q["question"].as_str().context(err)?.into(),
                        options,
                        text,
                        q["isSecret"] == true,
                    )?;
                    let value = match a {
                        Answer::Choice(i) => values[i].into(),
                        Answer::Text(v) => v,
                        _ => bail!(err),
                    };
                    answers[key] = json!({"answers":[value]});
                }
                json!({"answers":answers})
            }
            _ => {
                self.activity(t.agent_unknown_prompt)?;
                return Ok(json!({"error":{"code":-32601,"message":"Unsupported request"}}));
            }
        };
        Ok(json!({"result":result}))
    }
}
