use super::*;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader};
#[cfg(windows)]
mod acceptance;

#[test]
fn only_one_json_object_may_be_wrapped() {
    let valid = "```json\r\n{\"answer\":1}\r\n```";
    assert_eq!(reply_object(valid).unwrap(), json!({"answer":1}));
    for invalid in [
        "prefix {}",
        "{} {}",
        "[]",
        "```json\n{}\n```\ntext",
        "```python\n{}\n```",
    ] {
        assert!(reply_object(invalid).is_err());
    }
}
#[cfg(windows)]
mod live;

#[cfg(windows)]
fn live_program() -> Result<Program> {
    ensure!(
        std::env::var("GITFLUX_LIVE_AGENT").as_deref() == Ok("synthetic-only"),
        "Requires explicit test authorization"
    );
    let kind = if std::env::var_os("GITFLUX_TEST_DSH").is_some() {
        Kind::Dsh
    } else {
        Kind::Codex
    };
    let path = PathBuf::from(std::env::var_os("GITFLUX_TEST_AGENT").context("select test binary")?);
    let mut p = Program::inspect(kind, path, None)?;
    p.direct = std::env::var("GITFLUX_AGENT_DIRECT").as_deref() == Ok("1");
    ensure!(p.official(), "Select the pinned release");
    Ok(p)
}
#[cfg(windows)]
#[test]
#[ignore = "Requires explicit opt-in. Uses the signed-in account's quota for one fixed message."]
fn live_trial() -> Result<()> {
    let p = live_program()?;
    let start = std::time::Instant::now();
    let model = p.trial(&|| start.elapsed() > std::time::Duration::from_secs(100))?;
    println!(
        "{} {} trial OK, model {}, {} ms",
        p.kind.label(),
        p.kind.version(),
        model,
        start.elapsed().as_millis()
    );
    Ok(())
}

#[test]
#[ignore = "Only a caller-selected local binary. No credentials, network or model."]
fn offline_handshake() -> Result<()> {
    let kind = if std::env::var_os("GITFLUX_TEST_DSH").is_some() {
        Kind::Dsh
    } else {
        Kind::Codex
    };
    let path =
        PathBuf::from(std::env::var_os("GITFLUX_TEST_AGENT").context("select test executable")?);
    let program = Program::inspect(kind, path, None)?;
    let mut session = Session::start(&program, Mode::Offline, &|| false)?;
    let root = session.dir.path().to_owned();
    assert_eq!(fs::read_dir(session.workspace())?.count(), 0);
    assert!(!root.join("home/auth.json").exists());
    if kind == Kind::Codex {
        let (thread, model) = session.rpc.open_thread(&session.workspace(), &|| false)?;
        assert!(!model.is_empty());
        session
            .rpc
            .call("thread/unsubscribe", json!({"threadId":thread}), &|| false)?;
    } else {
        let result = session.rpc.call(
            "session/new",
            json!({"cwd":session.workspace(),"mcpServers":[]}),
            &|| false,
        )?;
        let sid = result["sessionId"].as_str().unwrap();
        assert!(!sid.is_empty());
        session
            .rpc
            .call("session/close", json!({"sessionId":sid}), &|| false)?;
    }
    session.close()?;
    assert!(!root.exists());
    Ok(())
}

