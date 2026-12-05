use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Manager};

use crate::error::{AppError, AppResult};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Resolved locations of the bundled media tools. FFmpeg is always invoked with
/// an argument vector — never through a shell string.
#[derive(Debug, Clone)]
pub struct ToolPaths {
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
}

impl ToolPaths {
    pub fn resolve(app: &AppHandle) -> AppResult<Self> {
        Self::find(candidate_dirs(Some(app)))
    }

    /// Discovery without a Tauri handle, used by tests and the dev scripts.
    #[allow(dead_code)]
    pub fn discover() -> AppResult<Self> {
        Self::find(candidate_dirs(None))
    }

    fn find(directories: Vec<PathBuf>) -> AppResult<Self> {
        for directory in directories {
            if let Some(tools) = from_directory(&directory) {
                return Ok(tools);
            }
        }

        Err(AppError::not_found(
            "FFmpeg was not found. Run `npm run setup:ffmpeg` (development) or reinstall ClipForge AI. You can also set CLIPFORGE_FFMPEG_DIR to the folder containing ffmpeg.exe.",
        ))
    }
}

fn from_directory(directory: &Path) -> Option<ToolPaths> {
    for candidate in [directory.to_path_buf(), directory.join("bin")] {
        let ffmpeg = candidate.join("ffmpeg.exe");
        let ffprobe = candidate.join("ffprobe.exe");
        if ffmpeg.is_file() && ffprobe.is_file() {
            return Some(ToolPaths { ffmpeg, ffprobe });
        }
    }
    None
}

fn candidate_dirs(app: Option<&AppHandle>) -> Vec<PathBuf> {
    let mut directories = Vec::new();

    if let Some(raw) = std::env::var_os("CLIPFORGE_FFMPEG_DIR") {
        directories.push(PathBuf::from(raw));
    }

    #[cfg(debug_assertions)]
    {
        directories.push(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../services/media-tools/ffmpeg"),
        );
    }

    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            directories.push(parent.to_path_buf());
            directories.push(parent.join("ffmpeg"));
        }
    }

    if let Some(app) = app {
        if let Ok(resource_dir) = app.path().resource_dir() {
            directories.push(resource_dir.join("ffmpeg"));
            directories.push(resource_dir);
        }
    }

    directories
}

#[derive(Debug)]
pub struct ToolOutput {
    pub success: bool,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl ToolOutput {
    pub fn stdout_text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).trim().to_string()
    }

    pub fn stderr_text(&self) -> String {
        String::from_utf8_lossy(&self.stderr).trim().to_string()
    }
}

/// Run a media tool with a hard timeout. stdout/stderr are drained on separate
/// threads so a large ffprobe report can never deadlock on a full pipe.
pub fn run_captured(program: &Path, args: &[OsString], timeout: Duration) -> AppResult<ToolOutput> {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);

    let mut child = command.spawn().map_err(|error| {
        AppError::not_found(format!(
            "Could not start {}: {error}. Reinstall ClipForge AI or run `npm run setup:ffmpeg`.",
            program.display()
        ))
    })?;

    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| AppError::internal("The media tool did not expose stdout."))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| AppError::internal("The media tool did not expose stderr."))?;

    let stdout_reader = spawn_reader(stdout);
    let stderr_reader = spawn_reader(stderr);

    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                return Ok(ToolOutput {
                    success: status.success(),
                    stdout: join_reader(stdout_reader),
                    stderr: join_reader(stderr_reader),
                });
            }
            Ok(None) => {
                if started.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    let output = ToolOutput {
                        success: false,
                        stdout: join_reader(stdout_reader),
                        stderr: join_reader(stderr_reader),
                    };
                    return Err(AppError::internal(format!(
                        "{} did not finish within {} seconds. The file may be damaged or unreachable.{}",
                        tool_name(program),
                        timeout.as_secs(),
                        detail_suffix(&output.stderr_text())
                    )));
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(error) => {
                let _ = child.kill();
                return Err(AppError::internal(format!(
                    "Could not check the media tool process: {error}"
                )));
            }
        }
    }
}

fn spawn_reader<R: Read + Send + 'static>(mut reader: R) -> JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut buffer = Vec::new();
        let _ = reader.read_to_end(&mut buffer);
        buffer
    })
}

