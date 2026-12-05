use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter};
use uuid::Uuid;

use crate::error::{AppError, AppResult};

use super::protocol::{self, IncomingMessage};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const STATUS_EVENT: &str = "backend://status";

/// Receives engine events before they are forwarded to the renderer. The job
/// manager uses it to persist progress; a weak reference prevents an Arc cycle.
pub type EngineEventHook = Arc<dyn Fn(&str, Option<&str>, &Value) + Send + Sync>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum BackendState {
    Starting,
    Online,
    Offline,
    Crashed,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackendStatus {
    pub state: BackendState,
    pub pid: Option<u32>,
    pub engine_version: Option<String>,
    pub message: Option<String>,
}

#[derive(Debug)]
struct EngineCommand {
    program: PathBuf,
    args: Vec<String>,
    envs: Vec<(String, String)>,
    cwd: Option<PathBuf>,
}

struct RunningProcess {
    child: Child,
    stdin: ChildStdin,
    pid: u32,
}

/// Supervises the bundled Python engine. The process is isolated: a model
/// crash cannot take down the UI, and the next request restarts it safely.
pub struct BackendManager {
    app: AppHandle,
    status: Mutex<BackendStatus>,
    process: Mutex<Option<RunningProcess>>,
    pending: Mutex<HashMap<String, mpsc::Sender<Result<Value, String>>>>,
    event_hook: Mutex<Option<EngineEventHook>>,
}

impl BackendManager {
    pub fn new(app: AppHandle) -> Self {
        Self {
            app,
            status: Mutex::new(BackendStatus {
                state: BackendState::Offline,
                pid: None,
                engine_version: None,
                message: Some("The local AI engine has not started yet.".to_string()),
            }),
            process: Mutex::new(None),
            pending: Mutex::new(HashMap::new()),
            event_hook: Mutex::new(None),
        }
    }

    /// Install the event listener. Called once during setup.
    pub fn set_event_hook(&self, hook: EngineEventHook) {
        *self
            .event_hook
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(hook);
    }

    pub fn status(&self) -> BackendStatus {
        self.status
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    fn update_status(
        &self,
        state: BackendState,
        pid: Option<u32>,
        message: Option<String>,
        engine_version: Option<String>,
    ) {
        let status = {
            let mut guard = self
                .status
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.state = state;
            guard.pid = pid;
            guard.message = message;
            guard.engine_version = engine_version.or_else(|| guard.engine_version.clone());
            guard.clone()
        };
        self.emit_status(&status);
    }

    fn emit_status(&self, status: &BackendStatus) {
        if let Err(error) = self.app.emit(STATUS_EVENT, status) {
            log::warn!("Could not emit backend status: {error}");
        }
    }

    /// Start the engine if it is not already running. Safe to call repeatedly.
    pub fn start(self: &Arc<Self>) -> AppResult<()> {
        {
            let mut guard = self
                .process
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());

            if let Some(running) = guard.as_mut() {
                match running.child.try_wait() {
                    Ok(None) => return Ok(()),
                    Ok(Some(_)) | Err(_) => {
                        *guard = None;
                    }
                }
            }
        }

        let command = resolve_engine_command(&self.app)?;

        self.update_status(
            BackendState::Starting,
            None,
            Some("Starting the local AI engine…".to_string()),
            None,
        );

        let mut process_command = Command::new(&command.program);
        process_command
            .args(&command.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        for (key, value) in &command.envs {
            process_command.env(key, value);
        }
        if let Some(cwd) = &command.cwd {
            process_command.current_dir(cwd);
        }

        #[cfg(windows)]
        process_command.creation_flags(CREATE_NO_WINDOW);

        let mut child = process_command.spawn().map_err(|error| {
            let message = format!(
                "Could not start the local AI engine ({}). Run `npm run setup` or set CLIPFORGE_PYTHON. Details: {error}",
                command.program.display()
            );
            self.update_status(BackendState::Offline, None, Some(message.clone()), None);
            AppError::backend(message)
        })?;

        let pid = child.id();
        let Some(stdin) = child.stdin.take() else {
            let _ = child.kill();
            return Err(AppError::backend("The AI engine did not expose stdin."));
        };
        let Some(stdout) = child.stdout.take() else {
            let _ = child.kill();
            return Err(AppError::backend("The AI engine did not expose stdout."));
        };
        let Some(stderr) = child.stderr.take() else {
            let _ = child.kill();
            return Err(AppError::backend("The AI engine did not expose stderr."));
        };

        {
            let mut guard = self
                .process
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *guard = Some(RunningProcess { child, stdin, pid });
        }

        self.update_status(
            BackendState::Online,
            Some(pid),
            Some("Local AI engine is running.".to_string()),
            None,
        );

        spawn_stdout_reader(Arc::clone(self), stdout);
        spawn_stderr_reader(stderr);

        Ok(())
    }

    fn ensure_running(self: &Arc<Self>) -> AppResult<()> {
        let alive = {
            let mut guard = self
                .process
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            match guard.as_mut() {
                Some(running) => match running.child.try_wait() {
                    Ok(None) => true,
                    Ok(Some(_)) | Err(_) => {
                        *guard = None;
                        false
                    }
                },
                None => false,
            }
        };

        if alive {
            Ok(())
        } else {
            self.start()
        }
    }

    /// Send one request and wait for its matching response id.
    pub fn request(
        self: &Arc<Self>,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> AppResult<Value> {
        self.ensure_running()?;

        let id = Uuid::new_v4().to_string();
        let frame = protocol::request_frame(&id, method, &params);
        let (sender, receiver) = mpsc::channel();

        {
            let mut pending = self
                .pending
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            pending.insert(id.clone(), sender);
        }

        let write_result = {
            let mut guard = self
                .process
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            match guard.as_mut() {
                Some(running) => writeln!(running.stdin, "{frame}")
                    .and_then(|_| running.stdin.flush())
                    .map_err(|error| error.to_string()),
                None => Err("The local AI engine is not running.".to_string()),
            }
        };

        if let Err(error) = write_result {
            self.take_pending(&id);
            self.fail_all_pending("The local AI engine stopped before the request could be sent.");
            return Err(AppError::backend(format!(
                "Could not send the request to the AI engine: {error}"
            )));
        }

        match receiver.recv_timeout(timeout) {
            Ok(Ok(value)) => {
                if method == "ping" {
                    if let Some(version) = value.get("engineVersion").and_then(Value::as_str) {
                        self.update_status(
                            BackendState::Online,
                            self.status().pid,
                            Some("Local AI engine is running.".to_string()),
                            Some(version.to_string()),
                        );
                    }
                }
                Ok(value)
            }
            Ok(Err(message)) => Err(AppError::backend(message)),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                self.take_pending(&id);
                Err(AppError::backend(format!(
                    "The local AI engine did not respond to `{method}` within {} seconds.",
                    timeout.as_secs()
                )))
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                self.take_pending(&id);
                Err(AppError::backend(
                    "The local AI engine stopped before replying.",
                ))
            }
        }
    }

    pub fn ping(self: &Arc<Self>) -> AppResult<Value> {
        self.request("ping", json!({}), Duration::from_secs(20))
    }

    fn take_pending(&self, id: &str) {
        let mut pending = self
            .pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        pending.remove(id);
    }

    fn fail_all_pending(&self, message: &str) {
        let senders: Vec<_> = {
            let mut pending = self
                .pending
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            pending.drain().map(|(_, sender)| sender).collect()
        };
        for sender in senders {
            let _ = sender.send(Err(message.to_string()));
        }
    }

    fn handle_response(
        &self,
        id: &str,
        ok: bool,
        result: Value,
        error: Option<protocol::ProtocolError>,
    ) {
        let sender = {
            let mut pending = self
                .pending
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            pending.remove(id)
        };

        let Some(sender) = sender else {
            log::warn!("Received a response for unknown request id {id}");
            return;
        };

        if ok {
            let _ = sender.send(Ok(result));
            return;
        }

        let message = error
            .and_then(|error| {
                error
                    .message
                    .or_else(|| error.code.map(|code| format!("Engine error: {code}")))
            })
            .unwrap_or_else(|| "The AI engine reported an unspecified error.".to_string());
        let _ = sender.send(Err(message));
    }

    fn handle_event(&self, event: &str, job_id: Option<String>, data: Value) {
        log::info!("AI engine event {event} (job {job_id:?})");

        let hook = self
            .event_hook
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        if let Some(hook) = hook {
            hook(event, job_id.as_deref(), &data);
        }

        // Tauri event names may only contain alphanumerics, '-', '/', ':' and
        // '_', so the protocol's dotted names are forwarded with '/' instead.
        let forwarded = event.replace('.', "/");
        if let Err(error) = self
            .app
            .emit(&forwarded, json!({ "jobId": job_id, "data": data }))
        {
            log::warn!("Could not forward AI engine event {forwarded}: {error}");
        }
    }

    /// Called when the engine's stdout closes. Cleans up in-flight work and
    /// reports the failure instead of leaving the UI waiting forever.
    fn handle_exit(self: &Arc<Self>, reason: &str) {
        let running = {
            let mut guard = self
                .process
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.take()
        };

        let pending_empty = self
            .pending
            .lock()
            .map(|pending| pending.is_empty())
            .unwrap_or(true);

        if running.is_none() && pending_empty {
            return;
        }

        if let Some(mut running) = running {
            let _ = running.child.wait();
        }

        self.fail_all_pending("The local AI engine stopped before finishing the request.");
        self.update_status(
            BackendState::Crashed,
            None,
            Some(format!(
                "The local AI engine stopped unexpectedly. {reason}"
            )),
            None,
        );
        log::error!("Local AI engine exited: {reason}");
    }

    /// Graceful shutdown on application exit.
    pub fn shutdown(&self) {
        let running = {
            let mut guard = self
                .process
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.take()
        };

        if let Some(mut running) = running {
            let id = Uuid::new_v4().to_string();
            let frame = protocol::shutdown_frame(&id);

            // Register the request so its acknowledgement is not reported as
            // an unknown response while we wait for the process to exit.
            let (sender, receiver) = mpsc::channel();
            self.pending
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .insert(id.clone(), sender);

            let _ = writeln!(running.stdin, "{frame}");
            let _ = running.stdin.flush();
            let _ = receiver.recv_timeout(Duration::from_secs(2));
            self.take_pending(&id);

            for _ in 0..10 {
                if matches!(running.child.try_wait(), Ok(Some(_))) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }

            let _ = running.child.kill();
            let _ = running.child.wait();
            log::info!("Local AI engine stopped (pid {}).", running.pid);
        }

        self.update_status(
            BackendState::Offline,
            None,
            Some("The local AI engine is stopped.".to_string()),
            None,
        );
    }
}

fn spawn_stdout_reader(manager: Arc<BackendManager>, stdout: std::process::ChildStdout) {
    std::thread::Builder::new()
        .name("clipforge-engine-stdout".to_string())
        .spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines() {
                match line {
                    Ok(line) => {
                        if line.trim().is_empty() {
                            continue;
                        }
                        match protocol::parse_line(&line) {
                            Ok(IncomingMessage::Response {
                                id,
                                ok,
                                result,
                                error,
                            }) => manager.handle_response(&id, ok, result, error),
                            Ok(IncomingMessage::Event {
                                event,
                                job_id,
                                data,
                            }) => manager.handle_event(&event, job_id, data),
                            Err(error) => {
                                let preview: String = line.chars().take(300).collect();
                                log::error!(
                                    "AI engine protocol error: {error}. Offending line: {preview}"
                                );
                            }
                        }
                    }
                    Err(error) => {
                        manager.handle_exit(&format!("Reading engine output failed: {error}"));
                        return;
                    }
                }
            }

            manager.handle_exit("The engine closed its output stream.");
        })
        .expect("spawn AI engine stdout reader");
}

