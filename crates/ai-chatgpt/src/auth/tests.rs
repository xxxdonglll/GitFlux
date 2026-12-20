use super::*;
use std::{
    collections::HashMap,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    thread,
};

#[test]
fn reject_missing_scope_mismatched_claims_and_terminal_grants() {
    let data = json!({"iss":ISSUER,"sub":"user","nonce":"test","exp":105,"aud":"registered"});
    assert!(validate_claims(&data, "registered", "test", 100).is_ok());
    for field in ["iss", "sub", "nonce", "exp", "aud"] {
        let mut bad = data.clone();
        bad[field] = Value::Null;
        assert!(validate_claims(&bad, "registered", "test", 100).is_err());
    }
    assert!(validate_claims(&data, "registered", "test", 105).is_err());
    assert!(revoked(&json!({"error":"invalid_grant"})));
    assert!(!revoked(&json!({"error":{"code":"server_error"}})));
    let no_plan = json!({"access_token":"t","token_type":"Bearer","expires_in":3600,"refresh_token":"r","id_token":"identity","scope":"openid email"});
    assert!(
        !Credentials::from_response(&no_plan, None)
            .unwrap()
            .enabled()
    );
}

// Generate a disposable test identity entirely in memory with Windows .NET.
// Only synthetic claims and the public key are returned by the helper.
fn signed(nonce: &str) -> (Value, String) {
    use std::os::windows::process::CommandExt;
    let header = B64.encode(br#"{"alg":"RS256","kid":"test"}"#);
    let claims=B64.encode(json!({"iss":ISSUER,"exp":now().unwrap()+3600,"sub":"user","aud":"registered","nonce":nonce,"email":"test@example.invalid"}).to_string());
    let input = format!("{header}.{claims}");
    let out=std::process::Command::new(std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join(r"System32\WindowsPowerShell\v1.0\powershell.exe"))
        .creation_flags(0x08000000)
        .args(["-NoProfile","-NonInteractive","-Command",r#"
        $ErrorActionPreference='Stop'
        $rsa=[System.Security.Cryptography.RSACng]::new(2048)
        $p=$rsa.ExportParameters($false)
        [Convert]::ToBase64String($p.Modulus)
        [Convert]::ToBase64String($p.Exponent)
        [Convert]::ToBase64String($rsa.SignData([Text.Encoding]::ASCII.GetBytes($env:GITFLUX_TEST_CLAIMS),[Security.Cryptography.HashAlgorithmName]::SHA256,[Security.Cryptography.RSASignaturePadding]::Pkcs1))
        $rsa.Dispose()"#])
        .env("GITFLUX_TEST_CLAIMS",&input).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let parts = std::str::from_utf8(&out.stdout)
        .unwrap()
        .lines()
        .map(|s| {
            s.replace('+', "-")
                .replace('/', "_")
                .trim_end_matches('=')
                .to_owned()
        })
        .collect::<Vec<_>>();
    let keys = json!({"keys":[{"kid":"test","alg":"RS256","use":"sig","kty":"RSA","n":parts[0],"e":parts[1]}]});
    (keys, format!("{input}.{}", parts[2]))
}

fn receive(server: &TcpListener) -> (TcpStream, String) {
    let start = std::time::Instant::now();
    let mut stream = loop {
        if let Ok((stream, _)) = server.accept() {
            break stream;
        }
        assert!(start.elapsed() < Duration::from_secs(12));
        thread::sleep(Duration::from_millis(5));
    };
    stream.set_nonblocking(false).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(4)))
        .unwrap();
    let mut data = Vec::new();
    let mut buf = [0; 4096];
    loop {
        let n = stream.read(&mut buf).unwrap();
        assert!(n > 0);
        data.extend_from_slice(&buf[..n]);
        if let Some(i) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = std::str::from_utf8(&data[..i]).unwrap().to_lowercase();
            let len = head
                .lines()
                .find_map(|s| s.strip_prefix("content-length: "))
                .map_or(0, |s| s.parse::<usize>().unwrap());
            if data.len() >= i + 4 + len {
                break;
            }
        }
    }
    (stream, String::from_utf8(data).unwrap())
}

fn mock_http(port: u16) -> Http {
    Http {
        local: Some(format!("http://127.0.0.1:{port}")),
        client: reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(12))
            .build()
            .unwrap(),
    }
}

