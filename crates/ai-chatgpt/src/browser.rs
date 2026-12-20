//! Only bind the browser callback to the local IPv4 loopback address.
//! Do not log the URL, echo query parameters or accept another request's state.
use super::*;
use reqwest::Url;
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    time::Instant,
};

const PATH: &str = "/auth/callback";
pub(super) struct Listener {
    socket: TcpListener,
    pub redirect: String,
}
impl Listener {
    pub fn new() -> Result<Self> {
        let socket =
            TcpListener::bind(("127.0.0.1", 0)).context("无法启动本机 ChatGPT 登录回调")?;
        socket.set_nonblocking(true)?;
        Ok(Self {
            redirect: format!("http://{}{PATH}", socket.local_addr()?),
            socket,
        })
    }
    pub fn wait(
        &self,
        state: &str,
        existing: Option<&str>,
        stop: &Stop<'_>,
    ) -> Result<(String, String)> {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(240) {
            check(stop)?;
            let (mut stream, _) = match self.socket.accept() {
                Ok(v) => v,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(65));
                    continue;
                }
                Err(_) => bail!("无法接收 ChatGPT 登录回调"),
            };
            let Some(url) = request(&mut stream, &self.redirect) else {
                continue;
            };
            let result = parse(&url, state, existing);
            let (status, text) = match &result {
                None => ("400 Bad Request", "此请求无效，请返回 GitFlux。"),
                Some(Err(_)) => ("400 Bad Request", "授权未完成，请返回 GitFlux。"),
                Some(Ok(_)) => (
                    "200 OK",
                    "GitFlux 已收到授权信息。请关闭此页面，返回应用查看登录结果。",
                ),
            };
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{text}",
                text.len()
            );
            if let Some(out) = result {
                return out;
            }
        }
        bail!("ChatGPT 登录已超时，请重新登录")
    }
}

fn request(stream: &mut TcpStream, redirect: &str) -> Option<Url> {
    stream.set_nonblocking(false).ok()?;
    stream
        .set_read_timeout(Some(Duration::from_millis(500)))
        .ok()?;
    stream
        .set_write_timeout(Some(Duration::from_millis(500)))
        .ok()?;
    let mut buf = [0; 16384];
    let mut n = 0;
    let start = Instant::now();
    while !buf[..n].windows(4).any(|s| s == b"\r\n\r\n") {
        if n == buf.len() || start.elapsed() > Duration::from_secs(2) {
            return None;
        }
        let count = stream.read(&mut buf[n..]).ok()?;
        if count == 0 {
            return None;
        }
        n += count;
    }
    let mut lines = std::str::from_utf8(&buf[..n]).ok()?.lines();
    let target = lines.next()?.strip_prefix("GET ")?.split_once(' ')?.0;
    if target.split_once('?')?.0 != PATH {
        return None;
    }
    let host = redirect.strip_prefix("http://")?.strip_suffix(PATH)?;
    if !lines.take_while(|s| !s.is_empty()).any(|s| {
        s.split_once(':')
            .is_some_and(|(k, v)| k.eq_ignore_ascii_case("host") && v.trim() == host)
    }) {
        return None;
    }
    Url::parse(&format!("http://{host}{target}")).ok()
}
fn parse(url: &Url, state: &str, existing: Option<&str>) -> Option<Result<(String, String)>> {
    let mut fields = std::collections::HashMap::new();
    for (k, v) in url.query_pairs() {
        if fields.insert(k, v).is_some() {
            return None;
        }
    }
    if fields.get("state")? != state {
        return None;
    }
    Some((|| {
        ensure!(!fields.contains_key("error"), "ChatGPT 授权已取消或被拒绝");
        let id = fields
            .get("client_id")
            .map(|s| s.as_ref())
            .or(existing)
            .context("未收到注册标识")?;
        ensure!(
            models::valid_id(id)
                && id != "dynamic_agent_client"
                && existing.is_none_or(|s| id == s),
            "ChatGPT 授权账号不匹配"
        );
        let code = fields
            .get("code")
            .filter(|s| !s.is_empty())
            .context("未收到授权码")?;
        Ok((id.into(), code.to_string()))
    })())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn callback_binds_registration_and_state() {
        let callback =
            |query: &str| Url::parse(&format!("http://127.0.0.1/auth/callback?{query}")).unwrap();
        let a = callback("state=s&code=a&client_id=c");
        assert!(parse(&a, "bad", None).is_none());
        assert!(parse(&a, "s", Some("b")).unwrap().is_err());
        assert_eq!(parse(&a, "s", None).unwrap().unwrap().0, "c");
        assert!(
            parse(&callback("state=s&code=x"), "s", None)
                .unwrap()
                .is_err()
        );
        assert!(parse(&callback("state=s&code=x&state=s"), "s", Some("z")).is_none());
        assert!(
            parse(&callback("state=s&error=access_denied"), "s", None)
                .unwrap()
                .is_err()
        );
    }
}