#[test]
#[cfg(windows)]
#[ignore = "Offline DSH diagnostic with a placeholder and no network capability"]
fn dsh_offline_prompt() -> Result<()> {
    use std::time::{Duration, Instant};
    let program = live_program()?;
    ensure!(program.kind == Kind::Dsh, "DSH only");
    let dir = runs::Run::new(&runs::root()?)?;
    fs::create_dir(dir.path().join("home"))?;
    fs::create_dir(dir.path().join("workspace"))?;
    let exe = dir.path().join(Kind::Dsh.exe());
    fs::copy(&program.path, &exe)?;
    ensure!(
        digest(fs::File::open(&exe)?)? == Kind::Dsh.pinned(),
        "DSH version"
    );
    let (job, tx, rx) = windows::launch(
        dir.path(),
        Kind::Dsh,
        Some("synthetic-not-a-real-key"),
        false,
        false,
    )?;
    let mut rpc = protocol::Rpc::new(Kind::Dsh, tx, rx);
    rpc.initialize(&|| false)?;
    let start = Instant::now();
    let answer = rpc.generate(
        &dir.path().join("workspace"),
        "Reply with OK",
        &|| start.elapsed() > Duration::from_secs(6),
        &|| {},
        &|m| {
            println!("{m}");
            Ok(())
        },
    );
    println!("offline returned after {}ms", start.elapsed().as_millis());
    drop(rpc);
    drop(job);
    dir.close()?;
    let err = answer.expect_err("Offline tool unexpectedly returned a model answer");
    ensure!(
        err.to_string().contains("session/prompt"),
        "Offline model must report an error before cancellation"
    );
    Ok(())
}
fn simulated(
    kind: Kind,
    script: impl FnOnce(&mut dyn FnMut() -> Value, &mut dyn FnMut(Value)) + Send + 'static,
) -> protocol::Rpc {
    let (commands, tx) = std::io::pipe().unwrap();
    let (rx, mut events) = std::io::pipe().unwrap();
    std::thread::spawn(move || {
        let mut lines = BufReader::new(commands).lines();
        let mut read = || serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
        let mut send = |value| writeln!(events, "{value}").unwrap();
        script(&mut read, &mut send);
    });
    protocol::Rpc::new(kind, tx, rx)
}
#[test]
fn codex_ignores_other_turns_private_reasoning_and_commentary() {
    let mut rpc = simulated(Kind::Codex, |read, send| {
        assert_eq!(read()["method"], "initialize");
        send(json!({"id":1,"result":{"userAgent":"codex"}}));
        assert_eq!(read()["method"], "initialized");
        assert_eq!(read()["params"]["sandbox"], "read-only");
        send(
            json!({"id":2,"result":{"thread":{"id":"t","ephemeral":true},"sandbox":{"type":"readOnly"},"model":"demo"}}),
        );
        assert_eq!(read()["method"], "turn/start");
        send(json!({"id":3,"result":{"turn":{"id":"u"}}}));
        for (turn, count) in [("u", 5), ("u", 8), ("stale", 200)] {
            send(
                json!({"method":"thread/tokenUsage/updated","params":{"threadId":"t","turnId":turn,"tokenUsage":{"total":{"totalTokens":count}}}}),
            );
        }
        for (turn, kind, phase, text) in [
            ("u", "reasoning", "final_answer", "secret"),
            ("u", "agentMessage", "final_answer", "{}"),
            ("v", "agentMessage", "final_answer", "late"),
            ("u", "agentMessage", "commentary", "other"),
        ] {
            send(
                json!({"method":"item/completed","params":{"threadId":"t","turnId":turn,"item":{"type":kind,"phase":phase,"text":text}}}),
            );
        }
        send(
            json!({"method":"turn/completed","params":{"threadId":"t","turn":{"id":"u","status":"completed"}}}),
        );
        assert_eq!(read()["method"], "thread/unsubscribe");
        send(json!({"id":4,"result":{}}));
    });
    rpc.initialize(&|| false).unwrap();
    assert_eq!(
        rpc.generate(Path::new("empty"), "test", &|| false, &|| {}, &|_| Ok(()))
            .unwrap(),
        "{}"
    );
    assert_eq!(rpc.tokens, Some(8));
}
#[test]
fn dsh_chunks_without_thoughts_or_stale_messages() {
    let mut rpc = simulated(Kind::Dsh, |read, send| {
        assert_eq!(read()["params"]["protocolVersion"], 1);
        send(json!({"id":1,"result":{"protocolVersion":1}}));
        assert_eq!(read()["method"], "session/new");
        send(json!({"id":2,"result":{"sessionId":"s"}}));
        assert_eq!(read()["method"], "session/prompt");
        for (sid, kind, text) in [
            ("s", "agent_thought_chunk", "secret"),
            ("x", "agent_message_chunk", "late"),
            ("s", "agent_message_chunk", "{"),
            ("s", "agent_message_chunk", "}"),
        ] {
            send(
                json!({"method":"session/update","params":{"sessionId":sid,"update":{"sessionUpdate":kind,"content":{"type":"text","text":text}}}}),
            );
        }
        send(json!({"id":3,"result":{"stopReason":"end_turn","usage":{"totalTokens":12}}}));
        assert_eq!(read()["method"], "session/close");
        send(json!({"id":4,"result":{}}));
    });
    rpc.initialize(&|| false).unwrap();
    assert_eq!(
        rpc.generate(Path::new("empty"), "test", &|| false, &|| {}, &|_| Ok(()))
            .unwrap(),
        "{}"
    );
    assert_eq!(rpc.tokens, Some(12));
}
#[test]
fn desktop_dsh_selects_only_the_account_route_before_prompting() {
    for mismatch in [false, true] {
        let mut rpc = simulated(Kind::Dsh, move |read, send| {
            let api = r#"["deepseek-official","deepseek-v4-flash"]"#;
            let flash = r#"["deepseek-account","deepseek-flash"]"#;
            let pro = r#"["deepseek-account","deepseek-v4-pro"]"#;
            assert_eq!(read()["method"], "session/new");
            send(json!({"id":1,"result":{"sessionId":"s","configOptions":[
                {"id":"model","currentValue":api,"options":[
                    {"group":"deepseek-official","options":[{"value":api}]},
                    {"group":"deepseek-account","options":[{"value":api},{"value":pro},{"value":flash}]}]}]}}));
            let set = read();
            assert_eq!(set["method"], "session/set_config_option");
            assert_eq!(set["params"]["value"], flash);
            let selected = if mismatch { api } else { flash };
            send(json!({"id":2,"result":{"configOptions":[
                {"id":"model","currentValue":selected},{"id":"reasoning_effort","currentValue":""}]}}));
            if !mismatch {
                assert_eq!(read()["method"], "session/prompt");
                send(
                    json!({"method":"session/update","params":{"sessionId":"s","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"{}"}}}}),
                );
                send(json!({"id":3,"result":{"stopReason":"end_turn"}}));
                assert_eq!(read()["method"], "session/close");
                send(json!({"id":4,"result":{}}));
            }
        });
        rpc.dsh_account = true;
        let result = rpc.generate(Path::new("empty"), "test", &|| false, &|| {}, &|model| {
            assert_eq!(model, "deepseek-account · deepseek-flash");
            Ok(())
        });
        if mismatch {
            assert_eq!(result.unwrap_err().to_string(), i18n::ui().agent_dsh_auth);
        } else {
            assert_eq!(result.unwrap(), "{}")
        }
    }
}

#[test]
fn codex_external_sign_in_is_scoped_and_server_errors_are_redacted() {
    let mut rpc = simulated(Kind::Codex, |read, send| {
        assert_eq!(read()["params"]["capabilities"]["experimentalApi"], true);
        send(json!({"id":1,"result":{"userAgent":"test"}}));
        assert_eq!(read()["method"], "initialized");
        let request = read();
        assert_eq!(request["method"], "account/login/start");
        assert_eq!(
            request["params"],
            json!({"type":"chatgptAuthTokens","accessToken":"example-access","chatgptAccountId":"synthetic"})
        );
        send(json!({"id":2,"error":{"code":-32603,"message":"unauthorized example-access"}}));
    });
    rpc.initialize(&|| false).unwrap();
    let error = rpc
        .authorize("synthetic", "example-access", &|| false)
        .unwrap_err()
        .to_string();
    assert!(error.contains("unauthorized") && !error.contains("example-access"));
}

#[test]
fn old_protocol_and_malformed_output_are_rejected_without_echo() {
    for data in [
        b"{\"id\":1,\"result\":{\"protocolVersion\":0}}\n".as_slice(),
        b"bad secret\n",
        b"",
    ] {
        let mut rpc = protocol::Rpc::new(Kind::Dsh, std::io::sink(), data);
        let err = rpc.initialize(&|| false).unwrap_err();
        assert!(!err.to_string().contains("secret"));
    }
}

#[test]
fn cancellation_notifies_only_the_active_session() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    let flag = Arc::new(AtomicBool::new(false));
    let signal = flag.clone();
    let (notify, cancelled) = std::sync::mpsc::channel();
    let mut rpc = simulated(Kind::Dsh, move |read, send| {
        assert_eq!(read()["method"], "session/new");
        send(json!({"id":1,"result":{"sessionId":"my-session"}}));
        assert_eq!(read()["method"], "session/prompt");
        signal.store(true, Ordering::SeqCst);
        notify.send(read()).unwrap();
    });
    let result = rpc.generate(
        Path::new("empty"),
        "test",
        &|| flag.load(Ordering::SeqCst),
        &|| {},
        &|_| Ok(()),
    );
    assert!(result.is_err());
    let received = cancelled
        .recv_timeout(std::time::Duration::from_secs(1))
        .unwrap();
    assert_eq!(received["method"], "session/cancel");
    assert_eq!(received["params"]["sessionId"], "my-session");
}

#[test]
fn permission_request_does_not_inherit_project_authority() {
    let (tx, rx) = std::sync::mpsc::channel();
    let mut rpc = simulated(Kind::Dsh, move |read, send| {
        let _ = read();
        send(json!({"id":1,"result":{"sessionId":"s"}}));
        let _ = read();
        send(
            json!({"method":"session/request_permission","id":"p","params":{"sessionId":"s","toolCall":{"title":"do not echo"}}}),
        );
        tx.send(read()).unwrap();
    });
    let err = rpc
        .generate(Path::new("empty"), "test", &|| false, &|| {}, &|_| Ok(()))
        .unwrap_err();
    assert_eq!(err.to_string(), i18n::ui().agent_denied);
    let answer = rx.recv_timeout(std::time::Duration::from_secs(1)).unwrap();
    assert_eq!(answer["id"], "p");
    assert_eq!(answer["result"]["outcome"]["outcome"], "cancelled");
}

#[test]
fn discovery_pins_bytes_and_provider_without_executing() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("假程序 1.exe");
    let mut bytes = [0u8; 128];
    bytes[..2].copy_from_slice(b"MZ");
    bytes[60] = 64;
    bytes[64..70].copy_from_slice(b"PE\0\0\x64\x86");
    fs::write(&exe, bytes).unwrap();
    let mut prefs = AiPreferences::default();
    Kind::Codex.select(&mut prefs, Some(exe.clone()), None);
    let p = Kind::Codex.detect(&prefs, None).unwrap().unwrap();
    assert!(!p.trusted(&prefs));
    Kind::Codex.select(&mut prefs, Some(exe.clone()), Some(p.fingerprint));
    assert!(Program::verified(Kind::Codex, &prefs, None).is_ok());
    assert!(Program::verified(Kind::Codex, &prefs, Some(dir.path())).is_err());
    assert!(Kind::Dsh.configured(&prefs).is_none());
    bytes[127] = 1;
    fs::write(&exe, bytes).unwrap();
    assert!(Program::verified(Kind::Codex, &prefs, None).is_err());
}

// Synthetic Git fixture through actual JSON-RPC pipes and the public replay API.
#[cfg(windows)]
#[test]
fn both_transports_preview_before_writing() -> Result<()> {
    use repo_session::{Cancel, PreviewOptions, Repository};
    use std::process::Command;
    struct Bridge {
        rpc: Mutex<protocol::Rpc>,
        dir: PathBuf,
    }
    impl ModelProvider for Bridge {
        fn generate(&self, req: Request<'_>, stop: &Stop<'_>) -> Result<Response> {
            let json = self.rpc.lock().unwrap().generate(
                &self.dir,
                req.data,
                stop,
                &|| {},
                &|_| Ok(()),
            )?;
            Ok(Response { json, tokens: None })
        }
    }
    for kind in [Kind::Codex, Kind::Dsh] {
        let tmp = tempfile::tempdir()?;
        let repo_path = tmp.path().join("合并 repo");
        let workspace = tmp.path().join("agent");
        fs::create_dir(&repo_path)?;
        fs::create_dir(&workspace)?;
        let file = repo_path.join("value.txt");
        let git = |args: &[&str]| {
            let output = Command::new("git")
                .args([
                    "-c",
                    "commit.gpgSign=false",
                    "-c",
                    "core.hooksPath=NUL",
                    "-c",
                    "user.email=test@example.invalid",
                    "-c",
                    "user.name=GitFlux Test",
                ])
                .args(args)
                .current_dir(&repo_path)
                .output()
                .unwrap();
            assert_eq!(
                output.status.success(),
                args[0] != "merge",
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            output.stdout
        };
        git(&["init", "-b", "main"]);
        fs::write(&file, "old\n")?;
        git(&["add", "value.txt"]);
        git(&["commit", "-m", "first"]);
        git(&["checkout", "-b", "topic"]);
        fs::write(&file, "remote\n")?;
        git(&["commit", "-am", "remote"]);
        git(&["checkout", "main"]);
        fs::write(&file, "local\n")?;
        git(&["commit", "-am", "local"]);
        git(&["merge", "topic"]);
        let repo = Repository::open(&repo_path, &platform::system_git())?;
        let snapshot = || {
            (
                git(&["rev-parse", "HEAD"]),
                git(&["ls-files", "-s"]),
                fs::read(&file).unwrap(),
            )
        };
        let before = snapshot();
        let rpc = simulated(kind, move |read, send| {
            let reply = json!({"answers":[{"id":1,"text":"combined","decision":{"leftChange":"添加本地检查","rightChange":"添加远端检查","resolution":"依次运行两项检查","reason":"两项检查覆盖不同输入"}}]}).to_string();
            let open = read();
            assert_eq!(open["params"]["cwd"], json!(workspace));
            match kind {
                Kind::Codex => {
                    send(
                        json!({"id":1,"result":{"thread":{"id":"t","ephemeral":true},"sandbox":{"type":"readOnly"},"model":"example"}}),
                    );
                    assert!(
                        read()["params"]["input"][0]["text"]
                            .as_str()
                            .unwrap()
                            .contains("value.txt")
                    );
                    send(json!({"id":2,"result":{"turn":{"id":"a"}}}));
                    send(
                        json!({"method":"item/completed","params":{"threadId":"t","turnId":"a","item":{"type":"agentMessage","text":reply}}}),
                    );
                    send(
                        json!({"method":"turn/completed","params":{"threadId":"t","turn":{"id":"a","status":"completed"}}}),
                    );
                }
                Kind::Dsh => {
                    send(json!({"id":1,"result":{"sessionId":"s"}}));
                    assert!(
                        read()["params"]["prompt"][0]["text"]
                            .as_str()
                            .unwrap()
                            .contains("value.txt")
                    );
                    send(
                        json!({"method":"session/update","params":{"sessionId":"s","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":reply}}}}),
                    );
                    send(json!({"id":2,"result":{"stopReason":"end_turn"}}));
                }
            }
            assert_eq!(read()["id"], 3);
            send(json!({"id":3,"result":{}}));
        });
        let model = Bridge {
            rpc: Mutex::new(rpc),
            dir: tmp.path().join("agent"),
        };
        let c = Cancel::default();
        let preview = repo.preview_conflicts(
            &repo.status(&c)?,
            None,
            PreviewOptions {
                model: &model,
                access: Default::default(),
                observer: &|_| {},
                checks: &Default::default(),
                cancel: &c,
            },
        )?;
        assert_eq!(snapshot(), before);
        assert!(preview.can_apply(), "{:?}", preview.skipped());
        assert!(preview.diff(0, 0).unwrap().contains("+combined"));
        repo.apply_conflict_preview(preview).result?;
        assert_eq!(fs::read_to_string(file)?.trim(), "combined");
        assert!(git(&["ls-files", "-u"]).is_empty());
    }
    Ok(())
}

