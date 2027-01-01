//! 모델 서버 찾기: 이 컴퓨터의 Ollama(11434)·LM Studio(1234)와 사용자가 적은 주소.
// 모양의 근거: https://docs.ollama.com/api/tags, /api/show (ollama api/types.go),
// https://lmstudio.ai/docs/developer/rest/list, llama.cpp tools/server README(`/props`),
// vLLM `/v1/models`의 max_model_len.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::Kind;

const OLLAMA: &str = "http://127.0.0.1:11434";
const LM_STUDIO: &str = "http://127.0.0.1:1234";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Model {
    /// 서버에 보내는 이름.
    pub id: String,
    pub name: String,
    /// 쓸 수 있는 가장 긴 문맥(0이면 모른다).
    pub context: u64,
    /// 도구를 쓸 수 있나(모르면 None).
    pub tools: Option<bool>,
    pub vision: bool,
    /// Ollama의 클라우드 모델: 이 컴퓨터가 아니라 Ollama 회사의 서버가 돌린다.
    pub remote: bool,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Found {
    /// Ollama · LM Studio · 빈 글(적은 주소)
    pub app: &'static str,
    pub kind: Kind,
    pub url: String,
    pub models: Vec<Model>,
}

/// 적은 주소를 다듬는다: 빠진 `http://`를 붙이고 끝의 `/`와 API 길을 뗀다.
pub fn address(text: &str) -> Option<String> {
    let text = text.trim().trim_end_matches('/');
    if text.is_empty() {
        return None;
    }
    let full = if text.contains("://") {
        text.to_string()
    } else {
        format!("http://{text}")
    };
    let full = full.trim_end_matches("/chat/completions");
    let url = reqwest::Url::parse(full).ok()?;
    let fine = matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none();
    fine.then(|| url.as_str().trim_end_matches('/').to_string())
}

enum Miss {
    Off,
    Status(u16),
    Unreadable,
}

async fn fetch(
    client: &reqwest::Client,
    url: &str,
    key: Option<&str>,
    body: Option<Value>,
) -> Result<Value, Miss> {
    let mut request = match body {
        Some(body) => client
            .post(url)
            .header("content-type", "application/json")
            .body(body.to_string()),
        None => client.get(url),
    };
    if let Some(key) = key {
        request = request.header("authorization", format!("Bearer {key}"));
    }
    let answer = request.send().await.map_err(|_| Miss::Off)?;
    if answer.status().as_u16() != 200 {
        return Err(Miss::Status(answer.status().as_u16()));
    }
    let bytes = answer.bytes().await.map_err(|_| Miss::Off)?;
    serde_json::from_slice(&bytes).map_err(|_| Miss::Unreadable)
}

/// `/api/tags`의 모델들. 도구·문맥은 `/api/show`로 채운다.
pub fn ollama_tags(tags: &Value) -> Option<Vec<Model>> {
    let list = tags["models"].as_array()?;
    Some(
        list.iter()
            .filter_map(|m| {
                let id = m["model"].as_str().or_else(|| m["name"].as_str())?;
                let given = |key: &str| m[key].as_str().is_some_and(|v| !v.is_empty());
                Some(Model {
                    id: id.into(),
                    name: id.trim_end_matches(":latest").into(),
                    remote: given("remote_host") || given("remote_model"),
                    ..Model::default()
                })
            })
            .collect(),
    )
}

pub fn ollama_show(model: &mut Model, show: &Value) {
    if let Some(caps) = show["capabilities"].as_array() {
        model.tools = Some(caps.iter().any(|c| c == "tools"));
        model.vision = caps.iter().any(|c| c == "vision");
    }
    let info = show["model_info"].as_object();
    model.context = info
        .and_then(|i| {
            i.iter()
                .find(|(k, _)| k.ends_with(".context_length"))?
                .1
                .as_u64()
        })
        .unwrap_or(0);
    let given = |key: &str| show[key].as_str().is_some_and(|v| !v.is_empty());
    model.remote |= given("remote_host") || given("remote_model");
}

/// LM Studio `GET /api/v1/models`.
pub fn lm_studio(list: &Value) -> Option<Vec<Model>> {
    Some(
        list["models"]
            .as_array()?
            .iter()
            .filter(|m| m["type"] == "llm")
            .filter_map(|m| {
                let id = m["key"].as_str()?;
                // 올려 둔 모델은 올릴 때 정한 길이가 한도다.
                let loaded = m["loaded_instances"][0]["config"]["context_length"].as_u64();
                Some(Model {
                    id: id.into(),
                    name: m["display_name"].as_str().unwrap_or(id).into(),
                    context: loaded.or(m["max_context_length"].as_u64()).unwrap_or(0),
                    tools: m["capabilities"]["trained_for_tool_use"].as_bool(),
                    vision: m["capabilities"]["vision"] == true,
                    remote: false,
                })
            })
            .collect(),
    )
}

/// `GET /v1/models`. 문맥 길이는 서버마다 이름이 다르다.
pub fn openai(list: &Value) -> Option<Vec<Model>> {
    Some(
        list["data"]
            .as_array()?
            .iter()
            .filter_map(|m| {
                let id = m["id"].as_str()?;
                let context = [
                    "max_model_len",
                    "max_input_tokens",
                    "context_length",
                    "context_window",
                ]
                .iter()
                .find_map(|k| m[*k].as_u64())
                .or_else(|| m["meta"]["n_ctx"].as_u64())
                .unwrap_or(0);
                Some(Model {
                    id: id.into(),
                    name: id.into(),
                    context,
                    ..Model::default()
                })
            })
            .collect(),
    )
}

async fn with_shown(
    client: &reqwest::Client,
    base: &str,
    key: Option<&str>,
    mut models: Vec<Model>,
) -> Vec<Model> {
    // 하나가 늦어도 나머지를 막지 않게 짧은 한도의 client로 차례로 묻는다(로컬이라 수 ms).
    for model in models.iter_mut().take(60) {
        let body = json!({ "model": model.id });
        if let Ok(show) = fetch(client, &format!("{base}/api/show"), key, Some(body)).await {
            ollama_show(model, &show);
        }
    }
    models
}

fn quick() -> Option<reqwest::Client> {
    super::client(Duration::from_secs(1), Duration::from_secs(4)).ok()
}

pub async fn running() -> Vec<Found> {
    let Some(client) = quick() else {
        return Vec::new();
    };
    let ollama = async {
        let tags = fetch(&client, &format!("{OLLAMA}/api/tags"), None, None)
            .await
            .ok()?;
        let models = with_shown(&client, OLLAMA, None, ollama_tags(&tags)?).await;
        Some(Found {
            app: "Ollama",
            kind: Kind::Ollama,
            url: OLLAMA.into(),
            models,
        })
    };
    let studio = async {
        let list = fetch(&client, &format!("{LM_STUDIO}/api/v1/models"), None, None)
            .await
            .ok()?;
        Some(Found {
            app: "LM Studio",
            kind: Kind::Openai,
            url: format!("{LM_STUDIO}/v1"),
            models: lm_studio(&list)?,
        })
    };
    let (ollama, studio) = tokio::join!(ollama, studio);
    ollama.into_iter().chain(studio).collect()
}

pub async fn at(text: &str, key: Option<&str>) -> Result<Found, String> {
    let url = address(text).ok_or("address")?;
    let client =
        super::client(Duration::from_secs(6), Duration::from_secs(10)).map_err(|_| "failed")?;
    let root = url.trim_end_matches("/v1").to_string();
    let v1 = if url.ends_with("/v1") {
        url.clone()
    } else {
        format!("{url}/v1")
    };

    let list = fetch(&client, &format!("{v1}/models"), key, None).await;
    if matches!(list, Err(Miss::Off)) {
        return Err("local-off".into());
    }
    // Ollama는 OpenAI 모양으로도 답하지만 그 길로는 문맥 길이를 정할 수 없다.
    if let Ok(tags) = fetch(&client, &format!("{root}/api/tags"), key, None).await {
        if let Some(models) = ollama_tags(&tags) {
            if models.is_empty() {
                return Err("local-no-model".into());
            }
            let models = with_shown(&client, &root, key, models).await;
            return Ok(Found {
                app: "Ollama",
                kind: Kind::Ollama,
                url: root,
                models,
            });
        }
    }
    if let Ok(list) = fetch(&client, &format!("{root}/api/v1/models"), key, None).await {
        if let Some(models) = lm_studio(&list).filter(|m| !m.is_empty()) {
            return Ok(Found {
                app: "LM Studio",
                kind: Kind::Openai,
                url: v1,
                models,
            });
        }
    }
    let list = match list {
        Ok(list) => list,
        Err(Miss::Status(401 | 403)) => return Err("local-denied".into()),
        Err(_) => return Err("failed".into()),
    };
    let mut models = openai(&list).ok_or("failed")?;
    if models.is_empty() {
        return Err("local-no-model".into());
    }
    // llama.cpp: 띄울 때 정한 길이.
    if models.iter().all(|m| m.context == 0) {
        if let Ok(props) = fetch(&client, &format!("{root}/props"), key, None).await {
            let n = props["default_generation_settings"]["n_ctx"]
                .as_u64()
                .unwrap_or(0);
            models.iter_mut().for_each(|m| m.context = n);
        }
    }
    Ok(Found {
        app: "",
        kind: Kind::Openai,
        url: v1,
        models,
    })
}

/// 보내기 전의 짧은 확인: 서버가 켜져 있고 그 모델이 아직 있나. 없는 것만 오류로 낸다.
pub async fn alive(target: &super::chat::Target) -> Result<(), &'static str> {
    let client =
        super::client(Duration::from_secs(4), Duration::from_secs(8)).map_err(|_| "failed")?;
    let base = target.url.trim_end_matches('/');
    let key = target.key.as_deref();
    match target.kind {
        Kind::Ollama => {
            let body = json!({ "model": target.model });
            match fetch(&client, &format!("{base}/api/show"), key, Some(body)).await {
                Ok(show) => {
                    let mut model = Model::default();
                    ollama_show(&mut model, &show);
                    match model {
                        Model { remote: true, .. } => Err("local-remote"),
                        Model {
                            tools: Some(false), ..
                        } => Err("local-no-tools"),
                        _ => Ok(()),
                    }
                }
                Err(Miss::Off) => Err("local-off"),
                Err(Miss::Status(404)) => Err("local-no-model"),
                Err(_) => Ok(()),
            }
        }
        Kind::Openai => match fetch(&client, &format!("{base}/models"), key, None).await {
            Err(Miss::Off) => Err("local-off"),
            Err(Miss::Status(401 | 403)) => Err("local-denied"),
            // 이름이 목록에 없는 서버도 있다(별칭): 막지 않고 답할 때 가린다.
            _ => Ok(()),
        },
    }
}
