//! 이 PC의 ComfyUI와 Ollama에만 접속하는 작은 HTTP 클라이언트.

use crate::{Context, Error, Result, fail};
use crate::{msg, t};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::Duration;

#[derive(Clone)]
pub struct Local {
    base: String,
    agent: ureq::Agent,
    /// ComfyUI는 이 이름의 접속에 진행률을 보낸다
    client_id: String,
}

/// 프롬프트와 그림 정보가 PC 밖으로 나가지 않도록 루프백 주소만 받는다.
pub fn check_loopback(url: &str) -> Result<()> {
    let rest = url
        .strip_prefix("http://")
        .ok_or_else(|| Error::new("error.url.scheme"))?;
    let authority = rest.trim_end_matches('/');
    if authority.contains(['/', '@', '?', '#']) {
        return fail("error.url.host_port");
    }
    let host = match authority.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or_default(),
        None => authority.split(':').next().unwrap_or_default(),
    };
    if !["127.0.0.1", "localhost", "::1"].contains(&host) {
        return fail(msg!("error.url.loopback", url = url));
    }
    Ok(())
}

/// 선택값에 따라 하위 입력이 정해지는 입력의 형식 이름
const DYNAMIC_COMBO: &str = "COMFY_DYNAMICCOMBO_V3";

fn declared<'a>(inputs: &'a Value, name: &str) -> Option<&'a Value> {
    inputs["required"]
        .get(name)
        .or_else(|| inputs["optional"].get(name))
}

/// 노드 정보에서 한 입력의 설명을 찾는다. `크기방식.배율`처럼 점이 있는 이름은 `values`에서 고른 방식의 하위 입력이다.
fn input_spec<'a>(info: &'a Value, values: &Value, key: &str) -> Option<&'a Value> {
    if let Some(spec) = declared(&info["input"], key) {
        return Some(spec);
    }
    let (base, sub) = key.rsplit_once('.')?;
    let parent = input_spec(info, values, base).filter(|spec| spec[0] == DYNAMIC_COMBO)?;
    let chosen = values[base].as_str()?;
    let option = parent[1]["options"]
        .as_array()?
        .iter()
        .find(|option| option["key"] == chosen)?;
    declared(&option["inputs"], sub)
}

/// 고를 수 있는 값이 정해진 입력이면 그 목록
fn allowed_values(spec: &Value) -> Option<Vec<&str>> {
    let list = if spec[0].is_array() {
        &spec[0]
    } else {
        &spec[1]["options"]
    };
    let items = list.as_array()?;
    let dynamic = spec[0] == DYNAMIC_COMBO;
    Some(
        items
            .iter()
            .filter_map(|item| {
                if dynamic {
                    item["key"].as_str()
                } else {
                    item.as_str()
                }
            })
            .collect(),
    )
}

pub struct OutputFile {
    pub subfolder: String,
    pub filename: String,
}

pub enum JobState {
    /// 아직 대기 중이거나 실행 중
    Waiting,
    Done(Vec<OutputFile>),
    Failed(String),
    /// 대기열에도 기록에도 없음 (ComfyUI를 다시 켠 경우 등)
    Unknown,
}

