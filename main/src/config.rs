use std::path::{Path, PathBuf};

pub struct Config {
    pub debug: bool,
    pub llm_base_url: String,
    pub llm_model: String,
    pub llm_api_key: String,
    pub database_url: String,
    pub pose_model: Option<PathBuf>,
    pub pose_cpu_only: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            debug: true,
            llm_base_url: String::new(),
            llm_model: String::new(),
            llm_api_key: String::new(),
            database_url: String::new(),
            pose_model: None,
            pose_cpu_only: false,
        }
    }
}

impl Config {
    pub fn from_env() -> Self {
        let pose_model = std::env::var_os("POSE_MODEL")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .with_file_name("models")
                    .join("yolo11n-pose.onnx")
            });
        Self {
            debug: !std::env::var("DEBUG")
                .is_ok_and(|value| value == "0" || value.eq_ignore_ascii_case("false")),
            llm_base_url: std::env::var("LLM_BASE_URL").unwrap_or_default(),
            llm_model: std::env::var("LLM_MODEL").unwrap_or_default(),
            llm_api_key: std::env::var("LLM_API_KEY").unwrap_or_default(),
            database_url: std::env::var("DATABASE_URL").unwrap_or_default(),
            pose_model: Some(pose_model),
            pose_cpu_only: std::env::var("POSE_PROVIDER")
                .is_ok_and(|value| value.eq_ignore_ascii_case("cpu")),
        }
    }
}