fn spawn_stderr_reader(stderr: std::process::ChildStderr) {
    std::thread::Builder::new()
        .name("clipforge-engine-stderr".to_string())
        .spawn(move || {
            let reader = BufReader::new(stderr);
            for line in reader.lines().map_while(Result::ok) {
                if !line.trim().is_empty() {
                    log::info!(target: "ai_engine", "{line}");
                }
            }
        })
        .expect("spawn AI engine stderr reader");
}

fn resolve_engine_command(app: &AppHandle) -> AppResult<EngineCommand> {
    #[cfg(debug_assertions)]
    {
        let _ = app;
        resolve_development_command()
    }

    #[cfg(not(debug_assertions))]
    {
        resolve_release_command(app)
    }
}

#[cfg(debug_assertions)]
fn resolve_development_command() -> AppResult<EngineCommand> {
    let engine_dir = match std::env::var_os("CLIPFORGE_AI_ENGINE_DIR") {
        Some(path) => PathBuf::from(path),
        None => {
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../services/ai-engine")
        }
    };

    let engine_dir = engine_dir
        .canonicalize()
        .map(|path| crate::filesystem::strip_verbatim_prefix(&path))
        .map_err(|_| {
            AppError::backend(format!(
                "The AI engine source folder was not found at {}. Set CLIPFORGE_AI_ENGINE_DIR.",
                engine_dir.display()
            ))
        })?;

    if !engine_dir.join("src").join("clipforge").is_dir() {
        return Err(AppError::backend(format!(
            "{} does not contain the clipforge package.",
            engine_dir.display()
        )));
    }

    let python = match std::env::var_os("CLIPFORGE_PYTHON") {
        Some(path) => {
            let path = PathBuf::from(path);
            if !path.exists() {
                return Err(AppError::backend(format!(
                    "CLIPFORGE_PYTHON points to a missing file: {}",
                    path.display()
                )));
            }
            path
        }
        None => {
            let venv = engine_dir.join(".venv").join("Scripts").join("python.exe");
            if venv.exists() {
                venv
            } else {
                PathBuf::from("python")
            }
        }
    };

    let python_path = engine_dir.join("src").to_string_lossy().into_owned();

    Ok(EngineCommand {
        program: python,
        args: vec!["-m".to_string(), "clipforge.main".to_string()],
        envs: vec![
            ("PYTHONPATH".to_string(), python_path),
            ("PYTHONUNBUFFERED".to_string(), "1".to_string()),
            ("PYTHONIOENCODING".to_string(), "utf-8".to_string()),
            ("PYTHONDONTWRITEBYTECODE".to_string(), "1".to_string()),
        ],
        cwd: Some(engine_dir),
    })
}

