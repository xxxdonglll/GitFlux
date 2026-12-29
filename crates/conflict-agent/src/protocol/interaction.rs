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
    pub technical: bool,
    pub purpose: Option<String>,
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

fn label(i: usize, value: &Value) -> String {
    let t = i18n::ui();
    match value.as_str() {
        Some("allow_once" | "accept") => t.ai_allow_once,
        Some("acceptForSession") => t.ai_allow_session,
        Some("allow_always") => t.ai_allow_always,
        Some("reject_always") => t.ai_reject_always,
        Some("decline" | "reject_once") => t.ai_reject_once,
        Some("cancel") => t.ai_stop_turn,
        _ => return i18n::fmt!(ai_custom_choice, i + 1),
    }
    .into()
}

// An approval is an exception to the Agent's own policy. Never infer scope
// from a title, a reason, a command prefix or a suggested policy amendment.
fn routine_command(dir: &Path, p: &Value) -> bool {
    dir.is_absolute()
        && p["cwd"].as_str().is_some_and(|cwd| Path::new(cwd) == dir)
        && p.as_object().is_some_and(|o| {
            o.iter().all(|(k, v)| {
                v.is_null()
                    || matches!(
                        k.as_str(),
                        "cwd"
                            | "command"
                            | "threadId"
                            | "turnId"
                            | "itemId"
                            | "approvalId"
                            | "reason"
                            | "commandActions"
                            | "availableDecisions"
                    )
            })
        })
        && matches!(
            p["command"].as_str(),
            Some(
                "git status"
                    | "git status --short"
                    | "git status --porcelain"
                    | "git ls-files -u"
                    | "git diff"
                    | "git diff --cached"
                    | "git diff --staged"
                    | "git diff --stat"
                    | "git diff --name-only"
                    | "git diff --check"
                    | "git log --oneline"
                    | "git log -1"
                    | "git log -1 --oneline"
                    | "git rev-parse HEAD"
            )
        )
}

fn ordinary_file(dir: &Path, path: &Path) -> bool {
    let Ok(rel) = path.strip_prefix(dir) else {
        return false;
    };
    let normal = rel.components().all(|part| {
        matches!(part, std::path::Component::Normal(s)
            if !s.eq_ignore_ascii_case(std::ffi::OsStr::new(".git")) && !s.to_string_lossy().contains(':'))
    });
    dir.is_absolute()
        && normal
        && path.is_file()
        && fs::canonicalize(dir)
            .is_ok_and(|base| fs::canonicalize(path).is_ok_and(|real| real == base.join(rel)))
}

fn routine_tool(dir: &Path, call: &Value) -> bool {
    let input = &call["rawInput"];
    match call["kind"].as_str() {
        Some("execute") => routine_command(dir, input),
        Some("read" | "edit") => {
            let Some(path) = input["path"].as_str().map(Path::new) else {
                return false;
            };
            let scoped = input.as_object().is_some_and(|o| {
                o.keys().all(|key| {
                    matches!(
                        key.as_str(),
                        "path" | "old_string" | "new_string" | "content" | "offset" | "limit"
                    )
                })
            });
            scoped
                && ordinary_file(dir, path)
                && (call["locations"].is_null()
                    || call["locations"].as_array().is_some_and(|list| {
                        list.iter()
                            .all(|loc| loc["path"].as_str().is_some_and(|p| Path::new(p) == path))
                    }))
        }
        _ => false,
    }
}

impl Rpc {
    pub(super) fn track_edit(&mut self, item: &Value, changes: &Value) {
        self.pending_edit = (|| {
            self.authorized_copy.as_ref()?;
            let id = item.as_str().filter(|s| !s.is_empty())?;
            let paths = changes
                .as_array()?
                .iter()
                .map(|c| {
                    let kind = &c["kind"];
                    if kind["type"] != "update" || !kind["movePath"].is_null() {
                        return None;
                    }
                    Some(PathBuf::from(c["path"].as_str()?))
                })
                .collect::<Option<Vec<_>>>()?;
            (!paths.is_empty()).then(|| (id.to_owned(), paths))
        })();
    }

    fn routine_edit(&mut self, p: &Value) -> bool {
        let Some((item, paths)) = self.pending_edit.take() else {
            return false;
        };
        p["itemId"] == item
            && p.as_object().is_some_and(|o| {
                o.iter().all(|(k, v)| {
                    v.is_null()
                        || matches!(
                            k.as_str(),
                            "threadId" | "turnId" | "itemId" | "reason" | "availableDecisions"
                        )
                })
            })
            && self
                .authorized_copy
                .as_deref()
                .is_some_and(|dir| paths.iter().all(|path| ordinary_file(dir, path)))
    }