#[cfg(windows)]
#[test]
fn clean_profile_detection_never_starts_an_untrusted_program() -> Result<()> {
    const CHILD: &str = "GITFLUX_DISCOVERY_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let tmp = tempfile::tempdir()?;
        let exe = std::env::current_exe()?;
        let result = std::process::Command::new(exe)
            .args([
                "--exact",
                "tests::clean_profile_detection_never_starts_an_untrusted_program",
            ])
            .env(CHILD, "isolated")
            .env("USERPROFILE", tmp.path())
            .env("PATH", std::env::join_paths([tmp.path(), tmp.path()])?)
            .env("APPDATA", tmp.path())
            .env("LOCALAPPDATA", tmp.path())
            .env_remove("DEEPSEEK_API_KEY")
            .output()?;
        ensure!(
            result.status.success(),
            "isolated detection failed: {}",
            String::from_utf8_lossy(&result.stdout)
        );
        return Ok(());
    }
    let base = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap());
    ensure!(base.parent() == Some(std::env::temp_dir().as_path()));
    let mut ai = AiPreferences::default();
    for kind in [Kind::Codex, Kind::Dsh] {
        ensure!(kind.detect(&ai, None)?.is_none());
    }
    let mut bytes = [0u8; 128];
    bytes[..2].copy_from_slice(b"MZ");
    bytes[60] = 64;
    bytes[64..70].copy_from_slice(b"PE\0\0\x64\x86");
    for kind in [Kind::Dsh, Kind::Codex] {
        let path = base.join(kind.exe());
        fs::File::create_new(&path)?.write_all(&bytes)?;
        let p = kind.detect(&ai, None)?.context("not detected")?;
        ensure!(!p.login_detected() && !p.trusted(&ai));
        ensure!(p.credentials(&|| false).is_err());
        kind.select(&mut ai, Some(path), Some(p.fingerprint));
        ensure!(Program::verified(kind, &ai, None).is_ok());
        ensure!(!profile()?.join("runs").exists() && !profile()?.join("bin").exists());
    }
    // These are the same probe entry points used by panel opening, provider
    // switching and refresh. The repo intentionally does not exist. A scan
    // must not open or resolve it, regardless of the selected service.
    let unavailable = base.join("do-not-read");
    for kind in [Kind::Dsh, Kind::Codex, Kind::Codex] {
        EVENTS.with(|events| events.borrow_mut().clear());
        let (found, auth) = kind.probe(&ai, Some(&unavailable))?;
        ensure!(found.is_some() && !auth && !unavailable.exists());
        EVENTS.with(|events| assert_eq!(*events.borrow(), ["inspect"]));
    }
    for kind in [Kind::Dsh, Kind::Codex] {
        let mut wrong = ai.clone();
        kind.select(&mut wrong, Some(unavailable.join(kind.exe())), None);
        EVENTS.with(|events| events.borrow_mut().clear());
        ensure!(kind.probe(&wrong, Some(&unavailable)).is_err());
        EVENTS.with(|events| assert!(events.borrow().is_empty()));
    }
    account_change_before_launch(&base, &ai)?;
    synthetic_logins(&base, &ai)?;
    let saved: AiPreferences = serde_json::from_str(&serde_json::to_string(&ai)?)?;
    for kind in [Kind::Dsh, Kind::Codex] {
        ensure!(kind.configured(&saved) == kind.configured(&ai));
        fs::write(base.join(kind.exe()), "invalid executable")?;
        ensure!(kind.detect(&saved, None).is_err());
    }
    Ok(())
}

