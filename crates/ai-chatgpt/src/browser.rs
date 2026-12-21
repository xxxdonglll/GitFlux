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
        let socket = TcpListener::bind(("127.0.0.1", 0))
            .context(i18n::ui().cannot_start_local_chatgpt_callback)?;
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
        while start.elapsed() < crate::config::SIGN_IN_TIMEOUT {
            check(stop)?;
            let (mut stream, _) = match self.socket.accept() {
                Ok(v) => v,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(65));
                    continue;
                }
                Err(_) => bail!(i18n::ui().cannot_receive_chatgpt_callback),
            };
            let Some(url) = request(&mut stream, &self.redirect) else {
                continue;
            };
            let result = parse(&url, state, existing);
            let (status, text) = match &result {
                None => (
                    "400 Bad Request",
                    i18n::ui().invalid_request_return_to_gitflux,
                ),
                Some(Err(_)) => ("400 Bad Request", i18n::ui().authorization_incomplete),
                Some(Ok(_)) => ("200 OK", i18n::ui().authorization_received),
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
        bail!(i18n::ui().chatgpt_sign_in_timed_out_sign)
    }
}

fn request(stream: &mut TcpStream, redirect: &str) -> Option<Url> {
    stream.set_nonblocking(false).ok()?;
    stream
        .set_read_timeout(Some(crate::config::CALLBACK_TIMEOUT))
        .ok()?;
    stream
        .set_write_timeout(Some(crate::config::CALLBACK_TIMEOUT))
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
        ensure!(
            !fields.contains_key("error"),
            i18n::ui().chatgpt_authorization_canceled_or_denied
        );
        let id = fields
            .get("client_id")
            .map(|s| s.as_ref())
            .or(existing)
            .context(i18n::ui().missing_registration_id)?;
        ensure!(
            models::valid_id(id)
                && id != "dynamic_agent_client"
                && existing.is_none_or(|s| id == s),
            i18n::ui().chatgpt_account_mismatch
        );
        let code = fields
            .get("code")
            .filter(|s| !s.is_empty())
            .context(i18n::ui().missing_authorization_code)?;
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
