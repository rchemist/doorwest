//! App Store에 올라온 새 버전 확인(iOS). Android는 Google Play가 직접 알려 준다(UpdateBridge.kt).
//! Apple의 공개 조회 주소에서 이 앱의 버전 번호만 읽는다. 문서나 사용자 정보는 보내지 않는다.
#![cfg_attr(not(target_os = "ios"), allow(dead_code))]

use serde_json::Value;

#[cfg(target_os = "ios")]
const LOOKUP: &str = "https://itunes.apple.com/lookup?id=6837432419&country=kr";

/// "1.2.3" → [1, 2, 3]. 숫자가 아닌 조각이 있으면 None.
fn parts(version: &str) -> Option<Vec<u64>> {
    version.trim().split('.').map(|p| p.parse().ok()).collect()
}

/// 조각 수가 달라도 견준다("17" = "17.0").
fn newer(a: &str, b: &str) -> Option<bool> {
    let (mut a, mut b) = (parts(a)?, parts(b)?);
    let len = a.len().max(b.len());
    a.resize(len, 0);
    b.resize(len, 0);
    Some(a > b)
}

/// 조회 답에서 지금보다 새롭고 이 iOS에 깔 수 있는 버전.
fn newer_in(answer: &str, current: &str, system: &str) -> Option<String> {
    let answer: Value = serde_json::from_str(answer).ok()?;
    let app = answer["results"].get(0)?;
    let version = app["version"].as_str()?;
    let needs = app["minimumOsVersion"].as_str().unwrap_or("0");
    (newer(version, current)? && !newer(needs, system)?).then(|| version.to_string())
}

#[cfg(target_os = "ios")]
fn look(current: &str) -> Option<String> {
    use std::io::Read;
    let os = objc2_foundation::NSProcessInfo::processInfo().operatingSystemVersion();
    let system = format!("{}.{}.{}", os.majorVersion, os.minorVersion, os.patchVersion);
    let response = ureq::AgentBuilder::new()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .get(LOOKUP)
        .call()
        .ok()?;
    let mut answer = String::new();
    response.into_reader().take(1 << 20).read_to_string(&mut answer).ok()?;
    newer_in(&answer, current, &system)
}

/// App Store의 새 버전. 없거나 확인하지 못했거나 iOS가 아니면 None.
#[tauri::command]
pub async fn store_version(app: tauri::AppHandle) -> Option<String> {
    #[cfg(target_os = "ios")]
    {
        let current = app.package_info().version.to_string();
        tauri::async_runtime::spawn_blocking(move || look(&current)).await.ok().flatten()
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = app;
        None
    }
}

#[cfg(test)]
mod tests {
    use super::newer_in;

    fn answer(version: &str, needs: &str) -> String {
        format!(r#"{{"resultCount":1,"results":[{{"version":"{version}","minimumOsVersion":"{needs}"}}]}}"#)
    }

    #[test]
    fn only_a_newer_version_this_ios_can_run_is_offered() {
        let found = |v, needs, current, system| newer_in(&answer(v, needs), current, system);
        assert_eq!(found("0.2.10", "15.0", "0.2.9", "17.4.1").as_deref(), Some("0.2.10"));
        assert_eq!(found("0.2.8", "15.0", "0.2.8", "17.4.1"), None);
        assert_eq!(found("0.2.8", "15.0", "0.2.9", "17.4.1"), None);
        assert_eq!(found("0.3.0", "18.0", "0.2.8", "17.4.1"), None);
        assert_eq!(found("0.3", "17", "0.2.8", "17.0.0").as_deref(), Some("0.3"));
    }

    #[test]
    fn an_answer_it_cannot_read_offers_nothing() {
        for text in ["", "<html>", r#"{"resultCount":0,"results":[]}"#, &answer("beta", "15.0")] {
            assert_eq!(newer_in(text, "0.2.8", "17.0"), None, "{text}");
        }
    }
}