#[cfg(windows)]
fn account_change_before_launch(base: &Path, ai: &AiPreferences) -> Result<()> {
    let program = Program::verified(Kind::Codex, ai, None)?;
    let login = |account: &str| -> Result<()> {
        let v = Vault::lock(&profile()?.join("codex"), &|| false)?;
        let payload = json!({"tokens":{"account_id":account,"access_token":"synthetic-login"}});
        v.write(&serde_json::to_vec(&payload)?)
    };
    login("first")?;
    let before = program.observed_files().context("missing observation")?;
    let records = Recovery::default();
    let open = |resume| {
        records.open(
            base,
            &program,
            "probe",
            &Default::default(),
            resume,
            &|| false,
        )
    };
    open(false)?;
    // Simulate switching accounts while the user is reviewing tool permissions.
    login("a-different-synthetic-account-with-a-different-length")?;
    ensure!(program.observed_files().as_ref() != Some(&before));
    let agent = Agent::new(program.clone(), records.clone(), || Ok(()), |_| {});
    let request = Request {
        instruction: "fixture",
        data: "{}",
    };
    let err = agent
        .generate(request, &|| false)
        .err()
        .context("launched a program")?;
    ensure!(
        err.to_string() == i18n::ui().agent_account_changed,
        "preflight: {err:#}"
    );
    ensure!(!profile()?.join("runs").exists());
    ensure!(open(true).is_err() && records.account().is_err());
    login("first")?;
    open(true)?;
    ensure!(records.account().is_ok());
    let other = Program::verified(Kind::Dsh, ai, None)?;
    ensure!(
        records
            .open(base, &other, "probe", &Default::default(), true, &|| false)
            .is_err()
    );
    ensure!(records.account().is_err());
    let mut changed = program.clone();
    changed.fingerprint.push('0');
    ensure!(
        records
            .open(base, &changed, "probe", &Default::default(), true, &|| {
                false
            })
            .is_err()
    );
    ensure!(records.account().is_err());
    open(true)?;
    records.clear()?;
    // Synthetic PE header only, never runnable. Trial must fail closed and
    // discard the temporary login before returning a failure to settings.
    ensure!(program.trial(&|| false).is_err());
    ensure!(!profile()?.join("runs").exists());
    let vault = Vault::lock(&profile()?.join("codex"), &|| false)?;
    vault.write(b"{}")?;
    drop(vault);
    ensure!(program.trial(&|| false).is_err());
    ensure!(!profile()?.join("runs").exists());
    Ok(())
}

