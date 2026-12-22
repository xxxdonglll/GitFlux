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
    pub fn receiving(&self) -> bool {
        !self.text.is_empty()
    }
    pub fn complete(&self) -> bool {
        self.completed
    }
    pub fn feed(&mut self, bytes: &[u8]) -> Result<()> {
        self.bytes += bytes.len();
        ensure!(
            self.bytes <= crate::config::STREAM_BYTES,
            i18n::ui().invalid_chatgpt_response
        );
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
            ensure!(self.completed, i18n::ui().invalid_chatgpt_response);
            return Ok(());
        }
        let v: Value = serde_json::from_slice(&self.data)
            .map_err(|_| anyhow::anyhow!(i18n::ui().invalid_chatgpt_response))?;
        match v["type"]
            .as_str()
            .context(i18n::ui().invalid_chatgpt_response)?
        {
            "response.output_text.delta" => {
                ensure!(!self.completed, i18n::ui().invalid_chatgpt_response);
                self.text.push_str(
                    v["delta"]
                        .as_str()
                        .context(i18n::ui().invalid_chatgpt_response)?,
                );
                ensure!(
                    self.text.len() <= ai_core::limits::RESPONSE_BYTES,
                    i18n::ui().invalid_chatgpt_response
                );
            }
            "response.failed" | "response.incomplete" | "error" => return Err(failure(0, &v)),
            "response.refusal.delta" | "response.refusal.done" => {
                bail!(i18n::ui().chatgpt_request_declined)
            }
            "response.completed" => {
                let response = &v["response"];
                ensure!(
                    !self.completed
                        && response["status"] == "completed"
                        && response["error"].is_null(),
                    i18n::ui().invalid_chatgpt_response
                );
                self.completed = true;
                self.tokens = response["usage"]["total_tokens"].as_u64();
            }
            _ => {}
        }
        Ok(())
    }
    pub fn finish(self) -> Result<Response> {
        if !self.completed {
            return Err(ai_core::TemporaryFailure::error(
                i18n::ui().chatgpt_network_error,
                None,
            ));
        }
        ensure!(
            !self.text.trim().is_empty(),
            i18n::ui().invalid_chatgpt_response
        );
        Ok(Response {
            json: self.text,
            tokens: self.tokens,
        })
    }
}
