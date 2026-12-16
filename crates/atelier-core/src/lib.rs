//! Prompt Atelier의 핵심 기능. 화면과 명령줄이 함께 쓴다.

pub mod analysis;
pub mod app_update;
pub mod azure;
pub mod catalog;
pub mod civitai;
pub mod cli_engine;
pub mod color_theme;
pub mod comfy;
pub mod config;
pub mod credential;
pub mod delete;
pub mod detect;
pub mod download;
pub mod embedded;
pub mod folders;
pub mod history;
pub mod huggingface;
pub mod i18n;
pub mod lora_manager;
pub mod model;
pub mod model_files;
pub mod model_info;
pub mod model_ops;
pub mod model_updates;
pub mod ollama;
pub mod paths;
pub mod process;
pub mod process_info;
pub mod profile;
pub mod progress;
pub mod recipes;
mod recycle;
pub mod resolution;
pub mod results;
pub mod running;
pub mod server;
pub mod sound;
pub mod stats;
pub mod store;
pub mod styles;
pub mod tagger;
pub mod translate;
pub mod upscale;
pub mod util;
pub mod video;
pub mod video_sound;
pub mod webdrop;

#[cfg(test)]
mod i18n_scan;
#[cfg(test)]
mod tests;

/// 번역 키와 자리에 넣을 값. 문장은 보여 줄 때 그때의 언어로 만든다.
#[derive(Debug, Clone, PartialEq)]
pub struct Msg {
    pub key: &'static str,
    pub args: Vec<(&'static str, String)>,
}

impl Msg {
    pub fn new(key: &'static str, args: Vec<(&'static str, String)>) -> Msg {
        Msg { key, args }
    }
}

impl From<&'static str> for Msg {
    fn from(key: &'static str) -> Msg {
        Msg {
            key,
            args: Vec::new(),
        }
    }
}

impl std::fmt::Display for Msg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&i18n::text(self.key, &self.args))
    }
}

/// 사용자에게 보여 주는 오류. 어떤 오류인지는 문장이 아니라 `msg.key`로 구분한다.
#[derive(Debug, Clone)]
pub struct Error {
    pub msg: Msg,
    /// 운영체제나 서버가 알려 준 원문. 번역하지 않는다.
    pub detail: Option<String>,
}

impl Error {
    pub fn new(msg: impl Into<Msg>) -> Error {
        Error {
            msg: msg.into(),
            detail: None,
        }
    }

    pub fn is(&self, key: &str) -> bool {
        self.msg.key == key
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.msg.fmt(f)?;
        match &self.detail {
            Some(detail) => write!(f, " ({detail})"),
            None => Ok(()),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

pub fn fail<T>(msg: impl Into<Msg>) -> Result<T> {
    Err(Error::new(msg))
}

/// 어떤 작업 중이었는지를 오류에 붙인다. 원래 오류는 `detail`에 남는다.
pub trait Context<T> {
    fn context(self, what: impl Into<Msg>) -> Result<T>;
}

impl<T, E: std::fmt::Display> Context<T> for std::result::Result<T, E> {
    fn context(self, what: impl Into<Msg>) -> Result<T> {
        self.map_err(|error| Error {
            msg: what.into(),
            detail: Some(error.to_string()),
        })
    }
}
