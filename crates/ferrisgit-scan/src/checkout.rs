//! The files to analyse.

use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::Command;

use globset::GlobSet;

/// A larger file is generated or is data: no analyser reads it as text.
const MAX_TEXT_BYTES: u64 = 10 * 1024 * 1024;
/// How far a NUL is looked for, which tells a binary file. Git looks as far.
const BINARY_PROBE_BYTES: usize = 8000;

pub struct Checkout {
    files: Vec<SourceFile>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceFile {
    /// Relative to the checkout, with `/` on every system.
    pub path: String,
    on_disk: PathBuf,
}

impl Checkout {
    /// The files under `root`, except those `excluded` matches. In a clone, those Git tracks or would add, so that nothing
    /// built or installed there is read. A pipeline's job has no `.git`: every file is read then. A symbolic link is never
    /// followed: the repository's author chose where it leads.
    pub fn open(root: &Path, excluded: &GlobSet) -> io::Result<Self> {
        if !root.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::NotADirectory,
                format!("{} is not a folder", root.display()),
            ));
        }
        let mut relative = match root.join(".git").exists().then(|| git_files(root)) {
            Some(Some(files)) => files,
            _ => {
                let mut files = Vec::new();
                walk(root, &mut files)?;
                files
            }
        };
        relative.sort();
        relative.dedup();
        let mut files: Vec<SourceFile> = relative
            .into_iter()
            .filter(|path| !excluded.is_match(path))
            .map(|path| SourceFile {
                path: slashed(&path),
                on_disk: root.join(path),
            })
            // Git lists files that were just deleted, submodules and links.
            .filter(|file| {
                std::fs::symlink_metadata(&file.on_disk).is_ok_and(|found| found.is_file())
            })
            .collect();
        files.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(Self { files })
    }

    /// In the order of their paths, so that two scans of the same code say the same.
    pub fn files(&self) -> &[SourceFile] {
        &self.files
    }
}

impl SourceFile {
    /// Its text, or `None` when it is binary or too large. Bytes that aren't UTF-8 are replaced: the rest of the file is
    /// still worth reading.
    pub fn text(&self) -> io::Result<Option<String>> {
        let failed =
            |error: io::Error| io::Error::new(error.kind(), format!("{}: {error}", self.path));
        let content = std::fs::File::open(&self.on_disk)
            .and_then(|file| {
                // Room for all of it at once: many small reads are slow on a network disk.
                let size = file.metadata()?.len().min(MAX_TEXT_BYTES) + 1;
                let mut content = Vec::with_capacity(size as usize);
                file.take(MAX_TEXT_BYTES + 1).read_to_end(&mut content)?;
                Ok(content)
            })
            .map_err(failed)?;
        let probe = &content[..content.len().min(BINARY_PROBE_BYTES)];
        if content.len() as u64 > MAX_TEXT_BYTES || probe.contains(&0) {
            return Ok(None);
        }
        Ok(Some(match String::from_utf8(content) {
            Ok(text) => text,
            Err(error) => String::from_utf8_lossy(error.as_bytes()).into_owned(),
        }))
    }
}

/// `None` when Git isn't there or refuses, for instance a folder that belongs to someone else.
fn git_files(root: &Path) -> Option<Vec<PathBuf>> {
    let output = Command::new("git")
        // Its value is a command to run.
        .args(["-c", "core.fsmonitor=false", "ls-files", "-z"])
        .args(["--cached", "--others", "--exclude-standard"])
        .current_dir(root)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .output()
        .ok()?;
    output.status.success().then(|| {
        let names = output.stdout.split(|byte| *byte == 0);
        names.filter(|name| !name.is_empty()).map(path_of).collect()
    })
}

#[cfg(unix)]
fn path_of(name: &[u8]) -> PathBuf {
    use std::os::unix::ffi::OsStrExt;
    std::ffi::OsStr::from_bytes(name).into()
}

#[cfg(not(unix))]
fn path_of(name: &[u8]) -> PathBuf {
    String::from_utf8_lossy(name).into_owned().into()
}

