use super::*;

impl Desktop {
    pub(crate) fn open_identity(
        &mut self,
        id: &'static str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        let global = id == "global-user";
        let scope = if global { Scope::Global } else { Scope::Local };
        self.busy = true;
        self.info("正在读取 Git 提交身份…");
        cx.spawn_in(w,async move|this,cx|{
            let result:Result<_>=cx.background_executor().spawn(async move{
                Ok((repo.identity(Some(scope))?,repo.identity(None)?))
            }).await;
            let _=this.update_in(cx,|s,w,cx|{
                s.busy=false;
                match result{
                    Err(e)=>s.fail(format!("{e:#}")),
                    Ok((old,current))=>{
                        s.identity=Some((scope,old.clone()));
                        let fields=[("提交姓名",old.name),("提交邮箱",old.email)].into_iter()
                            .map(|(label,value)|cx.new(|cx|InputState::new(w,cx).placeholder(label).default_value(value))).collect::<Vec<_>>();
                        fields[0].update(cx,|input,cx|input.focus(w,cx));
                        let note=if global{"全局修改会影响所有未覆盖相应字段的仓库。"}else{"仅修改当前仓库的配置。"};
                        s.info("已读取 Git 提交身份");
                        s.form=Some(Form{id,title:if global{"全局 Git 提交身份"}else{"当前仓库提交身份"}.into(),
                            prompt:format!("当前生效的 Git 配置\n姓名  {}\n邮箱  {}\n\n{note}下方依次为该范围的姓名和邮箱。清空原有字段可移除该项设置。",current.name,current.email),
                            fields,action:None});
                    }
                }
                cx.notify()
            });
        }).detach();
    }
    pub(crate) fn save_identity(&mut self, new: Identity, cx: &mut Context<Self>) {
        let (Some(repo), Some((scope, old))) = (self.repo.clone(), self.identity.take()) else {
            return;
        };
        self.busy = true;
        engine::worker(
            cx,
            move || {
                repo.set_identity(scope, &old, &new)?;
                repo.identity(None)
            },
            |s, result, cx| {
                s.busy = false;
                s.epoch.author += 1;
                s.author_line = None;
                s.refresh(true, cx);
                match result {
                    Err(e) => s.fail(format!("{e:#}")),
                    Ok(current) => s.info(format!(
                        "当前生效的 Git 身份  {}  {}",
                        current.name, current.email
                    )),
                }
            },
        )
    }
}
