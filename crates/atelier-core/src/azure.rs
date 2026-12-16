//! Azure OpenAI의 비전 모델로 그림을 읽는다. 이 프로그램에서 그림을 이 PC 밖으로 보내는 유일한 길이다.

use crate::config::{AnalysisBackend, Config};
use crate::{Context, Error, Result, fail, msg};
use serde_json::{Value, json};
use std::time::Duration;

/// 키를 보내도 되는 주소의 끝부분. 모두 Microsoft가 리소스에 주는 도메인이다.
const HOSTS: [&str; 3] = [
    ".openai.azure.com",
    ".services.ai.azure.com",
    ".cognitiveservices.azure.com",
];
/// 추론에 쓰는 토큰도 여기에서 나가므로 넉넉히 준다
pub const MAX_TOKENS: u32 = 8000;

/// 포털에서 복사한 어떤 주소든 리소스의 호스트만 남긴다. 허용한 곳이 아니면 `None`.
pub fn host(endpoint: &str) -> Option<String> {
    let text = endpoint.trim();
    let rest = match text.split_once("://") {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("https") => rest,
        Some(_) => return None,
        None => text,
    };
    let host = rest.split(['/', '?', '#']).next()?.to_ascii_lowercase();
    // `@`, `:` 같은 글자가 섞인 주소는 받지 않는다
    let plain = host
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.');
    let known = HOSTS.iter().any(|end| {
        host.strip_suffix(end)
            .is_some_and(|name| !name.is_empty() && !name.contains('.'))
    });
    (plain && known).then_some(host)
}

/// 분석을 시작할 수 있을 만큼 설정이 갖춰졌는지. 키가 있는지는 `has_key`를 함께 본다.
pub fn configured(config: &Config, has_key: bool) -> bool {
    config.analysis_backend != AnalysisBackend::Azure
        || (has_key
            && host(&config.azure_endpoint).is_some()
            && !config.azure_deployment.trim().is_empty())
}

/// strict 모드는 객체에 `additionalProperties: false`를 요구한다. 사용자의 형식 파일은 고치지 않고 보낼 때 더한다.
pub(crate) fn strict(schema: &Value) -> Value {
    let mut schema = schema.clone();
    if let Some(object) = schema.as_object_mut()
        && object.get("type").and_then(Value::as_str) == Some("object")
    {
        object.insert("additionalProperties".into(), Value::Bool(false));
    }
    schema
}

pub fn body(deployment: &str, prompt: &str, image: Option<&str>, schema: &Value) -> Value {
    let mut content = vec![json!({"type": "text", "text": prompt})];
    if let Some(image) = image {
        content.push(json!({"type": "image_url",
            "image_url": {"url": format!("data:image/png;base64,{image}")}}));
    }
    json!({
        "model": deployment.trim(),
        "max_completion_tokens": MAX_TOKENS,
        "messages": [{"role": "user", "content": content}],
        "response_format": {"type": "json_schema", "json_schema": {"name": "analysis", "strict": true, "schema": strict(schema)}},
    })
}

/// 응답에서 모델이 쓴 글을 꺼낸다. 비어 있는 이유가 다르면 다른 오류로 알려 준다.
pub fn read_reply(status: u16, text: &str) -> Result<String> {
    let reply: Value = serde_json::from_str(text).unwrap_or(Value::Null);
    if !(200..300).contains(&status) {
        let said = reply["error"]["message"]
            .as_str()
            .or_else(|| reply["message"].as_str())
            .unwrap_or(text);
        let detail = Some(said.chars().take(300).collect());
        let key = match status {
            401 | 403 => "error.azure.key",
            404 => "error.azure.deployment",
            429 => "error.azure.busy",
            _ if reply["error"]["code"] == "content_filter" => "error.azure.filtered",
            _ => {
                return Err(Error {
                    msg: msg!("error.azure.refused", status = status),
                    detail,
                });
            }
        };
        return Err(Error {
            msg: key.into(),
            detail,
        });
    }
    let choice = &reply["choices"][0];
    match choice["finish_reason"].as_str() {
        Some("content_filter") => return fail("error.azure.filtered"),
        Some("length") => return fail("error.azure.length"),
        _ => {}
    }
    if let Some(refusal) = choice["message"]["refusal"].as_str() {
        return Err(Error {
            msg: "error.azure.declined".into(),
            detail: Some(refusal.chars().take(300).collect()),
        });
    }
    match choice["message"]["content"]
        .as_str()
        .filter(|t| !t.trim().is_empty())
    {
        Some(text) => Ok(text.to_owned()),
        None => fail("error.azure.no_text"),
    }
}