#[cfg(not(debug_assertions))]
fn resolve_release_command(app: &AppHandle) -> AppResult<EngineCommand> {
    let mut candidates = Vec::new();

    if let Some(path) = std::env::var_os("CLIPFORGE_ENGINE_EXE") {
        candidates.push(PathBuf::from(path));
    }

    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("clipforge-engine.exe"));
            candidates.push(dir.join("clipforge-engine-x86_64-pc-windows-msvc.exe"));
            candidates.push(dir.join("clipforge-engine").join("clipforge-engine.exe"));
        }
    }

    if let Ok(resource_dir) = tauri::Manager::path(app).resource_dir() {
        candidates.push(resource_dir.join("clipforge-engine.exe"));
        candidates.push(resource_dir.join("clipforge-engine-x86_64-pc-windows-msvc.exe"));
        // The one-folder PyInstaller bundle keeps its runtime next to the exe.
        candidates.push(
            resource_dir
                .join("clipforge-engine")
                .join("clipforge-engine.exe"),
        );
    }

    let program = candidates
        .into_iter()
        .find(|candidate| candidate.exists())
        .ok_or_else(|| {
            AppError::backend(
                "The packaged AI engine was not found. Reinstall ClipForge AI or repair the installation.",
            )
        })?;

    Ok(EngineCommand {
        program,
        args: Vec::new(),
        envs: vec![("PYTHONUNBUFFERED".to_string(), "1".to_string())],
        cwd: None,
    })
}
