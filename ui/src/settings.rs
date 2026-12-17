use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf, sync::Mutex};
use tauri::State;

const KEYS: &[(&str, &str)] = &[
    ("SERIAL_MODE", "auto"),
    ("SERIAL_PORT", ""),
    ("TCP_ADDRESS", "127.0.0.1:9000"),
    ("CAMERA_INDEX", "0"),
    ("CAMERA_FILE", ""),
    ("LLM_BASE_URL", ""),
    ("LLM_MODEL", ""),
    ("POSE_PROVIDER", "auto"),
    ("DLL_PATHS", ""),
];

pub struct Settings {
    path: PathBuf,
    saved: Mutex<BTreeMap<String, String>>,
    effective: BTreeMap<String, String>,
    overrides: BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize)]
pub struct View {
    saved: BTreeMap<String, String>,
    effective: BTreeMap<String, String>,
    overrides: Vec<String>,
    debug: bool,
}

pub fn load(directory: PathBuf) -> Result<Settings, Box<dyn std::error::Error>> {
    let path = directory.join("settings.json");
    let mut saved = main::Config::read_settings(&path)?;
    saved.retain(|key, _| KEYS.iter().any(|(name, _)| key == name));
    let mut overrides: BTreeMap<String, String> = KEYS
        .iter()
        .filter_map(|(key, _)| std::env::var(key).ok().map(|value| ((*key).into(), value)))
        .collect();
    // 舊版的 GPU 選項遷移到 tch，保留使用者選擇 GPU 的意圖。
    for values in [&mut saved, &mut overrides] {
        if let Some(provider) = values.get_mut("POSE_PROVIDER") {
            if provider == "tensorrt" {
                *provider = "tch".into();
            }
        }
    }
    // 保留測試腳本原本以 DEBUG / SERIAL_PORT 控制輸入的語意。
    if !overrides.contains_key("SERIAL_MODE") {
        let mode = if overrides.get("SERIAL_PORT").is_some_and(|p| !p.is_empty()) {
            Some("port")
        } else if std::env::var("DEBUG").is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true")) {
            Some("off")
        } else {
            None
        };
        if let Some(mode) = mode {
            overrides.insert("SERIAL_MODE".into(), mode.into());
        }
    }
    for (key, default) in KEYS {
        saved.entry((*key).into()).or_insert_with(|| {
            if *key == "DLL_PATHS" {
                std::env::var_os("CUDA_PATH")
                    .map(|base| {
                        let base = PathBuf::from(base);
                        format!(
                            "{}\n{}",
                            base.join("bin").display(),
                            base.join("lib").join("x64").display()
                        )
                    })
                    .unwrap_or_default()
            } else {
                (*default).into()
            }
        });
    }
    let mut effective = saved.clone();
    effective.extend(overrides.clone());
    Ok(Settings {
        path,
        saved: Mutex::new(saved),
        effective,
        overrides,
    })
}

impl Settings {
    pub fn apply(&self) -> Result<(), Box<dyn std::error::Error>> {
        for (key, value) in &self.effective {
            std::env::set_var(key, value);
        }
        if let Some(paths) = self.effective.get("DLL_PATHS") {
            let mut entries: Vec<PathBuf> = paths
                .lines()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
                .collect();
            entries.extend(std::env::split_paths(
                &std::env::var_os("PATH").unwrap_or_default(),
            ));
            let path =
                std::env::join_paths(entries).map_err(|e| format!("DLL 搜尋路徑無效：{e}"))?;
            std::env::set_var("PATH", path);
        }
        Ok(())
    }
}

#[tauri::command]
pub fn settings_get(settings: State<'_, Settings>) -> Result<View, String> {
    Ok(View {
        saved: settings.saved.lock().map_err(|_| "設定無法讀取")?.clone(),
        effective: settings.effective.clone(),
        overrides: settings.overrides.keys().cloned().collect(),
        debug: main::Config::from_env().debug,
    })
}

#[tauri::command]
pub fn settings_save(
    values: BTreeMap<String, String>,
    settings: State<'_, Settings>,
    serial: State<'_, crate::serial_input::SerialHandle>,
) -> Result<(), String> {
    let mut saved = settings.saved.lock().map_err(|_| "設定無法讀取")?;
    let mut next = saved.clone();
    for (key, _) in KEYS {
        if let Some(value) = values.get(*key) {
            next.insert((*key).into(), value.trim().to_owned());
        }
    }
    let mut effective = next.clone();
    effective.extend(settings.overrides.clone());
    let mode = match effective["SERIAL_MODE"].as_str() {
        "off" => crate::serial_input::ModeKind::Off,
        "auto" => crate::serial_input::ModeKind::Auto,
        "port" if !effective["SERIAL_PORT"].is_empty() => crate::serial_input::ModeKind::Port,
        _ => return Err("請選擇按壓板來源，指定埠時須填寫埠名".into()),
    };
    if !matches!(
        effective["POSE_PROVIDER"].as_str(),
        "auto" | "cpu" | "tch"
    ) {
        return Err("請選擇推論引擎".into());
    }
    if effective["CAMERA_INDEX"].parse::<u32>().is_err() {
        return Err("鏡頭編號須為非負整數".into());
    }
    if effective["TCP_ADDRESS"]
        .parse::<std::net::SocketAddr>()
        .is_err()
    {
        return Err("TCP 位址須為 IP:埠號".into());
    }
    main::Config::write_settings(&settings.path, &next)?;
    *saved = next;
    serial.set_mode(crate::serial_input::ModeSpec {
        kind: mode,
        name: Some(effective["SERIAL_PORT"].clone()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_view_json_matches_contract_and_never_contains_key() {
        let view = View {
            saved: BTreeMap::from([("POSE_PROVIDER".into(), "auto".into())]),
            effective: BTreeMap::from([("POSE_PROVIDER".into(), "cpu".into())]),
            overrides: vec!["POSE_PROVIDER".into()],
            debug: true,
        };
        let json = r#"{"saved":{"POSE_PROVIDER":"auto"},"effective":{"POSE_PROVIDER":"cpu"},"overrides":["POSE_PROVIDER"],"debug":true}"#;
        assert_eq!(serde_json::to_string(&view).unwrap(), json);
        let decoded: View = serde_json::from_str(json).unwrap();
        assert_eq!(serde_json::to_string(&decoded).unwrap(), json);
        assert!(!KEYS.iter().any(|(key, _)| *key == "LLM_API_KEY"));
    }

    #[test]
    fn load_excludes_unknown_and_secret_fields_and_fills_defaults() {
        let directory =
            std::env::temp_dir().join(format!("bilateral-settings-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(
            directory.join("settings.json"),
            br#"{"LLM_API_KEY":"do-not-persist","CAMERA_INDEX":"3"}"#,
        )
        .unwrap();
        let settings = load(directory.clone()).unwrap();
        let saved = settings.saved.lock().unwrap();
        assert_eq!(saved["CAMERA_INDEX"], "3");
        assert_eq!(saved["TCP_ADDRESS"], "127.0.0.1:9000");
        assert!(!saved.contains_key("LLM_API_KEY"));
        assert_eq!(saved.len(), KEYS.len());
        std::fs::remove_dir_all(directory).unwrap();
    }
}
