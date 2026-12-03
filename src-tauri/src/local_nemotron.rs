use crate::nemotron::Nemotron;
use std::{path::PathBuf, sync::Mutex};
use tauri::Manager;

const MODEL_DIR: &str = "sherpa-onnx-nemotron-speech-streaming-en-0.6b-160ms-int8-2026-04-25";

#[derive(Default)]
pub struct LocalNemotron(Mutex<Option<Nemotron>>);

fn model_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    if let Some(dir) = std::env::var_os("TRANSCRIBER_NEMOTRON_MODEL_DIR") {
        return Ok(PathBuf::from(dir));
    }
    if let Some(root) = std::env::var_os("TRANSCRIBER_LOCALASR_DIR") {
        return Ok(PathBuf::from(root).join("models").join(MODEL_DIR));
    }
    app.path()
        .app_data_dir()
        .map(|dir| dir.join("models").join(MODEL_DIR))
        .map_err(|err| format!("Could not locate Transcriber model directory: {err}"))
}

#[tauri::command]
pub async fn local_nemotron(
    app: tauri::AppHandle,
    action: String,
    wav: Option<String>,
    phrases: Option<Vec<String>>,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let backend = app.state::<LocalNemotron>();
        let mut recognizer = backend
            .0
            .lock()
            .map_err(|_| "Nemotron backend is unavailable")?;
        if recognizer.is_none() {
            match action.as_str() {
                "warmup" | "start" => {
                    let cache_dir = app.path().app_cache_dir().map_err(|err| err.to_string())?;
                    *recognizer = Some(Nemotron::load(&model_dir(&app)?, &cache_dir)?);
                }
                "cancel" => return Ok(String::new()),
                _ => return Err("Nemotron backend is unavailable".into()),
            }
        }
        let result = recognizer
            .as_mut()
            .ok_or("Nemotron backend is unavailable")?
            .request(
                &action,
                wav.as_deref(),
                phrases.as_deref().unwrap_or_default(),
            );
        if result.is_err() {
            *recognizer = None;
        }
        result
    })
    .await
    .map_err(|err| err.to_string())?
}