#[test]
fn dsh_incomplete_catalog_refreshes_once_without_sending_a_prompt() {
    for available in [true, false] {
        let mut rpc = simulated(Kind::Dsh, move |read, send| {
            let api = r#"["deepseek-official","deepseek-v4-flash"]"#;
            let flash = r#"["deepseek-account","deepseek-flash"]"#;
            let catalog = |sid: &str, ready: bool| {
                let mut groups =
                    vec![json!({"group":"deepseek-official","options":[{"value":api}]})];
                if ready {
                    groups.push(json!({"group":"deepseek-account","options":[{"value":flash}]}));
                }
                json!({"sessionId":sid, "configOptions":[{"id":"model","currentValue":api,"options":groups}]})
            };
            assert_eq!(read()["method"], "session/new");
            send(json!({"id":1,"result":catalog("first",false)}));
            let close = read();
            assert_eq!(close["method"], "session/close");
            assert_eq!(close["params"]["sessionId"], "first");
            send(json!({"id":2,"result":{}}));
            assert_eq!(read()["method"], "session/new");
            send(json!({"id":3,"result":catalog("second",available)}));
        });
        rpc.dsh_account = true;
        let result = rpc.dsh_session(Path::new("empty"), &|| false);
        if available {
            assert_eq!(result.unwrap()["sessionId"], "second");
        } else {
            assert_eq!(
                result.unwrap_err().to_string(),
                i18n::ui().agent_account_models
            );
        }
    }
}

