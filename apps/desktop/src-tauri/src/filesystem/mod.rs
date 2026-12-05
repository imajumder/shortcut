use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::error::{AppError, AppResult};

const RESERVED_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

const MAX_FOLDER_NAME: usize = 80;

/// Windows canonicalisation returns `\\?\C:\...`. Strip that prefix for paths
/// shown to users or handed to child processes that expect the normal form.
pub fn strip_verbatim_prefix(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    match raw.strip_prefix(r"\\?\") {
        Some(stripped) => PathBuf::from(stripped),
        None => path.to_path_buf(),
    }
}

/// Check that `candidate` really lives inside `base`, following symlinks when
/// the file exists. Used before deleting generated files.
pub fn is_path_within(base: &Path, candidate: &Path) -> bool {
    let base = base.canonicalize().unwrap_or_else(|_| base.to_path_buf());
    let candidate = candidate
        .canonicalize()
        .unwrap_or_else(|_| candidate.to_path_buf());
    candidate.starts_with(base)
}

/// Turn a user-supplied project name into a safe Windows folder name.
/// This never allows separators, traversal or reserved device names.
pub fn sanitize_folder_name(raw: &str) -> String {
    let mut cleaned = String::with_capacity(raw.len());

    for character in raw.trim().chars() {
        let invalid = matches!(
            character,
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'
        ) || character.is_control();
        cleaned.push(if invalid { '-' } else { character });
    }

    let mut cleaned: String = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    cleaned = cleaned
        .trim_matches(|c: char| c == '.' || c == ' ' || c == '-')
        .to_string();

    if cleaned.chars().count() > MAX_FOLDER_NAME {
        cleaned = cleaned.chars().take(MAX_FOLDER_NAME).collect();
        cleaned = cleaned.trim_end_matches(['.', ' ', '-']).to_string();
    }

    if cleaned.is_empty() {
        cleaned = "Untitled Project".to_string();
    }

    let stem = cleaned
        .split('.')
        .next()
        .unwrap_or(&cleaned)
        .trim()
        .to_ascii_uppercase();
    if RESERVED_NAMES.contains(&stem.as_str()) {
        cleaned = format!("{cleaned} Project");
    }

    cleaned
}

/// Create a unique directory inside `parent`, appending " (2)", " (3)"… on
/// collision. Uses `create_dir` so a concurrent process cannot win the race.
pub fn create_unique_directory(parent: &Path, desired_name: &str) -> AppResult<PathBuf> {
    let base = sanitize_folder_name(desired_name);

    for attempt in 1..=1000u32 {
        let folder = if attempt == 1 {
            base.clone()
        } else {
            format!("{base} ({attempt})")
        };
        let candidate = parent.join(folder);

        match fs::create_dir(&candidate) {
            Ok(()) => return Ok(candidate),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => {
                return Err(AppError::internal(format!(
                    "Could not create project folder in {}: {error}",
                    parent.display()
                )))
            }
        }
    }

    Err(AppError::conflict(format!(
        "Could not find a free project folder name for \"{desired_name}\"."
    )))
}

/// Write a file atomically: write + fsync a temporary sibling, then swap it in.
/// On Windows `rename` does not replace an existing file, so the previous file
/// is briefly moved aside and restored if the swap fails.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> AppResult<()> {
    let parent = path
        .parent()
        .ok_or_else(|| AppError::internal("Cannot write a file without a parent directory."))?;
    fs::create_dir_all(parent)?;

    let unique = uuid::Uuid::new_v4();
    let temp_path = parent.join(format!(".clipforge-{unique}.tmp"));
    let backup_path = parent.join(format!(".clipforge-{unique}.bak"));

    {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }

    let had_existing = path.exists();
    if had_existing {
        fs::rename(path, &backup_path)?;
    }

    match fs::rename(&temp_path, path) {
        Ok(()) => {
            if had_existing {
                let _ = fs::remove_file(&backup_path);
            }
            Ok(())
        }
        Err(error) => {
            let _ = fs::remove_file(&temp_path);
            if had_existing {
                let _ = fs::rename(&backup_path, path);
            }
            Err(AppError::Io(error))
        }
    }
}