pub fn chat(config: &Config, prompt: &str, image: Option<&str>, schema: &Value) -> Result<String> {
    let Some(host) = host(&config.azure_endpoint) else {
        return fail("error.azure.endpoint");
    };
    let Some(key) = crate::credential::read(crate::credential::AZURE_KEY) else {
        return fail("error.azure.no_key");
    };
    // 다른 곳으로 넘겨주는 응답을 따라가면 키가 새므로 따라가지 않는다
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .max_redirects(0)
        .http_status_as_error(false)
        .https_only(true)
        .timeout_connect(Some(Duration::from_secs(30)))
        .timeout_global(Some(Duration::from_secs(300)))
        .user_agent("PromptAtelier")
        .build()
        .into();
    let payload = serde_json::to_vec(&body(&config.azure_deployment, prompt, image, schema))
        .context("error.azure.connect")?;
    let mut reply = agent
        .post(format!("https://{host}/openai/v1/chat/completions"))
        .header("api-key", &key)
        .header("content-type", "application/json")
        .send(&payload[..])
        .context("error.azure.connect")?;
    let status = reply.status().as_u16();
    let text = reply
        .body_mut()
        .read_to_string()
        .context("error.azure.connect")?;
    read_reply(status, &text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_goes_only_to_azure_resource_hosts() {
        for good in [
            "https://example.openai.azure.com/",
            "https://a-1.services.ai.azure.com/api/projects/p",
            "  A.cognitiveservices.azure.com  ",
            "HTTPS://a.openai.azure.com/openai/v1/",
        ] {
            assert!(host(good).is_some(), "{good}");
        }
        for bad in [
            "",
            "http://a.openai.azure.com",
            "https://openai.azure.com",
            "https://.openai.azure.com",
            "https://a.openai.azure.com.evil.test",
            "https://a.openai.azure.com@evil.test",
            "https://evil.test/.openai.azure.com",
            "https://a.openai.azure.com:8443",
            "https://evil.test?x=a.openai.azure.com",
            "https://b.a.openai.azure.com",
        ] {
            assert_eq!(host(bad), None, "{bad}");
        }
    }

    #[test]
    fn request_carries_picture_and_strict_schema_only() {
        let sent = body(
            " gpt ",
            "say",
            Some("QUJD"),
            &json!({"type": "object", "properties": {}, "required": []}),
        );
        assert_eq!(sent["model"], "gpt");
        assert_eq!(
            sent["messages"][0]["content"][1]["image_url"]["url"],
            "data:image/png;base64,QUJD"
        );
        assert_eq!(
            sent["response_format"]["json_schema"]["schema"]["additionalProperties"],
            false
        );
        assert!(sent.get("temperature").is_none());
    }

    #[test]
    fn every_empty_reply_has_its_own_reason() {
        let ok = r#"{"choices":[{"finish_reason":"stop","message":{"content":"{}"}}]}"#;
        assert_eq!(read_reply(200, ok).unwrap(), "{}");
        let cases = [
            (401, r#"{"error":{"message":"no"}}"#, "error.azure.key"),
            (
                404,
                r#"{"error":{"message":"no"}}"#,
                "error.azure.deployment",
            ),
            (429, "", "error.azure.busy"),
            (
                400,
                r#"{"error":{"code":"content_filter","message":"x"}}"#,
                "error.azure.filtered",
            ),
            (500, "boom", "error.azure.refused"),
            (
                200,
                r#"{"choices":[{"finish_reason":"length","message":{"content":""}}]}"#,
                "error.azure.length",
            ),
            (
                200,
                r#"{"choices":[{"finish_reason":"content_filter","message":{}}]}"#,
                "error.azure.filtered",
            ),
            (
                200,
                r#"{"choices":[{"finish_reason":"stop","message":{"refusal":"no"}}]}"#,
                "error.azure.declined",
            ),
            (200, r#"{"choices":[]}"#, "error.azure.no_text"),
        ];
        for (status, text, key) in cases {
            assert!(
                read_reply(status, text).unwrap_err().is(key),
                "{status} {text}"
            );
        }
    }
}
