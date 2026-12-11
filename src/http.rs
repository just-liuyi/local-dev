//! 极简 HTTP 客户端：GET 文本或二进制。走环境变量里的代理（HTTP_PROXY / HTTPS_PROXY）。

use std::io::Read;
use std::time::Duration;

fn agent(read_secs: u64) -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(read_secs))
        .user_agent("local-dev/0.1")
        .build()
}

fn check(url: &str, response: ureq::Response) -> Result<ureq::Response, String> {
    if response.status() != 200 {
        return Err(format!("{url}：HTTP {}", response.status()));
    }
    Ok(response)
}

/// 取回 URL 的正文；非 200 视为失败。
pub fn get(url: &str) -> Result<String, String> {
    let response = agent(45)
        .get(url)
        .call()
        .map_err(|e| format!("{url}：{e}"))?;
    check(url, response)?
        .into_string()
        .map_err(|e| format!("{url}：读取失败：{e}"))
}

/// 取回 URL 的二进制内容（下载安装包用），读超时放宽到 3 分钟。
pub fn get_bytes(url: &str) -> Result<Vec<u8>, String> {
    let response = agent(180)
        .get(url)
        .call()
        .map_err(|e| format!("{url}：{e}"))?;
    let mut out = Vec::new();
    check(url, response)?
        .into_reader()
        .read_to_end(&mut out)
        .map_err(|e| format!("{url}：读取失败：{e}"))?;
    Ok(out)
}