/// Create the documented project tree. Callers own the project directory.
pub fn create_project_tree(project_dir: &Path) -> AppResult<()> {
    let directories = [
        "media",
        "analysis/transcripts",
        "analysis/scenes",
        "analysis/highlights",
        "analysis/metadata",
        "clips/thumbnails",
        "clips/previews",
        "exports",
        "backups",
    ];

    for relative in directories {
        fs::create_dir_all(project_dir.join(relative)).map_err(|error| {
            AppError::internal(format!(
                "Could not create project subfolder {relative}: {error}"
            ))
        })?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_traversal_and_invalid_characters() {
        assert_eq!(sanitize_folder_name("../../etc/passwd"), "etc-passwd");
        assert_eq!(sanitize_folder_name("a<b>c:d\"e|f?g*h"), "a-b-c-d-e-f-g-h");
        assert_eq!(sanitize_folder_name("  My   Project  "), "My Project");
        assert_eq!(sanitize_folder_name("name."), "name");
    }

    #[test]
    fn rejects_reserved_windows_names() {
        assert_eq!(sanitize_folder_name("CON"), "CON Project");
        assert_eq!(sanitize_folder_name("com1"), "com1 Project");
        assert_eq!(sanitize_folder_name("LPT9.txt"), "LPT9.txt Project");
    }

    #[test]
    fn falls_back_for_empty_names() {
        assert_eq!(sanitize_folder_name("   "), "Untitled Project");
        assert_eq!(sanitize_folder_name("..."), "Untitled Project");
    }

    #[test]
    fn truncates_long_names() {
        let name = "a".repeat(200);
        assert_eq!(sanitize_folder_name(&name).chars().count(), MAX_FOLDER_NAME);
    }

    #[test]
    fn strips_windows_verbatim_prefix() {
        assert_eq!(
            strip_verbatim_prefix(Path::new(r"\\?\C:\Users\Test\Project")),
            PathBuf::from(r"C:\Users\Test\Project")
        );
        assert_eq!(
            strip_verbatim_prefix(Path::new(r"C:\Users\Test\Project")),
            PathBuf::from(r"C:\Users\Test\Project")
        );
    }

    #[test]
    fn containment_check_rejects_escapes() {
        let temp = tempfile::tempdir().expect("tempdir");
        let base = temp.path().join("project");
        fs::create_dir_all(&base).expect("base");
        let inside = base.join("thumb.jpg");
        fs::write(&inside, b"x").expect("inside");
        let outside = temp.path().join("outside.jpg");
        fs::write(&outside, b"x").expect("outside");

        assert!(is_path_within(&base, &inside));
        assert!(!is_path_within(&base, &outside));
    }

    #[test]
    fn creates_unique_directories() {
        let temp = tempfile::tempdir().expect("tempdir");
        let first = create_unique_directory(temp.path(), "Episode").expect("first");
        let second = create_unique_directory(temp.path(), "Episode").expect("second");
        assert_eq!(first.file_name().unwrap(), "Episode");
        assert_eq!(second.file_name().unwrap(), "Episode (2)");
    }

    #[test]
    fn atomic_write_creates_and_replaces() {
        let temp = tempfile::tempdir().expect("tempdir");
        let path = temp.path().join("project.json");

        atomic_write(&path, b"one").expect("create");
        assert_eq!(fs::read(&path).unwrap(), b"one");

        atomic_write(&path, b"two").expect("replace");
        assert_eq!(fs::read(&path).unwrap(), b"two");

        let leftovers: Vec<_> = fs::read_dir(temp.path())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".clipforge-")
            })
            .collect();
        assert!(leftovers.is_empty());
    }
}
