//! 키마다 z.ai 모니터 API로 5시간·주간·월간 한도를 읽는다. 최소 20초 간격.
// 출처: rchemist harness glm-proxy(internal/glm/quota.go·limits.go).

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::pool::{lock, Limit};
use super::proxy::{now, Proxy};

pub const MONITOR_URL: &str = "https://api.z.ai/api/monitor/usage/quota/limit";
const MAX_BODY: usize = 256 * 1024;

/// 응답 모양 `{success, data: {limits: [{type, unit, number, percentage, nextResetTime(ms)}]}}`.
pub fn parse(body: &[u8]) -> Result<Vec<Limit>, String> {
    let doc: Value = serde_json::from_slice(body).map_err(|_| "invalid response".to_string())?;
    let limits = doc["data"]["limits"]
        .as_array()
        .filter(|_| doc["success"] == true)
        .ok_or("unexpected response")?;
    Ok(limits
        .iter()
        .map(|raw| {
            let kind = match raw["type"].as_str().unwrap_or("") {
                "TOKENS_LIMIT" => "tokens".into(),
                "CREDIT_LIMIT" => "credits".into(),
                "TIME_LIMIT" => "mcp".into(),
                other => other.to_lowercase().trim_end_matches("_limit").to_string(),
            };
            let unit = match raw["unit"].as_u64() {
                Some(3) => "h",
                Some(4) => "d",
                Some(5) => "mo",
                Some(6) => "w",
                _ => "",
            };
            let window = match raw["number"].as_u64() {
                Some(n) if !unit.is_empty() => format!("{n}{unit}"),
                _ => String::new(),
            };
            Limit {
                kind,
                window,
                percentage: raw["percentage"].as_f64(),
                reset_at: raw["nextResetTime"].as_f64().map(|ms| ms / 1000.0),
            }
        })
        .collect())
}

async fn fetch(proxy: &Proxy, secret: &str) -> Result<Vec<Limit>, String> {
    let request = proxy
        .client
        .get(&proxy.config.monitor_url)
        .header("Authorization", secret)
        .header("Accept", "application/json")
        .timeout(Duration::from_secs(10));
    let failed = |e: reqwest::Error| {
        if e.is_timeout() {
            "request timed out"
        } else {
            "request failed"
        }
        .to_string()
    };
    let mut response = request.send().await.map_err(failed)?;
    if !response.status().is_success() {
        return Err(format!("status {}", response.status().as_u16()));
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(failed)? {
        if body.len() + chunk.len() > MAX_BODY {
            return Err("response too large".into());
        }
        body.extend_from_slice(&chunk);
    }
    parse(&body)
}

pub async fn poll_once(proxy: &Proxy) {
    let keys = lock(&proxy.pool).secrets();
    for (alias, secret) in keys {
        let result = fetch(proxy, &secret).await;
        lock(&proxy.pool).polled(&alias, result, now());
    }
}

/// 앱이 도는 동안 돈다. 1308·키 추가는 `wake`로 앞당기되 `min_gap`은 지킨다.
pub async fn poll_forever(proxy: Arc<Proxy>) {
    let mut last_rescan = Instant::now();
    loop {
        let started = Instant::now();
        if started.duration_since(last_rescan) >= Duration::from_secs(600) {
            proxy.reload().await;
            last_rescan = started;
        }
        poll_once(&proxy).await;
        let _ = tokio::time::timeout(proxy.config.poll, proxy.wake.notified()).await;
        tokio::time::sleep(proxy.config.min_gap.saturating_sub(started.elapsed())).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monitor_limits_are_normalized() {
        let body = br#"{"success":true,"data":{"level":"pro","limits":[
            {"type":"TOKENS_LIMIT","unit":3,"number":5,"percentage":42,"nextResetTime":1767225600000},
            {"type":"TIME_LIMIT","unit":5,"number":1,"percentage":3}]}}"#;
        let limits = parse(body).unwrap();
        assert_eq!(
            limits[0],
            Limit {
                kind: "tokens".into(),
                window: "5h".into(),
                percentage: Some(42.0),
                reset_at: Some(1_767_225_600.0),
            }
        );
        assert_eq!(
            (limits[1].kind.as_str(), limits[1].window.as_str()),
            ("mcp", "1mo")
        );
        assert!(parse(br#"{"success":false,"msg":"no"}"#).is_err());
        assert!(parse(b"<html>").is_err());
    }
}
