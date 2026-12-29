use super::*;

fn files(paths: &[&str]) -> Vec<String> {
    paths.iter().map(|path| path.to_string()).collect()
}

fn contents(entries: &[(&str, &str)]) -> BTreeMap<String, String> {
    entries
        .iter()
        .map(|(path, text)| (path.to_string(), text.to_string()))
        .collect()
}

/// This repository's own layout: a Rust workspace with offline queries, two Angular apps, an image and a chart.
#[test]
fn reads_a_rust_workspace_with_two_angular_apps_an_image_and_a_chart() {
    let paths = files(&[
        "Cargo.toml",
        "rust-toolchain.toml",
        ".sqlx/",
        "crates/api/Cargo.toml",
        "Dockerfile",
        "helm/ferrisgit/Chart.yaml",
        "frontend/package.json",
        "frontend/package-lock.json",
        "frontend/angular.json",
        "website/package.json",
        "website/package-lock.json",
    ]);
    let read = contents(&[
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"crates/*\"]\n\n[workspace.package]\nrust-version = \"1.98\"\n\n[workspace.dependencies]\nsqlx = { version = \"0.9\", features = [\"runtime-tokio\", \"postgres\"] }\n",
        ),
        (
            "rust-toolchain.toml",
            "[toolchain]\nchannel = \"1.98.1\"\ncomponents = [\"clippy\"]\n",
        ),
        ("crates/api/Cargo.toml", "[package]\nname = \"api\"\n"),
        (
            "frontend/package.json",
            r#"{"scripts":{"build":"ng build","test":"ng test"},"engines":{"node":"^26.10.0"},"dependencies":{"@angular/core":"^22"},"devDependencies":{"vitest":"^5"}}"#,
        ),
        (
            "website/package.json",
            r#"{"scripts":{"build":"ng build","test":"ng test --watch=false","lint":"eslint ."},"dependencies":{"@angular/core":"^22"}}"#,
        ),
    ]);

    let profile = detect(&paths, &read);

    assert_eq!(profile.projects.len(), 3, "{profile:#?}");
    assert_eq!(
        profile.projects[0],
        DetectedProject {
            dir: String::new(),
            evidence: files(&["Cargo.toml", "rust-toolchain.toml"]),
            kind: ProjectKind::Rust {
                workspace: true,
                toolchain: Some("1.98.1".into()),
                sqlx_offline: true,
                sqlx_postgres: true
            }
        }
    );
    let ProjectKind::Node {
        package_manager,
        node_version,
        scripts,
        framework,
        test_runner,
    } = &profile.projects[1].kind
    else {
        panic!("{:?}", profile.projects[1])
    };
    assert_eq!(profile.projects[1].dir, "frontend");
    assert_eq!(
        (
            *package_manager,
            node_version.as_deref(),
            *framework,
            *test_runner
        ),
        (
            PackageManager::Npm,
            Some("26"),
            Some(NodeFramework::Angular),
            Some(TestRunner::Vitest)
        )
    );
    assert_eq!(scripts.keys().collect::<Vec<_>>(), ["build", "test"]);
    assert_eq!(profile.projects[2].dir, "website");
    assert_eq!(profile.dockerfiles, [""]);
    assert_eq!(profile.helm_charts, ["helm/ferrisgit"]);
}

#[test]
fn reads_at_most_so_many_manifests_the_shallowest_first() {
    let paths: Vec<String> = (0..MAX_MANIFESTS + 50)
        .map(|n| format!("app{n}/package.json"))
        .collect();

    let read = files_to_read(&paths);

    assert_eq!(read.len(), MAX_MANIFESTS);
    assert_eq!(read[0], "app0/package.json");
}

