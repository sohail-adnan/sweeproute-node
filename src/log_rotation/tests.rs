//! Tests for the rolling log writer. Each test uses its own
//! temporary directory and removes it on drop, pass or fail.

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use super::{build_log_writer, LogRotationConfig, LogRotationError};

static SEQ: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "sweeproute-log-rotation-{tag}-{}-{seq}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn appender_writes_a_log_file_into_the_temp_directory() {
    let tmp = TempDir::new("writes");
    let config =
        LogRotationConfig::new(tmp.0.clone(), "sweeproute-test").expect("config must validate");
    let (mut writer, guard) = build_log_writer(&config).expect("appender must build");
    writer
        .write_all(b"log-rotation probe line\n")
        .expect("write through the non-blocking writer");
    // Dropping the writer and then the guard flushes the worker:
    // after both drops the line must be on disk, not just buffered.
    drop(writer);
    drop(guard);

    let entries: Vec<PathBuf> = fs::read_dir(&tmp.0)
        .expect("read log directory")
        .map(|entry| entry.expect("dir entry").path())
        .collect();
    assert_eq!(entries.len(), 1, "exactly one log file: {entries:?}");
    let name = entries[0]
        .file_name()
        .expect("log file name")
        .to_string_lossy()
        .into_owned();
    assert!(
        name.starts_with("sweeproute-test."),
        "daily file carries the prefix: {name}"
    );
    assert!(name.ends_with(".log"), "daily file ends in .log: {name}");
    let contents = fs::read_to_string(&entries[0]).expect("read log file");
    assert!(
        contents.contains("log-rotation probe line"),
        "written line must be flushed to the log file: {contents:?}"
    );
}

#[test]
fn invalid_directory_is_refused() {
    let tmp = TempDir::new("invalid");
    // A regular file used as the log directory: the appender cannot
    // create its log file there, so construction must fail closed.
    let blocker = tmp.0.join("not-a-directory");
    fs::write(&blocker, b"regular file").expect("write blocker file");
    let config = LogRotationConfig::new(blocker, "sweeproute-test").expect("config must validate");
    match build_log_writer(&config) {
        Err(LogRotationError::AppenderBuild(_)) => {}
        Err(other) => panic!("wrong error for a file-as-directory: {other}"),
        Ok(_) => panic!("a regular file as log directory must be refused"),
    }

    // A path underneath a regular file is refused the same way.
    let nested = tmp.0.join("not-a-directory").join("sub");
    let config = LogRotationConfig::new(nested, "sweeproute-test").expect("config must validate");
    assert!(
        matches!(
            build_log_writer(&config),
            Err(LogRotationError::AppenderBuild(_))
        ),
        "a directory under a regular file must be refused"
    );
}

#[test]
fn invalid_prefix_is_refused_before_any_file_is_touched() {
    let tmp = TempDir::new("prefix");
    for prefix in ["", "../escape", "a/b", ".."] {
        match LogRotationConfig::new(tmp.0.clone(), prefix) {
            Err(LogRotationError::InvalidPrefix(_)) => {}
            other => panic!("prefix {prefix:?} must be refused, got {other:?}"),
        }
    }
}
