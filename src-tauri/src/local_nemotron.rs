use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::Mutex;

#[derive(Default)]
pub struct LocalNemotron(Mutex<Option<Worker>>);

struct Worker {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Worker {
    fn start() -> Result<Self, String> {
        let root = std::env::var_os("TRANSCRIBER_LOCALASR_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../localasr"));
        let mut child = Command::new(root.join(".venv/bin/python"))
            .args(["-u", "-c", include_str!("local_nemotron.py")])
            .arg(root.join("src"))
            .env("ASR_THREADS", "2")
            .env("PYTHONDONTWRITEBYTECODE", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|err| format!("Could not start Nemotron in {}: {err}", root.display()))?;
        let input = child.stdin.take().expect("piped stdin");
        let output = BufReader::new(child.stdout.take().expect("piped stdout"));
        let mut worker = Self {
            child,
            input,
            output,
        };
        worker.reply()?;
        Ok(worker)
    }

    fn reply(&mut self) -> Result<String, String> {
        let mut line = String::new();
        if self
            .output
            .read_line(&mut line)
            .map_err(|e| e.to_string())?
            == 0
        {
            return Err("Nemotron worker exited unexpectedly".into());
        }
        let response: Value = serde_json::from_str(&line)
            .map_err(|err| format!("Invalid Nemotron worker response: {err}"))?;
        if let Some(text) = response.get("text").and_then(Value::as_str) {
            Ok(text.into())
        } else {
            Err(response
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("Invalid Nemotron worker response")
                .into())
        }
    }

    fn request(&mut self, action: &str, wav: Option<String>) -> Result<String, String> {
        writeln!(self.input, "{}", json!({"action": action, "wav": wav}))
            .and_then(|_| self.input.flush())
            .map_err(|err| format!("Nemotron worker connection closed: {err}"))?;
        self.reply()
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[tauri::command]
pub async fn local_nemotron(
    app: tauri::AppHandle,
    action: String,
    wav: Option<String>,
) -> Result<String, String> {
    use tauri::Manager;

    tauri::async_runtime::spawn_blocking(move || {
        let backend = app.state::<LocalNemotron>();
        let mut worker = backend
            .0
            .lock()
            .map_err(|_| "Nemotron backend is unavailable")?;
        match action.as_str() {
            "warmup" | "start" if worker.is_none() => *worker = Some(Worker::start()?),
            "cancel" if worker.is_none() => return Ok(String::new()),
            _ => {}
        }
        if action == "warmup" {
            return Ok(String::new());
        }
        let result = worker
            .as_mut()
            .ok_or("Nemotron worker is unavailable")?
            .request(&action, wav);
        if result.is_err() {
            *worker = None;
        }
        result
    })
    .await
    .map_err(|err| err.to_string())?
}
