//! Where `.include` / `.incbin` read files from. The browser build uses [`MemoryFs`].

use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub trait FileProvider {
    /// Reads `path`, which was named in a file called `from` (None for the main input).
    /// Returns the resolved name (used in diagnostics) and the contents.
    fn read(&self, path: &str, from: Option<&str>) -> Result<(String, Vec<u8>), String>;
}

/// Reads from the real filesystem, relative to the including file's directory first,
/// then relative to the current directory and each include path.
#[derive(Default, Clone)]
pub struct StdFs {
    pub include_paths: Vec<PathBuf>,
}

impl FileProvider for StdFs {
    fn read(&self, path: &str, from: Option<&str>) -> Result<(String, Vec<u8>), String> {
        let mut candidates = Vec::new();
        if let Some(dir) = from.and_then(|f| Path::new(f).parent()) {
            candidates.push(dir.join(path));
        }
        candidates.push(PathBuf::from(path));
        for inc in &self.include_paths {
            candidates.push(inc.join(path));
        }
        for c in &candidates {
            if let Ok(data) = std::fs::read(c) {
                return Ok((c.to_string_lossy().into_owned(), data));
            }
        }
        Err(format!("cannot open file '{}'", path))
    }
}

/// An in-memory set of files, keyed by name. Names are matched exactly, then relative to
/// the including file's directory (using `/` separators).
#[derive(Default, Clone)]
pub struct MemoryFs {
    pub files: HashMap<String, Vec<u8>>,
}

impl MemoryFs {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, name: impl Into<String>, data: impl Into<Vec<u8>>) {
        self.files.insert(name.into(), data.into());
    }
}

impl FileProvider for MemoryFs {
    fn read(&self, path: &str, from: Option<&str>) -> Result<(String, Vec<u8>), String> {
        if let Some(dir) = from.and_then(|f| f.rfind('/').map(|i| &f[..i])) {
            let joined = format!("{}/{}", dir, path);
            if let Some(d) = self.files.get(&joined) {
                return Ok((joined, d.clone()));
            }
        }
        let trimmed = path.trim_start_matches("./");
        self.files
            .get(trimmed)
            .map(|d| (trimmed.to_string(), d.clone()))
            .ok_or_else(|| format!("cannot open file '{}'", path))
    }
}

/// Refuses every file access.
pub struct NoFs;

impl FileProvider for NoFs {
    fn read(&self, path: &str, _: Option<&str>) -> Result<(String, Vec<u8>), String> {
        Err(format!("cannot open file '{}': file access is disabled", path))
    }
}
