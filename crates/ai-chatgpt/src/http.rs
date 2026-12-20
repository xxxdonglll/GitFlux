use super::*;
use reqwest::{Client, RequestBuilder, redirect::Policy};

pub(crate) struct Http {
    pub client: Client,
    #[cfg(test)]
    pub local: Option<String>,
}
impl Http {
    pub fn new() -> Result<Self> {
        let client = Client::builder()
            .https_only(true)
            .redirect(Policy::none())
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(20))
            .retry(reqwest::retry::never())
            .user_agent(concat!("GitFlux/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(network)?;
        Ok(Self {
            client,
            #[cfg(test)]
            local: None,
        })
    }
    // Production always uses the fixed OpenAI origins and HTTPS-only transport.
    pub fn endpoint(&self, url: &str) -> String {
        #[cfg(test)]
        if let Some(base) = &self.local {
            return format!("{base}{}", reqwest::Url::parse(url).unwrap().path());
        }
        url.to_owned()
    }
    pub fn json(&self, req: RequestBuilder, stop: &Stop<'_>) -> Result<Value> {
        run(stop, async { read(send(req).await?).await })
    }
}

pub fn run<T>(stop: &Stop<'_>, work: impl Future<Output = Result<T>>) -> Result<T> {
    check(stop)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let out = runtime.block_on(async {
        let mut work = std::pin::pin!(work);
        loop {
            check(stop)?;
            if let Ok(result) = tokio::time::timeout(Duration::from_millis(60), &mut work).await {
                return result;
            }
        }
    });
    runtime.shutdown_background();
    out
}
pub fn network(e: reqwest::Error) -> anyhow::Error {
    if e.is_timeout() {
        anyhow::anyhow!("ChatGPT 请求超时，请稍后再试")
    } else {
        anyhow::anyhow!("无法连接 ChatGPT，请检查网络或代理")
    }
}
pub async fn read(mut res: reqwest::Response) -> Result<Value> {
    let mut data = zeroize::Zeroizing::new(Vec::new());
    while let Some(chunk) = res.chunk().await.map_err(network)? {
        ensure!(data.len() + chunk.len() <= 2 * 1024 * 1024, "{INVALID}");
        data.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&data).map_err(|_| anyhow::anyhow!(INVALID))
}
pub async fn send(builder: RequestBuilder) -> Result<reqwest::Response> {
    let res = builder.send().await.map_err(network)?;
    let status = res.status().as_u16();
    if status != 200 {
        return Err(failure(status, &read(res).await.unwrap_or_default()));
    }
    Ok(res)
}