impl Local {
    pub fn new(base: &str) -> Result<Local> {
        check_loopback(base)?;
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(120)))
            .max_redirects(0)
            .proxy(None)
            .http_status_as_error(false)
            .build();
        Ok(Local {
            base: base.trim_end_matches('/').to_owned(),
            agent: config.into(),
            client_id: "prompt-atelier".into(),
        })
    }

    pub fn with_client_id(mut self, id: String) -> Local {
        self.client_id = id;
        self
    }

    /// 오래 걸리는 요청(그림 분석)에만 쓴다.
    pub fn with_timeout(mut self, timeout: Duration) -> Local {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(timeout))
            .max_redirects(0)
            .proxy(None)
            .http_status_as_error(false)
            .build();
        self.agent = config.into();
        self
    }

    /// 지정한 작업 하나만 취소한다. 다른 작업은 지우거나 멈추지 않는다.
    pub fn cancel(&self, prompt_id: &str) -> Result<()> {
        self.post("/queue", &json!({"delete": [prompt_id]}))?;
        // prompt_id를 주면 ComfyUI는 그 작업이 실행 중일 때만 멈춘다. id 없이 부르지 않는다.
        self.post("/interrupt", &json!({"prompt_id": prompt_id}))?;
        Ok(())
    }

    fn read(
        &self,
        path: &str,
        response: std::result::Result<ureq::http::Response<ureq::Body>, ureq::Error>,
    ) -> Result<Value> {
        let mut response = response.context(msg!("error.http.connect", url = self.base))?;
        let status = response.status();
        let text = response
            .body_mut()
            .with_config()
            .limit(64 * 1024 * 1024)
            .read_to_string()
            .context("error.http.read")?;
        if !status.is_success() {
            let detail: String = text.chars().take(600).collect();
            return Err(Error {
                msg: msg!("error.http.status", path = path, status = status),
                detail: Some(detail),
            });
        }
        if text.trim().is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_str(&text).context("error.http.not_json")
    }

    pub fn get(&self, path: &str) -> Result<Value> {
        self.read(path, self.agent.get(format!("{}{path}", self.base)).call())
    }

    pub fn post(&self, path: &str, body: &Value) -> Result<Value> {
        let request = self
            .agent
            .post(format!("{}{path}", self.base))
            .header("Content-Type", "application/json");
        self.read(path, request.send(body.to_string()))
    }

    fn node_info(&self, class: &str) -> Result<Value> {
        let safe: String = class
            .bytes()
            .map(|b| {
                if b.is_ascii_alphanumeric() || b == b'_' {
                    (b as char).to_string()
                } else {
                    format!("%{b:02X}")
                }
            })
            .collect();
        Ok(self
            .get(&format!("/object_info/{safe}"))?
            .get(class)
            .cloned()
            .unwrap_or(Value::Null))
    }

    /// 한 노드 입력에서 고를 수 있는 값의 목록
    pub fn choices(&self, class: &str, input: &str) -> Result<Vec<String>> {
        let info = self.node_info(class)?;
        let spec = &info["input"]["required"][input];
        let list = if spec[0].is_array() {
            &spec[0]
        } else {
            &spec[1]["options"]
        };
        let Some(list) = list.as_array() else {
            return fail(msg!("error.comfy.list", name = format!("{class}.{input}")));
        };
        Ok(list
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect())
    }

    /// 그래프의 모델 이름이 ComfyUI 목록에 없으면, 다운로드 목록에서 같은 파일로 인정하는 위치를 찾아 바꾼다.
    /// 전용 파일을 계열 폴더에 두지 않은 설치에서도 그대로 쓰게 한다.
    pub fn resolve_models(&self, graph: &mut Value, catalog: &crate::catalog::Catalog) {
        let Some(nodes) = graph.as_object_mut() else {
            return;
        };
        for node in nodes.values_mut() {
            let class = node["class_type"].as_str().unwrap_or_default().to_owned();
            let Some(inputs) = node["inputs"].as_object_mut() else {
                continue;
            };
            for (key, value) in inputs {
                let Some(name) = value
                    .as_str()
                    .filter(|v| v.to_ascii_lowercase().ends_with(".safetensors"))
                else {
                    continue;
                };
                // 목록을 읽지 못하면 그대로 두고 아래의 검사에 맡긴다
                let Ok(list) = self.choices(&class, key) else {
                    continue;
                };
                if let Some(found) = catalog
                    .resolve(name, &list)
                    .filter(|found| found.as_str() != name)
                {
                    *value = Value::String(found.clone());
                }
            }
        }
    }

    /// 서버에 없는 노드나 파일을 보내기 전에 알아낸다.
    pub fn check_graph(&self, graph: &Value) -> Result<()> {
        self.check_graph_except(graph, None)
    }

    /// `skip`(노드, 입력)의 값은 목록과 비교하지 않는다. 출력 폴더의 이미지는 LoadImage의 목록에 없다.
    pub fn check_graph_except(&self, graph: &Value, skip: Option<(&str, &str)>) -> Result<()> {
        let Some(nodes) = graph.as_object() else {
            return fail("error.comfy.empty_graph");
        };
        let mut cache: HashMap<String, Value> = HashMap::new();
        let mut problems = Vec::new();
        for (id, node) in nodes {
            let class = node["class_type"].as_str().unwrap_or_default().to_owned();
            if !cache.contains_key(&class) {
                cache.insert(class.clone(), self.node_info(&class)?);
            }
            let info = &cache[&class];
            if info.is_null() {
                problems.push(t!("error.comfy.no_node", name = class));
                continue;
            }
            for (key, value) in node["inputs"].as_object().into_iter().flatten() {
                let Some(spec) = input_spec(info, &node["inputs"], key) else {
                    problems.push(t!(
                        "error.comfy.unknown_input",
                        name = format!("{id}.{key}")
                    ));
                    continue;
                };
                if skip == Some((id.as_str(), key.as_str())) {
                    continue;
                }
                if let (Some(list), Some(text)) = (allowed_values(spec), value.as_str())
                    && !list.is_empty()
                    && !list.contains(&text)
                {
                    problems.push(t!(
                        "error.comfy.not_in_list",
                        value = text,
                        name = format!("{class}.{key}")
                    ));
                }
            }
        }
        if problems.is_empty() {
            Ok(())
        } else {
            fail(msg!("error.comfy.graph", list = problems.join("; ")))
        }
    }

    /// ComfyUI의 입력 폴더 아래 `paths::OUTPUT_FOLDER`에 이미지를 올리고 LoadImage가 읽을 이름을 돌려준다.
    pub fn upload_image(&self, name: &str, data: &[u8]) -> Result<String> {
        const BOUNDARY: &str = "----PromptAtelierUpload7f3a9c21";
        if name.contains(['"', '\r', '\n', '/', '\\']) {
            return fail("error.comfy.upload");
        }
        let mut body = Vec::with_capacity(data.len() + 600);
        for (field, value) in [
            ("subfolder", crate::paths::OUTPUT_FOLDER),
            ("type", "input"),
            ("overwrite", "true"),
        ] {
            body.extend_from_slice(format!("--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{field}\"\r\n\r\n{value}\r\n").as_bytes());
        }
        body.extend_from_slice(format!("--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"image\"; filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n").as_bytes());
        body.extend_from_slice(data);
        body.extend_from_slice(format!("\r\n--{BOUNDARY}--\r\n").as_bytes());
        let request = self
            .agent
            .post(format!("{}/upload/image", self.base))
            .header(
                "Content-Type",
                format!("multipart/form-data; boundary={BOUNDARY}"),
            );
        let reply = self.read("/upload/image", request.send(&body[..]))?;
        let Some(saved) = reply["name"].as_str() else {
            return fail("error.comfy.upload");
        };
        Ok(
            match reply["subfolder"].as_str().filter(|s| !s.is_empty()) {
                Some(folder) => format!("{folder}/{saved}"),
                None => saved.to_owned(),
            },
        )
    }

    /// 대기열에 넣고 prompt_id를 돌려준다.
    pub fn submit(&self, graph: &Value) -> Result<String> {
        self.queue(graph, None)
    }

    /// 중간 그림의 방식(`preview_method`)을 정하는 요청. 선명한 방식(TAESD) 파일이 없으면 ComfyUI가 흐릿한 방식으로 보낸다.
    /// 서버 설정은 바꾸지 않고 이 요청에만 적용된다.
    pub fn submit_with_preview(&self, graph: &Value, method: &str) -> Result<String> {
        self.queue(graph, Some(method))
    }

    fn queue(&self, graph: &Value, preview: Option<&str>) -> Result<String> {
        if self.client_id.is_empty() {
            return fail("error.comfy.client");
        }
        let mut body = json!({"prompt": graph, "client_id": self.client_id});
        if let Some(method) = preview {
            body["extra_data"] = json!({"preview_method": method});
        }
        let reply = self.post("/prompt", &body)?;
        match reply["prompt_id"].as_str() {
            Some(id) => Ok(id.to_owned()),
            None => fail("error.comfy.no_job"),
        }
    }

    pub fn job_state(&self, prompt_id: &str) -> Result<JobState> {
        if !prompt_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
        {
            return fail("error.comfy.bad_job");
        }
        // 대기열을 먼저 보고 기록을 본다. 반대 순서면 그 사이에 끝난 작업을 놓칠 수 있다.
        let queue = self.get("/queue")?;
        let queued = ["queue_running", "queue_pending"].iter().any(|key| {
            queue[*key]
                .as_array()
                .into_iter()
                .flatten()
                .any(|item| item[1].as_str() == Some(prompt_id))
        });
        let history = self.get(&format!("/history/{prompt_id}"))?;
        let Some(entry) = history.get(prompt_id) else {
            return Ok(if queued {
                JobState::Waiting
            } else {
                JobState::Unknown
            });
        };
        if entry["status"]["status_str"].as_str() != Some("success") {
            let reasons: Vec<&str> = entry["status"]["messages"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|m| m[1]["exception_message"].as_str())
                .collect();
            return Ok(JobState::Failed(if reasons.is_empty() {
                t!("job.interrupted")
            } else {
                reasons.join(" / ")
            }));
        }
        let files = entry["outputs"]
            .as_object()
            .into_iter()
            .flatten()
            .flat_map(|(_, output)| output["images"].as_array().into_iter().flatten())
            .filter(|image| image["type"].as_str() == Some("output"))
            .filter_map(|image| {
                Some(OutputFile {
                    subfolder: image["subfolder"].as_str().unwrap_or_default().to_owned(),
                    filename: image["filename"].as_str()?.to_owned(),
                })
            })
            .collect();
        Ok(JobState::Done(files))
    }
}