#[test]
fn browser_pkce_roundtrip_rotates_once_and_revokes() {
    // The child simulates a second copy of the desktop app, with its own
    // address space and the same disposable, encrypted Windows profile.
    if let Some(path) = std::env::var_os("GITFLUX_TEST_ROTATION_DIR") {
        let dir = PathBuf::from(path);
        let port = std::env::var("GITFLUX_TEST_ROTATION_PORT")
            .unwrap()
            .parse()
            .unwrap();
        let id = std::env::var("GITFLUX_TEST_ROTATION_ID").unwrap();
        let sid = std::env::var("GITFLUX_TEST_ROTATION_SESSION").unwrap();
        assert_eq!(
            access_token(&dir, &id, &sid, &mock_http(port), &|| false).unwrap(),
            "second"
        );
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_path_buf();
    let server = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    server.set_nonblocking(true).unwrap();
    let port = server.local_addr().unwrap().port();
    let http = mock_http(port);
    let (send, rx) = std::sync::mpsc::channel::<String>();
    let worker = thread::spawn(move || {
        let url = Url::parse(&rx.recv().unwrap()).unwrap();
        assert_eq!(url.host_str(), Some("auth.openai.com"));
        let p = url.query_pairs().collect::<HashMap<_, _>>();
        assert_eq!(p["client_id"], "dynamic_agent_client");
        assert_eq!(p["agent_name_hint"], "GitFlux");
        assert!(p["ext_agent_host_id"].starts_with("urn:uuid:"));
        let callback = Url::parse(&p["redirect_uri"]).unwrap();
        let addr = callback.socket_addrs(|| None).unwrap()[0];
        assert!(addr.ip().is_loopback());
        let mut browser = TcpStream::connect(addr).unwrap();
        write!(browser,"GET /auth/callback?state={}&code=test&client_id=registered HTTP/1.1\r\nHost: {addr}\r\n\r\n",p["state"]).unwrap();
        let (keys, jwt) = signed(&p["nonce"]);
        let wrong = format!(
            "{}.{}.{}",
            jwt.split('.').next().unwrap(),
            B64.encode("bad"),
            jwt.split('.').next_back().unwrap()
        );
        assert!(identity(&wrong, &keys, "registered", &p["nonce"]).is_err());
        for index in 0..6 {
            let (mut stream, request) = receive(&server);
            let body = match index {
                0 => {
                    assert!(request.starts_with("GET /.well-known/jwks.json "));
                    keys.to_string()
                }
                1 => {
                    let form = Url::parse(&format!(
                        "http://localhost/?{}",
                        request.split_once("\r\n\r\n").unwrap().1
                    ))
                    .unwrap();
                    let v = form.query_pairs().collect::<HashMap<_, _>>();
                    assert_eq!(v["client_id"], "registered");
                    assert_eq!(v["redirect_uri"], p["redirect_uri"]);
                    assert_eq!(
                        B64.encode(digest::digest(
                            &digest::SHA256,
                            v["code_verifier"].as_bytes()
                        )),
                        p["code_challenge"]
                    );
                    json!({"id_token":jwt,"access_token":"first","token_type":"Bearer","expires_in":1,"refresh_token":"old","scope":SCOPE}).to_string()
                }
                2 => {
                    assert!(request.contains("refresh_token=old"));
                    json!({"access_token":"second","refresh_token":"new","token_type":"Bearer","expires_in":3600}).to_string()
                }
                3 => {
                    assert!(
                        request.starts_with("GET /v1/models ") && request.contains("Bearer second")
                    );
                    json!({"models":[{"visibility":"list","slug":"test"}]}).to_string()
                }
                4 => {
                    assert!(
                        request.starts_with("POST /v1/responses ")
                            && request.contains("Bearer second")
                    );
                    let val = json!({"type":"response.output_text.delta","delta":"{\"title\":\"更新示例\",\"body\":\"\"}"});
                    format!(
                        "data: {val}\n\ndata: {{\"type\":\"response.completed\",\"response\":{{\"status\":\"completed\"}}}}\n\n"
                    )
                }
                _ => {
                    assert!(
                        request.starts_with("POST /api/accounts/oauth/revoke ")
                            && request.contains("token=new")
                    );
                    String::new()
                }
            };
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
    });
    let (user, welcome) = login_in(
        dir.clone(),
        &http,
        None,
        |url| {
            send.send(url).unwrap();
            Ok(())
        },
        &|| false,
    )
    .unwrap();
    assert!(user.enabled && welcome);
    let session_id = session(&dir, &user.id, &|| false).unwrap();
    let gate = Vault::lock(&dir, &|| false).unwrap();
    let renew = || {
        std::process::Command::new(std::env::current_exe().unwrap())
            .arg("--exact")
            .arg("auth::tests::browser_pkce_roundtrip_rotates_once_and_revokes")
            .env("GITFLUX_TEST_ROTATION_DIR", &dir)
            .env("GITFLUX_TEST_ROTATION_PORT", port.to_string())
            .env("GITFLUX_TEST_ROTATION_ID", &user.id)
            .env("GITFLUX_TEST_ROTATION_SESSION", &session_id)
            .spawn()
            .unwrap()
    };
    let mut a = renew();
    let mut b = renew();
    drop(gate);
    assert!(a.wait().unwrap().success());
    assert!(b.wait().unwrap().success());
    let (_, refreshed) = Store::open(&dir, &|| false).unwrap();
    assert_eq!(
        refreshed
            .account(&user.id)
            .unwrap()
            .credentials
            .as_ref()
            .unwrap()
            .refresh,
        "new"
    );
    let provider = ChatGpt {
        account: user.id.clone(),
        dir: dir.clone(),
        session: session_id,
        choice: platform::ModelChoice {
            model: "test".into(),
            effort: DEFAULT.into(),
        },
        http,
    };
    assert_eq!(provider.access(&|| false).unwrap().models[0].id, "test");
    let summary = ai::summarize(
        &provider,
        b"diff --git a/example b/example\n+abc\n",
        &|| false,
    )
    .unwrap();
    assert_eq!(summary.message, "更新示例");
    assert!(logout_in(dir.clone(), Some(provider.http), &user.id, &|| false).unwrap());
    assert!(session(&dir, &user.id, &|| false).is_err());
    worker.join().unwrap();
}
