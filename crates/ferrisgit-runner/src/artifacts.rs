//! The files a job keeps: found in its folder after the script, put in a `.tar.gz`, and sent to the server.
//!
//! Paths read like the shell's (the Kubernetes engine uses `sh`, so both engines agree): `/`-separated segments where `*`
//! stands for any run of characters and `?` for one, and neither matches a name that starts with `.` unless the segment
//! does. A path that names a folder takes all it holds. A symbolic link is kept as a link, never followed, so a job can't
//! make the runner read a file of its machine.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The entries of `workdir` the patterns match, relative to it, without those already inside another.
pub fn collect(workdir: &Path, patterns: &[String]) -> Vec<PathBuf> {
    let mut found = BTreeSet::new();
    for pattern in patterns {
        let folders_only = pattern.ends_with('/');
        let segments: Vec<&str> = pattern
            .trim_end_matches('/')
            .split('/')
            .filter(|segment| !segment.is_empty())
            .collect();
        if segments.is_empty() {
            continue;
        }
        let mut current = vec![PathBuf::new()];
        for (index, segment) in segments.iter().enumerate() {
            let last = index == segments.len() - 1;
            let mut next = Vec::new();
            for base in &current {
                for name in matching_names(&workdir.join(base), segment) {
                    let relative = base.join(&name);
                    let Ok(metadata) = fs::symlink_metadata(workdir.join(&relative)) else {
                        continue;
                    };
                    // Only real folders are walked through: a link to a folder could lead out of the job's.
                    if (!last || folders_only) && !metadata.is_dir() {
                        continue;
                    }
                    next.push(relative);
                }
            }
            current = next;
        }
        found.extend(current);
    }
    let mut kept: Vec<PathBuf> = Vec::new();
    for path in found {
        if !kept.iter().any(|ancestor| path.starts_with(ancestor)) {
            kept.push(path);
        }
    }
    kept
}

fn matching_names(folder: &Path, segment: &str) -> Vec<String> {
    // On Windows, `C:` or a `\\` in a segment would lead out of the job's folder.
    if cfg!(windows) && segment.contains(['\\', ':']) {
        return Vec::new();
    }
    if !segment.contains(['*', '?']) {
        return vec![segment.to_string()];
    }
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| {
            (!name.starts_with('.') || segment.starts_with('.')) && glob_matches(segment, name)
        })
        .collect();
    names.sort();
    names
}

/// `*` for any run of characters, `?` for one; the rest as is.
fn glob_matches(pattern: &str, name: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let name: Vec<char> = name.chars().collect();
    let (mut p, mut n) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p] == name[n]) {
            p += 1;
            n += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some((p, n));
            p += 1;
        } else if let Some((star_p, star_n)) = star {
            p = star_p + 1;
            n = star_n + 1;
            star = Some((star_p, star_n + 1));
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

/// Writes the `.tar.gz` of `paths`, relative to `workdir`, to `archive`. Links stay links.
pub fn write_archive(workdir: &Path, paths: &[PathBuf], archive: &Path) -> io::Result<u64> {
    let file = fs::File::create(archive)?;
    let encoder = flate2::write::GzEncoder::new(file, flate2::Compression::default());
    let mut builder = tar::Builder::new(encoder);
    builder.follow_symlinks(false);
    for path in paths {
        let absolute = workdir.join(path);
        if fs::symlink_metadata(&absolute)?.is_dir() {
            builder.append_dir_all(path, &absolute)?;
        } else {
            builder.append_path_with_name(&absolute, path)?;
        }
    }
    builder.into_inner()?.finish()?.sync_all()?;
    Ok(fs::metadata(archive)?.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        for file in [
            "dist/app.js",
            "dist/css/site.css",
            "dist/.hidden",
            "reports/unit.xml",
            "reports/e2e.xml",
            "reports/notes.txt",
            ".coverage",
            "build.log",
            "src/main.rs",
        ] {
            let path = root.path().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, file).unwrap();
        }
        root
    }

    fn names(paths: Vec<PathBuf>) -> Vec<String> {
        paths
            .into_iter()
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .collect()
    }

    #[test]
    fn a_pattern_matches_segment_by_segment_like_the_shell() {
        let root = tree();
        let found = |patterns: &[&str]| {
            names(collect(
                root.path(),
                &patterns.iter().map(|p| p.to_string()).collect::<Vec<_>>(),
            ))
        };

        assert_eq!(found(&["dist/"]), ["dist"]);
        assert_eq!(
            found(&["reports/*.xml"]),
            ["reports/e2e.xml", "reports/unit.xml"]
        );
        assert_eq!(found(&["reports/???.xml"]), ["reports/e2e.xml"]);
        assert_eq!(found(&["reports/????.xml"]), ["reports/unit.xml"]);
        assert_eq!(found(&["reports/e?e.xml"]), ["reports/e2e.xml"]);
        // `*` leaves hidden names alone, as the shell does, unless the segment starts with a dot.
        assert_eq!(found(&["*.log", "*"]).len(), 4);
        assert!(!found(&["*"]).contains(&".coverage".to_string()));
        assert_eq!(found(&[".cov*"]), [".coverage"]);
        // A file isn't a folder, and what is inside a kept folder isn't listed again.
        assert_eq!(found(&["build.log/"]), Vec::<String>::new());
        assert_eq!(found(&["dist/", "dist/app.js", "*/css"]), ["dist"]);
        assert_eq!(found(&["missing", "nothing/*"]), Vec::<String>::new());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_kept_as_a_link_and_never_walked_through() {
        let root = tree();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("secret"), "runner token").unwrap();
        std::os::unix::fs::symlink(outside.path(), root.path().join("escape")).unwrap();
        std::os::unix::fs::symlink(
            outside.path().join("secret"),
            root.path().join("dist/secret"),
        )
        .unwrap();

        let patterns = vec![
            "escape/*".to_string(),
            "escape/".to_string(),
            "dist/".to_string(),
        ];
        let paths = collect(root.path(), &patterns);
        assert_eq!(names(paths.clone()), ["dist"]);

        let archive = outside.path().join("a.tar.gz");
        write_archive(root.path(), &paths, &archive).unwrap();
        let mut entries = tar::Archive::new(flate2::read::GzDecoder::new(
            fs::File::open(&archive).unwrap(),
        ));
        for entry in entries.entries().unwrap() {
            let mut entry = entry.unwrap();
            let mut content = String::new();
            if entry.header().entry_type().is_file() {
                io::Read::read_to_string(&mut entry, &mut content).unwrap();
            }
            assert!(!content.contains("runner token"), "{:?}", entry.path());
        }
    }

    #[test]
    fn the_archive_holds_the_files_under_their_paths() {
        let root = tree();
        let paths = collect(
            root.path(),
            &["dist/".to_string(), "reports/*.xml".to_string()],
        );
        let out = tempfile::tempdir().unwrap();
        let archive = out.path().join("artifacts.tar.gz");

        let size = write_archive(root.path(), &paths, &archive).unwrap();
        assert!(size > 0);
        let mut listed: Vec<String> = tar::Archive::new(flate2::read::GzDecoder::new(
            fs::File::open(&archive).unwrap(),
        ))
        .entries()
        .unwrap()
        .map(|entry| {
            entry
                .unwrap()
                .path()
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/")
        })
        .filter(|path| !path.ends_with('/'))
        .collect();
        listed.sort();
        assert_eq!(
            listed,
            [
                "dist/.hidden",
                "dist/app.js",
                "dist/css",
                "dist/css/site.css",
                "reports/e2e.xml",
                "reports/unit.xml"
            ]
        );
    }
}