/// 8GB GPU를 비워 주기 위해 Ollama가 올려 둔 모델을 내린다. Ollama가 꺼져 있으면 할 일이 없다.
pub fn release_ollama(url: &str) -> Result<Vec<String>> {
    let ollama = Local::new(url)?;
    let Ok(running) = ollama.get("/api/ps") else {
        return Ok(Vec::new());
    };
    let mut released = Vec::new();
    for name in running["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| m["name"].as_str())
    {
        ollama.post("/api/generate", &json!({"model": name, "keep_alive": 0}))?;
        released.push(name.to_owned());
    }
    Ok(released)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_inputs_that_depend_on_a_chosen_mode() {
        // 실행 중인 ComfyUI의 ResizeImageMaskNode가 답하는 모양
        let info = json!({"input": {"required": {
            "resize_type": ["COMFY_DYNAMICCOMBO_V3", {"options": [
                {"key": "scale dimensions", "inputs": {"required": {"width": ["INT", {}], "crop": ["COMBO", {"options": ["disabled", "center"]}]}}},
                {"key": "scale by multiplier", "inputs": {"required": {"multiplier": ["FLOAT", {}]}}}]}],
            "scale_method": [["area", "lanczos"], {}]}}});
        let values = json!({"resize_type": "scale by multiplier"});
        assert!(input_spec(&info, &values, "resize_type.multiplier").is_some());
        assert!(
            input_spec(&info, &values, "resize_type.width").is_none(),
            "고르지 않은 방식의 입력"
        );
        assert!(input_spec(&info, &values, "scale_method.multiplier").is_none());
        let chosen = input_spec(&info, &values, "resize_type").unwrap();
        assert_eq!(
            allowed_values(chosen),
            Some(vec!["scale dimensions", "scale by multiplier"])
        );
        assert_eq!(
            allowed_values(input_spec(&info, &values, "scale_method").unwrap()),
            Some(vec!["area", "lanczos"])
        );
        let other = json!({"resize_type": "scale dimensions"});
        assert_eq!(
            allowed_values(input_spec(&info, &other, "resize_type.crop").unwrap()),
            Some(vec!["disabled", "center"])
        );
    }
}