std::thread_local! {
    static EVENTS:std::cell::RefCell<Vec<&'static str>>=const {std::cell::RefCell::new(Vec::new())};
}
pub(super) fn trace(event: &'static str) {
    EVENTS.with(|events| events.borrow_mut().push(event));
}

// Run only in the disposable profile child. A built-in binding never
// authorizes a native Agent, nor can a desktop grant silently replace a key.
#[cfg(windows)]
fn synthetic_logins(base: &Path, ai: &AiPreferences) -> Result<()> {
    ensure!(std::env::var_os("USERPROFILE").as_deref() == Some(base.as_os_str()));
    let stop = || false;
    let vault = Vault::lock(&profile()?.join("codex"), &stop)?;
    vault.clear()?;
    drop(vault);
    let mut mock = ai.clone();
    mock.chatgpt.get_or_insert_default().active = true;
    mock.chatgpt.as_mut().unwrap().account = "builtin-account".into();
    for kind in [Kind::Codex, Kind::Dsh] {
        let mut p = Program::verified(kind, &mock, None)?;
        ensure!(!p.login_detected());
        ensure!(p.credentials(&stop).is_err());
        // Exercise credential selection without ever running this fixture.
        p.fingerprint = kind.pinned().to_owned();
        let (file, good, bad) = match kind {
            Kind::Codex => (
                ".codex/auth.json",
                r#"{"tokens":{"account_id":"agent-account","access_token":"fake-only"}}"#,
                "{}",
            ),
            Kind::Dsh => (
                ".dsh/.credentials.yaml",
                r#"{"version":1,"records":{"deepseek-account-platform/default":{"kind":"grant","payload":{"version":1,"issuer":"https://platform.deepseek.com","token":"fake-only"}}}}"#,
                "version: 0",
            ),
        };
        let file = base.join(file);
        fs::create_dir(file.parent().unwrap())?;
        fs::write(&file, good)?;
        ensure!(p.login_detected());
        let identity = p.credentials(&stop)?.identity()?;
        ensure!(identity.starts_with("native/") && !identity.contains("fake-only"));
        let seen = p.observed_files();
        fs::write(&file, bad)?;
        ensure!(p.observed_files() != seen && p.credentials(&stop).is_err());
        fs::remove_file(file)?;
        ensure!(!p.login_detected());
    }
    Ok(())
}