fn walk(root: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    let mut folders = vec![PathBuf::new()];
    while let Some(folder) = folders.pop() {
        let failed = |error: io::Error| {
            io::Error::new(
                error.kind(),
                format!("{}: {error}", root.join(&folder).display()),
            )
        };
        for entry in std::fs::read_dir(root.join(&folder)).map_err(failed)? {
            let entry = entry?;
            let path = folder.join(entry.file_name());
            let kind = entry.file_type()?;
            if kind.is_dir() && entry.file_name() != ".git" {
                folders.push(path);
            } else if kind.is_file() {
                files.push(path);
            }
        }
    }
    Ok(())
}

fn slashed(path: &Path) -> String {
    let parts: Vec<_> = path.iter().map(|part| part.to_string_lossy()).collect();
    parts.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;
    use globset::{Glob, GlobSetBuilder};

    fn folder(files: &[(&str, &[u8])]) -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        for (path, content) in files {
            let path = root.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, content).unwrap();
        }
        root
    }

    fn paths(checkout: &Checkout) -> Vec<&str> {
        checkout.files().iter().map(|f| f.path.as_str()).collect()
    }

    fn git(root: &Path, args: &[&str]) {
        let status = Command::new("git").args(args).current_dir(root).status();
        assert!(status.unwrap().success());
    }

    #[test]
    fn without_git_every_file_is_listed_in_order_except_the_excluded_ones() {
        let root = folder(&[
            ("src/main.rs", b""),
            ("a.txt", b""),
            (".env", b""),
            ("vendor/lib/x.js", b""),
        ]);
        std::fs::write(root.path().join(".gitignore"), ".env\n").unwrap();
        let mut excluded = GlobSetBuilder::new();
        excluded.add(Glob::new("vendor/**").unwrap());
        let checkout = Checkout::open(root.path(), &excluded.build().unwrap()).unwrap();
        // `.env` too: in a job, a file that is there was committed, whatever .gitignore says.
        assert_eq!(
            paths(&checkout),
            [".env", ".gitignore", "a.txt", "src/main.rs"]
        );
    }

    #[test]
    fn in_a_clone_the_ignored_files_are_left_out_unless_they_are_committed() {
        let root = folder(&[
            (".gitignore", b"target/\n*.key\n"),
            ("target/out.txt", b""),
            ("committed.key", b""),
            ("ignored.key", b""),
            ("new.txt", b""),
            ("deleted.txt", b""),
        ]);
        git(root.path(), &["init", "-q"]);
        git(root.path(), &["add", "-f", "committed.key", "deleted.txt"]);
        std::fs::remove_file(root.path().join("deleted.txt")).unwrap();
        let checkout = Checkout::open(root.path(), &GlobSet::empty()).unwrap();
        assert_eq!(paths(&checkout), [".gitignore", "committed.key", "new.txt"]);
    }

    #[test]
    fn a_binary_or_oversized_file_has_no_text_and_odd_bytes_are_replaced() {
        let large = vec![b'a'; MAX_TEXT_BYTES as usize + 1];
        let root = folder(&[
            ("binary", b"PNG\0\0"),
            ("large", &large),
            ("latin1", b"caf\xe9"),
        ]);
        let checkout = Checkout::open(root.path(), &GlobSet::empty()).unwrap();
        let texts: Vec<_> = checkout.files().iter().map(|f| f.text().unwrap()).collect();
        assert_eq!(texts, [None, None, Some("caf\u{fffd}".to_string())]);
    }

    #[cfg(unix)]
    #[test]
    fn a_symbolic_link_is_never_followed() {
        let outside = folder(&[("secret", b"x")]);
        let root = folder(&[("a.txt", b"")]);
        std::os::unix::fs::symlink(outside.path(), root.path().join("folder")).unwrap();
        std::os::unix::fs::symlink(outside.path().join("secret"), root.path().join("file"))
            .unwrap();
        let checkout = Checkout::open(root.path(), &GlobSet::empty()).unwrap();
        assert_eq!(paths(&checkout), ["a.txt"]);
        git(root.path(), &["init", "-q"]);
        git(root.path(), &["add", "."]);
        let checkout = Checkout::open(root.path(), &GlobSet::empty()).unwrap();
        assert_eq!(paths(&checkout), ["a.txt"]);
    }

    #[test]
    fn a_folder_that_is_not_there_is_an_error() {
        let error = Checkout::open(Path::new("no/such/folder"), &GlobSet::empty());
        assert!(error.is_err());
    }
}