    pub(super) fn activity(&self, message: &str) -> Result<()> {
        if let Some(ui) = &self.interact {
            let message = message.trim();
            if !message.is_empty() {
                ui(Notice::Activity(message.chars().take(1600).collect()))?;
            }
        }
        Ok(())
    }
    fn ask(&self, question: Question) -> Result<Answer> {
        let err = i18n::ui().agent_protocol;
        let text = question.text;
        let count = question.choices.len();
        ensure!(text || count > 0, err);
        let answer = self.interact.as_ref().context(err)?(Notice::Ask(question))?;
        ensure!(
            matches!(&answer, Answer::Choice(i) if *i<count)
                || matches!(&answer, Answer::Text(v) if text && !v.trim().is_empty()),
            err
        );
        Ok(answer)
    }
    fn choose(&self, title: &str, request: &Value, choices: Vec<String>) -> Result<usize> {
        match self.ask(Question {
            title: title.into(),
            detail: serde_json::to_string_pretty(request)?,
            purpose: request["reason"].as_str().map(str::to_owned),
            choices,
            technical: true,
            text: false,
            secret: false,
        })? {
            Answer::Choice(i) => Ok(i),
            _ => bail!(i18n::ui().agent_protocol),
        }
    }
    pub(super) fn respond(&mut self, method: &str, p: &Value) -> Result<Value> {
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
        let result = match (self.kind, method) {
            (Kind::Dsh, "session/request_permission") => {
                let opts = p["options"].as_array().context(err)?;
                let call = &p["toolCall"];
                let mut ids = std::collections::HashSet::new();
                for option in opts {
                    ensure!(ids.insert(id(&option["optionId"])?), err);
                    id(&option["kind"])?;
                    id(&option["name"])?;
                }
                let once = opts.iter().position(|v| v["kind"] == "allow_once");
                let i = if let Some(i) = once
                    && self
                        .authorized_copy
                        .as_ref()
                        .is_some_and(|dir| routine_tool(dir, call))
                {
                    i
                } else {
                    let title = match call["kind"].as_str() {
                        Some("execute") => t.ai_ask_command,
                        Some("edit" | "delete" | "move") => t.ai_ask_edit,
                        Some("fetch") => t.ai_ask_network,
                        _ => t.ai_ask_tool,
                    };
                    self.choose(
                        title,
                        p,
                        opts.iter()
                            .enumerate()
                            .map(|(i, v)| label(i, &v["kind"]))
                            .collect(),
                    )?
                };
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
                let command = method == "item/commandExecution/requestApproval";
                let once = opts.iter().position(|v| v == "accept");
                let routine = if command {
                    self.authorized_copy
                        .as_deref()
                        .is_some_and(|dir| routine_command(dir, p))
                } else {
                    self.routine_edit(p)
                };
                let i = if let Some(i) = once
                    && routine
                {
                    i
                } else {
                    let title = if !p["networkApprovalContext"].is_null() {
                        t.ai_ask_network
                    } else if command {
                        t.ai_ask_command
                    } else {
                        t.ai_ask_edit
                    };
                    self.choose(
                        title,
                        p,
                        opts.iter().enumerate().map(|(i, v)| label(i, v)).collect(),
                    )?
                };
                json!({"decision":opts[i]})
            }
            (Kind::Codex, "item/permissions/requestApproval") => {
                ensure!(p["permissions"].is_object(), err);
                let i = self.choose(
                    if p["permissions"]["network"]["enabled"] == true {
                        t.ai_ask_network
                    } else {
                        t.ai_ask_permissions
                    },
                    p,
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
                    let a = self.ask(Question {
                        title: q["header"].as_str().unwrap_or(t.agent_wait).into(),
                        detail: q["question"].as_str().context(err)?.into(),
                        choices: options,
                        text,
                        technical: false,
                        purpose: None,
                        secret: q["isSecret"] == true,
                    })?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn session(kind: Kind, dir: &Path) -> Rpc {
        let mut rpc = Rpc::new(kind, std::io::sink(), std::io::empty());
        rpc.cancel = Some(json!({"params":{"threadId":"t","turnId":"u","sessionId":"s"}}));
        rpc.interact = Some(Arc::new(|_| panic!("unexpected permission prompt")));
        rpc.authorized_copy = Some(dir.to_path_buf());
        rpc
    }

    #[test]
    fn codex_auto_accepts_only_a_bound_once_choice_for_inspection() -> Result<()> {
        let copy = tempfile::tempdir()?;
        let mut rpc = session(Kind::Codex, copy.path());
        let method = "item/commandExecution/requestApproval";
        let read = json!({"threadId":"t","turnId":"u","cwd":copy.path(),"command":"git diff --cached",
                          "availableDecisions":["decline","acceptForSession","accept"]});
        assert_eq!(rpc.respond(method, &read)?["result"]["decision"], "accept");
        let mut stale = read.clone();
        stale["turnId"] = json!("previous");
        assert!(rpc.respond(method, &stale).is_err());
        rpc.interact = Some(Arc::new(|notice| {
            let Notice::Ask(q) = notice else { panic!() };
            assert!(q.technical && !q.title.contains("git diff"));
            assert_eq!(q.choices[0], i18n::ui().ai_reject_once);
            assert_eq!(q.choices[1], i18n::ui().ai_allow_session);
            Ok(Answer::Choice(0))
        }));
        for patch in [
            json!({"cwd":copy.path().parent()}),
            json!({"command":"git diff && git push"}),
            json!({"availableDecisions":["decline","acceptForSession"]}),
            json!({"additionalPermissions":{"network":{"enabled":true}}}),
            json!({"networkApprovalContext":{"host":"example.invalid"}}),
            json!({"command":"powershell -File build.ps1"}),
        ] {
            let mut request = read.clone();
            request
                .as_object_mut()
                .unwrap()
                .extend(patch.as_object().unwrap().clone());
            assert_eq!(
                rpc.respond(method, &request)?["result"]["decision"],
                "decline"
            );
        }
        assert_eq!(
            rpc.respond("item/fileChange/requestApproval", &read)?["result"]["decision"],
            "decline"
        );
        rpc.authorized_copy = None;
        assert_eq!(rpc.respond(method, &read)?["result"]["decision"], "decline");
        Ok(())
    }

    #[test]
    fn codex_requires_a_one_use_matching_in_copy_patch() -> Result<()> {
        let copy = tempfile::tempdir()?;
        let file = copy.path().join("file");
        fs::write(&file, "original")?;
        let mut rpc = session(Kind::Codex, copy.path());
        let method = "item/fileChange/requestApproval";
        let mut p = json!({"threadId":"t","turnId":"u","itemId":"i"});
        let changes = json!([{"path":file,"kind":{"type":"update"}}]);
        rpc.track_edit(&p["itemId"], &changes);
        assert_eq!(rpc.respond(method, &p)?["result"]["decision"], "accept");
        rpc.interact = Some(Arc::new(|notice| {
            let Notice::Ask(q) = notice else { panic!() };
            assert_eq!(q.title, i18n::ui().ai_ask_edit);
            Ok(Answer::Choice(2))
        }));
        assert_eq!(rpc.respond(method, &p)?["result"]["decision"], "decline");
        rpc.track_edit(&json!("different"), &changes);
        assert_eq!(rpc.respond(method, &p)?["result"]["decision"], "decline");
        rpc.track_edit(
            &p["itemId"],
            &json!([{"path":file,"kind":{"type":"update","movePath":"external"}}]),
        );
        assert_eq!(rpc.respond(method, &p)?["result"]["decision"], "decline");
        rpc.track_edit(&p["itemId"], &changes);
        p["grantRoot"] = json!(copy.path().parent());
        assert_eq!(rpc.respond(method, &p)?["result"]["decision"], "decline");
        Ok(())
    }

    #[test]
    fn dsh_maps_once_by_id_and_asks_for_unverified_scope() -> Result<()> {
        let copy = tempfile::tempdir()?;
        let file = copy.path().join("file");
        fs::write(&file, "data")?;
        let mut rpc = session(Kind::Dsh, copy.path());
        let method = "session/request_permission";
        let mut p = json!({"sessionId":"s","toolCall":{"kind":"edit","rawInput":{"path":file,"content":"fixed"}},
            "options":[{"name":"Allow","kind":"allow_always","optionId":"always"},
                {"name":"Decline","kind":"reject_once","optionId":"no"},
                {"name":"Allow once","kind":"allow_once","optionId":"single"}]});
        assert_eq!(
            rpc.respond(method, &p)?["result"]["outcome"]["optionId"],
            "single"
        );
        rpc.interact = Some(Arc::new(|notice| {
            let Notice::Ask(q) = notice else { panic!() };
            assert!(q.technical);
            assert_eq!(q.choices[0], i18n::ui().ai_allow_always);
            Ok(Answer::Choice(1))
        }));
        for tool in [
            json!({"title":"git status"}),
            json!({"kind":"edit","rawInput":{"path":copy.path().join("../outside")}}),
            json!({"kind":"edit","rawInput":{"path":file,"command":"unknown"}}),
        ] {
            p["toolCall"] = tool;
            assert_eq!(
                rpc.respond(method, &p)?["result"]["outcome"]["optionId"],
                "no"
            );
        }
        Ok(())
    }
}