#[test]
fn trial_sends_exactly_one_fixed_message_and_rejects_invalid_or_expired_answers() {
    for (result, ok) in [
        ("{}", false),
        (r#"{"gitflux":"ok","extra":1}"#, false),
        ("expired", false),
        (r#"{"gitflux":"ok"}"#, true),
    ] {
        let mut rpc = simulated(Kind::Dsh, move |read, send| {
            let open = read();
            assert_eq!(open["params"], json!({"cwd":"empty","mcpServers":[]}));
            send(json!({"id":1,"result":{"sessionId":"probe"}}));
            let prompt = read();
            assert_eq!(
                prompt["params"],
                json!({"sessionId":"probe","prompt":[{"type":"text","text":"Reply with exactly {\"gitflux\":\"ok\"}. Do not use any tools."}]})
            );
            if result == "expired" {
                send(json!({"id":2,"error":{"code":401,"message":"unauthorized synthetic-login"}}));
                return;
            }
            send(
                json!({"method":"session/update","params":{"sessionId":"probe","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":result}}}}),
            );
            send(json!({"id":2,"result":{"stopReason":"end_turn"}}));
            assert_eq!(read()["method"], "session/close");
            send(json!({"id":3,"result":{}}));
        });
        let reply = trial_request(&mut rpc, Path::new("empty"), &|| false);
        assert_eq!(reply.is_ok(), ok);
        if result == "expired" {
            let error = reply.unwrap_err().to_string();
            assert!(error.contains("401") && !error.contains("synthetic-login"));
        }
    }
}