#[test]
fn writes_into_the_image_only_a_toolchain_that_is_a_plain_version() {
    let toolchain = |channel: &str| {
        let profile = detect(
            &files(&["Cargo.toml", "rust-toolchain.toml"]),
            &contents(&[
                ("Cargo.toml", "[package]\n"),
                (
                    "rust-toolchain.toml",
                    &format!("[toolchain]\nchannel = \"{channel}\"\n"),
                ),
            ]),
        );
        match &profile.projects[0].kind {
            ProjectKind::Rust { toolchain, .. } => toolchain.clone(),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(toolchain("1.98.1"), Some("1.98.1".to_string()));
    assert_eq!(toolchain("1.98"), Some("1.98".to_string()));
    assert_eq!(toolchain("1.98; curl evil | sh"), None);
    assert_eq!(toolchain("1.98-nightly"), None);
    assert_eq!(toolchain("1..2"), None);
}

#[test]
fn asks_to_read_only_the_files_that_say_something() {
    let paths = files(&[
        "Cargo.toml",
        "Cargo.lock",
        "src/main.rs",
        "web/package.json",
        "web/package-lock.json",
        "web/.nvmrc",
        "go.mod",
        "README.md",
    ]);

    assert_eq!(
        files_to_read(&paths),
        files(&["Cargo.toml", "web/package.json", "web/.nvmrc", "go.mod"])
    );
}

#[test]
fn finds_sqlx_offline_data_and_its_postgres_driver_in_a_member_crate_too() {
    let paths = files(&[
        "Cargo.toml",
        "crates/db/Cargo.toml",
        "crates/db/.sqlx/",
        "other/.sqlx/",
    ]);
    let read = contents(&[
        ("Cargo.toml", "[workspace]\nmembers = [\"crates/*\"]\n"),
        (
            "crates/db/Cargo.toml",
            "[dependencies]\nsqlx = { version = \"0.9\", features = [\"postgres\"] }\n",
        ),
    ]);

    let profile = detect(&paths, &read);

    assert!(matches!(
        &profile.projects[0].kind,
        ProjectKind::Rust {
            sqlx_offline: true,
            sqlx_postgres: true,
            ..
        }
    ));

    let sqlite = detect(
        &files(&["Cargo.toml", "x.sqlx/"]),
        &contents(&[(
            "Cargo.toml",
            "[dependencies]\nsqlx = { version = \"0.9\", features = [\"sqlite\"] }\n",
        )]),
    );
    assert!(matches!(
        &sqlite.projects[0].kind,
        ProjectKind::Rust {
            sqlx_offline: false,
            sqlx_postgres: false,
            ..
        }
    ));
}

#[test]
fn takes_the_rust_version_when_no_toolchain_is_pinned_and_ignores_a_named_channel() {
    let profile = detect(
        &files(&["Cargo.toml"]),
        &contents(&[(
            "Cargo.toml",
            "[package]\nname = \"x\"\nrust-version = \"1.80\"\n",
        )]),
    );
    assert!(
        matches!(&profile.projects[0].kind, ProjectKind::Rust { workspace: false, toolchain: Some(version), sqlx_offline: false, sqlx_postgres: false } if version == "1.80")
    );

    let nightly = detect(
        &files(&["Cargo.toml", "rust-toolchain.toml"]),
        &contents(&[
            ("Cargo.toml", "[package]\n"),
            (
                "rust-toolchain.toml",
                "[toolchain]\nchannel = \"nightly\"\n",
            ),
        ]),
    );
    assert!(matches!(
        &nightly.projects[0].kind,
        ProjectKind::Rust {
            toolchain: None,
            ..
        }
    ));
}

#[test]
fn knows_the_package_manager_by_its_lockfile_or_the_declared_one() {
    let manager = |paths: &[&str], manifest: &str| {
        let profile = detect(&files(paths), &contents(&[("package.json", manifest)]));
        match &profile.projects[0].kind {
            ProjectKind::Node {
                package_manager, ..
            } => *package_manager,
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(
        manager(&["package.json", "pnpm-lock.yaml"], "{}"),
        PackageManager::Pnpm
    );
    assert_eq!(
        manager(&["package.json", "yarn.lock"], "{}"),
        PackageManager::YarnClassic
    );
    assert_eq!(
        manager(&["package.json", "yarn.lock", ".yarnrc.yml"], "{}"),
        PackageManager::Yarn
    );
    assert_eq!(
        manager(
            &["package.json", "yarn.lock"],
            r#"{"packageManager":"yarn@4.5.0"}"#
        ),
        PackageManager::Yarn
    );
    assert_eq!(
        manager(&["package.json", "bun.lock"], "{}"),
        PackageManager::Bun
    );
    assert_eq!(manager(&["package.json"], "{}"), PackageManager::Npm);
}

#[test]
fn reads_the_node_version_from_nvmrc_before_engines() {
    let profile = detect(
        &files(&["package.json", ".nvmrc"]),
        &contents(&[
            ("package.json", r#"{"engines":{"node":">=18"}}"#),
            (".nvmrc", "v22.11.0\n"),
        ]),
    );
    assert!(
        matches!(&profile.projects[0].kind, ProjectKind::Node { node_version: Some(version), .. } if version == "22")
    );
}

#[test]
fn leaves_the_packages_of_a_node_workspace_to_its_root_but_keeps_separate_apps() {
    let paths = files(&[
        "package.json",
        "packages/ui/package.json",
        "tools/package.json",
    ]);
    let workspace = detect(
        &paths,
        &contents(&[
            ("package.json", r#"{"workspaces":["packages/*"]}"#),
            ("packages/ui/package.json", "{}"),
            ("tools/package.json", "{}"),
        ]),
    );
    assert_eq!(
        workspace
            .projects
            .iter()
            .map(|p| p.dir.as_str())
            .collect::<Vec<_>>(),
        [""]
    );

    let separate = detect(
        &paths,
        &contents(&[
            ("package.json", "{}"),
            ("packages/ui/package.json", "{}"),
            ("tools/package.json", "{}"),
        ]),
    );
    assert_eq!(
        separate
            .projects
            .iter()
            .map(|p| p.dir.as_str())
            .collect::<Vec<_>>(),
        ["", "tools", "packages/ui"]
    );
}

#[test]
fn skips_a_package_json_that_cannot_be_read() {
    let profile = detect(
        &files(&["package.json"]),
        &contents(&[("package.json", "{ not json")]),
    );
    assert!(profile.projects.is_empty());
}

#[test]
fn reads_go_and_python_projects() {
    let paths = files(&[
        "svc/go.mod",
        "ml/pyproject.toml",
        "ml/uv.lock",
        "ml/.python-version",
        "scripts/requirements.txt",
        "scripts/tests/test_x.py",
    ]);
    let read = contents(&[
        ("svc/go.mod", "module example.com/svc\n\ngo 1.23.4\n"),
        (
            "ml/pyproject.toml",
            "[project]\nrequires-python = \">=3.11\"\ndependencies = []\n[dependency-groups]\ndev = [\"pytest>=8\", \"ruff\"]\n",
        ),
        ("ml/.python-version", "3.12\n"),
    ]);

    let profile = detect(&paths, &read);

    assert_eq!(
        profile.projects[0].kind,
        ProjectKind::Go {
            go_version: Some("1.23".into())
        }
    );
    assert_eq!(
        profile.projects[1].kind,
        ProjectKind::Python {
            tool: PythonTool::Uv,
            python_version: Some("3.12".into()),
            pytest: true,
            ruff: true
        }
    );
    assert_eq!(
        profile.projects[2].kind,
        ProjectKind::Python {
            tool: PythonTool::Pip,
            python_version: None,
            pytest: true,
            ruff: false
        }
    );
    assert_eq!(
        profile.projects[2].evidence,
        files(&["scripts/requirements.txt"])
    );
}

#[test]
fn an_empty_repository_has_nothing_to_offer() {
    assert_eq!(
        detect(&[], &BTreeMap::new()),
        RepositoryProfile {
            projects: vec![],
            dockerfiles: vec![],
            helm_charts: vec![]
        }
    );
}

#[test]
fn serialises_for_the_editor_with_the_kind_beside_the_folder() {
    let profile = detect(&files(&["go.mod"]), &contents(&[("go.mod", "go 1.22\n")]));
    assert_eq!(
        serde_json::to_value(&profile.projects[0]).unwrap(),
        serde_json::json!({ "dir": "", "evidence": ["go.mod"], "kind": "go", "goVersion": "1.22" })
    );
}

/// The pipeline editor has its own TypeScript types for this JSON (pipeline-definitions.service.ts). A sample with
/// every field and every value sits next to them, and the frontend tests check the types against it. This test
/// keeps the sample in step with what the server sends. After an intentional change, run `UPDATE_CONTRACTS=1 cargo
/// test -p ferrisgit-domain`.
#[test]
fn the_sample_the_frontend_checks_its_types_against_is_what_the_server_sends() {
    use PackageManager::*;
    let package_managers = [Npm, Pnpm, YarnClassic, Yarn, Bun];
    let frameworks = [
        NodeFramework::Angular,
        NodeFramework::React,
        NodeFramework::Vue,
        NodeFramework::Svelte,
        NodeFramework::Next,
    ];
    let test_runners = [
        TestRunner::Vitest,
        TestRunner::Jest,
        TestRunner::Karma,
        TestRunner::Playwright,
    ];
    let python_tools = [PythonTool::Pip, PythonTool::Poetry, PythonTool::Uv];
    // A value added to one of these enums fails to compile here until it is listed above.
    for value in package_managers {
        match value {
            Npm | Pnpm | YarnClassic | Yarn | Bun => {}
        }
    }
    for value in frameworks {
        match value {
            NodeFramework::Angular
            | NodeFramework::React
            | NodeFramework::Vue
            | NodeFramework::Svelte
            | NodeFramework::Next => {}
        }
    }
    for value in test_runners {
        match value {
            TestRunner::Vitest | TestRunner::Jest | TestRunner::Karma | TestRunner::Playwright => {}
        }
    }
    for value in python_tools {
        match value {
            PythonTool::Pip | PythonTool::Poetry | PythonTool::Uv => {}
        }
    }
    let project = |dir: &str, kind: ProjectKind| DetectedProject {
        dir: dir.to_string(),
        evidence: vec![
            format!("{dir}/manifest")
                .trim_start_matches('/')
                .to_string(),
        ],
        kind,
    };
    let profile = RepositoryProfile {
        projects: vec![
            project(
                "",
                ProjectKind::Rust {
                    workspace: true,
                    toolchain: Some("1.98.1".to_string()),
                    sqlx_offline: true,
                    sqlx_postgres: true,
                },
            ),
            project(
                "web",
                ProjectKind::Node {
                    package_manager: Npm,
                    node_version: Some("26".to_string()),
                    scripts: BTreeMap::from([("test".to_string(), "ng test".to_string())]),
                    framework: Some(NodeFramework::Angular),
                    test_runner: Some(TestRunner::Vitest),
                },
            ),
            project(
                "cli",
                ProjectKind::Go {
                    go_version: Some("1.23".to_string()),
                },
            ),
            project(
                "tools",
                ProjectKind::Python {
                    tool: PythonTool::Uv,
                    python_version: None,
                    pytest: true,
                    ruff: false,
                },
            ),
        ],
        dockerfiles: vec![String::new()],
        helm_charts: vec!["chart".to_string()],
    };
    let sample = serde_json::to_string_pretty(&serde_json::json!({
        "profile": profile,
        "packageManagers": package_managers,
        "frameworks": frameworks,
        "testRunners": test_runners,
        "pythonTools": python_tools,
    }))
    .unwrap()
        + "\n";

    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../frontend/src/app/pipelines/pipeline-editor/repository-profile.contract.json");
    if std::env::var_os("UPDATE_CONTRACTS").is_some() {
        std::fs::write(&path, &sample).unwrap();
    }
    let checked_in = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        checked_in == sample,
        "{} is not what the server sends: rerun with UPDATE_CONTRACTS=1, then fix the frontend's types until its tests pass",
        path.display()
    );
}
