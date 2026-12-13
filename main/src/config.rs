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
        let exe = std::env::current_exe().ok();
        let pose_model = model_path(exe.as_deref().and_then(Path::parent), std::env::var_os("POSE_MODEL"));
        Self {
            debug: debug_enabled(!cfg!(debug_assertions), std::env::var("DEBUG").ok().as_deref()),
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

fn debug_enabled(is_release: bool, value: Option<&str>) -> bool {
    value.map_or(!is_release, |v| v != "0" && !v.eq_ignore_ascii_case("false"))
}

pub(crate) fn model_path(exe_dir: Option<&Path>, override_path: Option<std::ffi::OsString>) -> PathBuf {
    override_path.filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| {
        exe_dir.map(|dir| dir.join("models/yolo11n-pose.onnx")).filter(|p| p.is_file())
            .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).with_file_name("models").join("yolo11n-pose.onnx"))
    })
}

#[cfg(test)]
mod portable_tests {
    use super::*;
    #[test]
    fn debug_defaults_and_explicit_values() {
        assert!(!debug_enabled(true, None));
        assert!(debug_enabled(false, None));
        for release in [true, false] {
            for value in ["0", "false", "FALSE"] { assert!(!debug_enabled(release, Some(value))); }
            for value in ["1", "true", ""] { assert!(debug_enabled(release, Some(value))); }
        }
    }
    #[test]
    fn portable_model_and_override() {
        let dir = std::env::temp_dir().join(format!("t34-model-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("models")).unwrap();
        let fallback = Path::new(env!("CARGO_MANIFEST_DIR")).with_file_name("models").join("yolo11n-pose.onnx");
        assert_eq!(model_path(Some(&dir), None), fallback);
        let model = dir.join("models/yolo11n-pose.onnx");
        std::fs::write(&model, []).unwrap();
        assert_eq!(model_path(Some(&dir), None), model);
        assert_eq!(model_path(Some(&dir), Some("explicit.onnx".into())), PathBuf::from("explicit.onnx"));
        assert_eq!(model_path(Some(&dir), Some("".into())), model);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