fn join_reader(handle: JoinHandle<Vec<u8>>) -> Vec<u8> {
    handle.join().unwrap_or_default()
}

fn tool_name(program: &Path) -> String {
    program
        .file_stem()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "The media tool".to_string())
}

fn detail_suffix(detail: &str) -> String {
    if detail.is_empty() {
        String::new()
    } else {
        let preview: String = detail.chars().take(400).collect();
        format!(" Details: {preview}")
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaCapabilities {
    pub available: bool,
    pub ffmpeg_path: Option<String>,
    pub ffprobe_path: Option<String>,
    pub ffmpeg_version: Option<String>,
    pub ffprobe_version: Option<String>,
    pub h264_mf: bool,
    pub error: Option<String>,
}

/// Report what the installed media tools can actually do. The UI shows this
/// verbatim rather than assuming a codec or export path exists.
pub fn capabilities(app: &AppHandle) -> MediaCapabilities {
    let tools = match ToolPaths::resolve(app) {
        Ok(tools) => tools,
        Err(error) => {
            return MediaCapabilities {
                available: false,
                ffmpeg_path: None,
                ffprobe_path: None,
                ffmpeg_version: None,
                ffprobe_version: None,
                h264_mf: false,
                error: Some(error.to_string()),
            }
        }
    };

    let version_args = vec![OsString::from("-hide_banner"), OsString::from("-version")];
    let timeout = Duration::from_secs(15);
    let ffmpeg_version = run_captured(&tools.ffmpeg, &version_args, timeout)
        .ok()
        .filter(|output| output.success)
        .map(|output| first_line(&output.stdout_text()));
    let ffprobe_version = run_captured(&tools.ffprobe, &version_args, timeout)
        .ok()
        .filter(|output| output.success)
        .map(|output| first_line(&output.stdout_text()));

    let encoders = run_captured(
        &tools.ffmpeg,
        &[OsString::from("-hide_banner"), OsString::from("-encoders")],
        timeout,
    );
    let h264_mf = encoders
        .as_ref()
        .map(|output| output.success && output.stdout_text().contains("h264_mf"))
        .unwrap_or(false);

    let available = ffmpeg_version.is_some() && ffprobe_version.is_some();
    let error = if available {
        None
    } else {
        Some("FFmpeg or FFprobe did not report a version. Repair the media tools.".to_string())
    };

    MediaCapabilities {
        available,
        ffmpeg_path: Some(tools.ffmpeg.display().to_string()),
        ffprobe_path: Some(tools.ffprobe.display().to_string()),
        ffmpeg_version,
        ffprobe_version,
        h264_mf,
        error,
    }
}

fn first_line(text: &str) -> String {
    text.lines().next().unwrap_or_default().trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_a_tool_directory_and_its_bin_child() {
        let temp = tempfile::tempdir().expect("tempdir");
        let bin = temp.path().join("bin");
        std::fs::create_dir_all(&bin).expect("bin");
        std::fs::write(bin.join("ffmpeg.exe"), b"stub").expect("ffmpeg");
        std::fs::write(bin.join("ffprobe.exe"), b"stub").expect("ffprobe");

        let direct = from_directory(temp.path()).expect("bin child");
        assert_eq!(direct.ffmpeg, bin.join("ffmpeg.exe"));

        let nested = from_directory(&bin).expect("direct");
        assert_eq!(nested.ffprobe, bin.join("ffprobe.exe"));
    }

    #[test]
    fn reports_missing_tools_instead_of_guessing() {
        let temp = tempfile::tempdir().expect("tempdir");
        assert!(from_directory(temp.path()).is_none());
    }

    #[test]
    fn installed_tools_report_real_capabilities() {
        let Ok(tools) = ToolPaths::discover() else {
            eprintln!("skipping: FFmpeg is not installed");
            return;
        };

        let output = run_captured(
            &tools.ffprobe,
            &[OsString::from("-hide_banner"), OsString::from("-version")],
            Duration::from_secs(15),
        )
        .expect("ffprobe version");

        assert!(output.success);
        assert!(output.stdout_text().to_lowercase().contains("ffprobe"));
    }
}
