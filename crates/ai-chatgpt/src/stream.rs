//! Buffer text privately. Even a complete JSON object can be followed by
//! a subscription error. Nothing is published until response.completed.
use super::*;
#[derive(Default)]
pub(super) struct Stream {
    line: Vec<u8>,
    data: Vec<u8>,
    text: String,
    bytes: usize,
    completed: bool,
    tokens: Option<u64>,
}
impl Stream {
    pub fn complete(&self) -> bool {
        self.completed
    }
    pub fn feed(&mut self, bytes: &[u8]) -> Result<()> {
        self.bytes += bytes.len();
        ensure!(self.bytes <= 8 * 1024 * 1024, "{INVALID}");
        for part in bytes.split_inclusive(|b| *b == b'\n') {
            self.line.extend_from_slice(part);
            if !self.line.ends_with(b"\n") {
                continue;
            }
            self.line.pop();
            if self.line.ends_with(b"\r") {
                self.line.pop();
            }
            if self.line.is_empty() {
                if !self.data.is_empty() {
                    self.event()?;
                    self.data.clear();
                }
            } else if let Some(value) = self.line.strip_prefix(b"data:") {
                if !self.data.is_empty() {
                    self.data.push(b'\n')
                }
                self.data
                    .extend_from_slice(value.strip_prefix(b" ").unwrap_or(value));
            }
            self.line.clear();
        }
        Ok(())
    }
    fn event(&mut self) -> Result<()> {
        if self.data == b"[DONE]" {
            ensure!(self.completed, "{INVALID}");
            return Ok(());
        }
        let v: Value = serde_json::from_slice(&self.data).map_err(|_| anyhow::anyhow!(INVALID))?;
        match v["type"].as_str().context(INVALID)? {
            "response.output_text.delta" => {
                ensure!(!self.completed, "{INVALID}");
                self.text.push_str(v["delta"].as_str().context(INVALID)?);
                ensure!(self.text.len() <= 1024 * 1024, "{INVALID}");
            }
            "response.failed" | "response.incomplete" | "error" => return Err(failure(0, &v)),
            "response.refusal.delta" | "response.refusal.done" => {
                bail!("ChatGPT 拒绝处理请求，未应用结果")
            }
            "response.completed" => {
                let response = &v["response"];
                ensure!(
                    !self.completed
                        && response["status"] == "completed"
                        && response["error"].is_null(),
                    "{INVALID}"
                );
                self.completed = true;
                self.tokens = response["usage"]["total_tokens"].as_u64();
            }
            _ => {}
        }
        Ok(())
    }
    pub fn finish(self) -> Result<Response> {
        ensure!(self.completed && !self.text.trim().is_empty(), "{INVALID}");
        Ok(Response {
            json: self.text,
            tokens: self.tokens,
        })
    }
}
