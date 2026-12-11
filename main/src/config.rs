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

impl Config {
    /// 外殼提供 app config 路徑；不將服務金鑰放進此 map。
    pub fn read_settings(path: &Path) -> Result<std::collections::BTreeMap<String, String>, String> {
        match std::fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("設定檔格式錯誤：{e}")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(std::collections::BTreeMap::new()),
            Err(e) => Err(format!("無法讀取設定檔：{e}")),
        }
    }

    pub fn write_settings(path: &Path, values: &std::collections::BTreeMap<String, String>) -> Result<(), String> {
        std::fs::create_dir_all(path.parent().ok_or("設定檔目錄無效")?)
            .map_err(|e| format!("無法建立設定目錄：{e}"))?;
        let bytes = serde_json::to_vec_pretty(values).map_err(|e| format!("無法編碼設定：{e}"))?;
        std::fs::write(path, bytes).map_err(|e| format!("無法儲存設定：{e}"))
    }
}

#[cfg(test)]
mod settings_tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn persists_settings_and_reports_invalid_json() {
        let directory = std::env::temp_dir().join(format!("bilateral-core-settings-{}", std::process::id()));
        let path = directory.join("settings.json");
        assert!(Config::read_settings(&path).unwrap().is_empty());
        let values = BTreeMap::from([("POSE_PROVIDER".into(), "auto".into()), ("CAMERA_INDEX".into(), "2".into())]);
        Config::write_settings(&path, &values).unwrap();
        assert_eq!(Config::read_settings(&path).unwrap(), values);
        std::fs::write(&path, b"invalid json").unwrap();
        assert!(Config::read_settings(&path).unwrap_err().starts_with("設定檔格式錯誤："));
        std::fs::remove_dir_all(directory).unwrap();
    }
}
