use serde_json::Value;
use std::{
    fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Command, ExitStatus, Output},
};

struct Fixture {
    temp: tempfile::TempDir,
    project: PathBuf,
    executions: PathBuf,
    cmd: Command,
}

impl Fixture {
    fn prepare(test_target: &str) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let project = temp.path().join("workspace");
        let executions = temp.path().join("executions");
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/project");

        for file in [
            "Cargo.toml",
            "Cargo.lock",
            "prevtest.toml",
            "src/main.rs",
            "tests/inputs.rs",
            "tests/sandbox.rs",
            "nested/Cargo.toml",
            "nested/tests/sandbox.rs",
            "greeting.txt",
            "number.txt",
        ] {
            let destination = project.join(file);
            fs::create_dir_all(destination.parent().unwrap()).unwrap();
            fs::copy(source.join(file), destination).unwrap();
        }

        let config = project.join("nextest.toml");
        fs::write(
            &config,
            format!(
                include_str!("fixtures/nextest.toml.in"),
                prevtest = env!("CARGO_BIN_EXE_prevtest")
            ),
        )
        .unwrap();

        let mut cmd = Command::new(env!("CARGO"));
        cmd.current_dir(&project)
            .args([
                "nextest",
                "run",
                "--offline",
                "--locked",
                "--workspace",
                "--test",
                test_target,
                "--profile",
                "default",
                "--config-file",
            ])
            .arg(&config)
            .args(["--no-fail-fast", "--success-output", "immediate"])
            .env("CARGO_TARGET_DIR", project.join("target"))
            .env("EXECUTION_LOG", &executions)
            .env_remove("EXPECTED_GREETING")
            .env_remove("NEXTEST_RUN_WRAPPER_REPORT")
            .env_remove("PREVTEST_REPORT_FILE")
            .env_remove("PREVTEST_TIMINGS_FILE")
            .env_remove("PREVTEST_CACHE_DIR")
            .env_remove("PREVTEST_STATE_DIR")
            .env_remove("PREVTEST_FORCE");

        Self {
            temp,
            project,
            executions,
            cmd,
        }
    }

    #[track_caller]
    fn run(&mut self) -> Run<'_> {
        Run {
            output: self.cmd.output().unwrap(),
            executions: &self.executions,
        }
    }
}

struct Run<'a> {
    output: Output,
    executions: &'a Path,
}

impl<'a> Run<'a> {
    fn assert(self) -> Assertions<'a> {
        let log = format!(
            "{}{}",
            String::from_utf8_lossy(&self.output.stdout),
            String::from_utf8_lossy(&self.output.stderr)
        );

        Assertions {
            status: self.output.status,
            log,
            executions: self.executions,
        }
    }
}

struct Assertions<'a> {
    status: ExitStatus,
    log: String,
    executions: &'a Path,
}

impl Assertions<'_> {
    #[track_caller]
    fn success(self) -> Self {
        assert!(self.status.success(), "{}", self.log);
        self
    }

    #[track_caller]
    fn failure(self) -> Self {
        assert!(!self.status.success(), "{}", self.log);
        self
    }

    #[track_caller]
    fn greeting(self, expected: usize) -> Self {
        self.count("reads_greeting", expected);
        self
    }

    #[track_caller]
    fn number(self, expected: usize) -> Self {
        assert!(self.log.contains("number: 42"), "{}", self.log);
        assert!(self.log.contains("checking number"), "{}", self.log);
        self.count("reads_number", expected);

        self
    }

    #[track_caller]
    fn count(&self, name: &str, expected: usize) {
        let executions = fs::read_to_string(self.executions).unwrap();
        let actual = executions.lines().filter(|line| *line == name).count();
        assert_eq!(actual, expected, "executions of {name}: {}", self.log);
    }
}

#[test]
fn cache_lifecycle() {
    let mut fixture = Fixture::prepare("inputs");
    let greeting = fixture.project.join("greeting.txt");

    // Cold cache, then both results reused.
    fixture.run().assert().success().greeting(1).number(1);
    fixture.run().assert().success().greeting(1).number(1);

    // Editing a declared input reruns only its consumer.
    fs::write(&greeting, "goodbye\n").unwrap();
    fixture.run().assert().failure().greeting(2).number(1);

    // Force bypasses both the miss and the hit.
    fixture.cmd.env("PREVTEST_FORCE", "1");
    fixture.run().assert().failure().greeting(3).number(2);
    fixture.cmd.env_remove("PREVTEST_FORCE");

    // A missing input fails the wrapper before it launches the test.
    fs::remove_file(&greeting).unwrap();
    let log = fixture.run().assert().failure().greeting(3).number(2).log;
    assert!(log.contains("reading declared input greeting.txt"), "{log}");
    fs::write(&greeting, "hello\n").unwrap();
    fixture.run().assert().success().greeting(3).number(2);

    // Changing only the helper executable invalidates its consumer.
    let helper = fixture.project.join("src/main.rs");
    let code = fs::read_to_string(&helper).unwrap();
    fs::write(&helper, code.replace("print!", "println!")).unwrap();
    fixture.run().assert().success().greeting(3).number(3);

    // Unset, empty and distinct values have separate keys for reads_greeting.
    fixture.cmd.env("EXPECTED_GREETING", "");
    fixture.run().assert().failure().greeting(4).number(3);
    fixture.cmd.env("EXPECTED_GREETING", "hello");
    fixture.run().assert().success().greeting(5).number(3);
    fixture.cmd.env("EXPECTED_GREETING", "goodbye");
    fixture.run().assert().failure().greeting(6).number(3);
    fixture.cmd.env_remove("EXPECTED_GREETING");
    fixture.run().assert().success().greeting(6).number(3);

    // A changed assertion rebuilds the binary and invalidates both cached results.
    let source = fixture.project.join("tests/inputs.rs");
    let code = fs::read_to_string(&source).unwrap();
    fs::write(&source, code.replace("\"hello\"", "\"goodbye\"")).unwrap();
    fixture.run().assert().failure().greeting(7).number(4);
}

#[test]
fn sandbox_filesystem() {
    let mut fixture = Fixture::prepare("sandbox");
    let data = fixture.project.join("fixtures/data");
    fs::create_dir_all(data.join("empty")).unwrap();

    for name in ["a.json", "b.json", "c.json"] {
        fs::write(data.join(name), name).unwrap();
    }

    fs::create_dir(fixture.project.join("shared")).unwrap();
    fs::write(fixture.project.join("shared/data.txt"), "shared").unwrap();
    fs::write(fixture.project.join("shared/other.txt"), "other").unwrap();
    std::os::unix::fs::symlink("fixtures/data/a.json", fixture.project.join("link.json")).unwrap();
    fs::copy(env!("CARGO_BIN_EXE_prevtest"), fixture.project.join("tool")).unwrap();

    fixture.run().assert().success();
    let first = fs::read_to_string(&fixture.executions).unwrap();
    assert!(!Path::new(&first).exists());
    assert_eq!(fs::read_to_string(data.join("a.json")).unwrap(), "a.json");
    assert!(!fixture.project.join("new-file").exists());
    assert!(!fixture.project.join("nested/new-file").exists());

    // The helper must also be blocked when Cargo builds it outside the workspace.
    fixture
        .cmd
        .env("CARGO_TARGET_DIR", fixture.temp.path().join("target"))
        .env("TMPDIR", &fixture.project)
        .env("PREVTEST_FORCE", "1");
    fixture.run().assert().success();
    let second = fs::read_to_string(&fixture.executions).unwrap();
    assert_ne!(first, second);
    assert!(!Path::new(&second).exists());
}

#[test]
fn sandbox_cache_lifecycle() {
    let mut fixture = Fixture::prepare("inputs");
    let config = fixture.project.join("prevtest.toml");
    let direct = fs::read_to_string(&config).unwrap();
    let sandbox = format!("[profile.default]\nsandbox = true\n{direct}");

    fixture.run().assert().success().greeting(1).number(1);
    fs::write(&config, &sandbox).unwrap();
    fixture.run().assert().success().greeting(2).number(2);
    fixture.run().assert().success().greeting(2).number(2);

    // A forced failure invalidates only the sandboxed results.
    fixture
        .cmd
        .env("PREVTEST_FORCE", "1")
        .env("EXECUTION_LOG", &fixture.project);
    fixture.run().assert().failure();
    fixture
        .cmd
        .env_remove("PREVTEST_FORCE")
        .env("EXECUTION_LOG", &fixture.executions);

    fs::write(&config, direct).unwrap();
    fixture.run().assert().success().greeting(2).number(2);
    fs::write(&config, sandbox).unwrap();
    fixture.run().assert().success().greeting(3).number(3);

    fs::remove_file(fixture.project.join("greeting.txt")).unwrap();
    let log = fixture.run().assert().failure().greeting(3).number(3).log;
    assert!(log.contains("reading declared input greeting.txt"), "{log}");
}

fn read_entries(report: &mut impl BufRead) -> Vec<Value> {
    report
        .lines()
        .map(|line| serde_json::from_str(&line.unwrap()).unwrap())
        .collect()
}

#[test]
fn cache_report_tracks_attempts_across_runs() {
    let mut fixture = Fixture::prepare("inputs");
    let report_path = fixture.project.join("report.jsonl");

    // Populate the cache before enabling reporting.
    fixture.run().assert().success().greeting(1).number(1);

    fixture.cmd.env("PREVTEST_REPORT_FILE", "report.jsonl");
    fixture.run().assert().success().greeting(1).number(1);
    let mut report = BufReader::new(fs::File::open(report_path).unwrap());
    let hits = read_entries(&mut report);
    assert_eq!(hits.len(), 2);
    assert!(hits[0]["run_id"].is_string());
    assert_eq!(hits[0]["run_id"], hits[1]["run_id"]);

    for hit in &hits {
        assert_eq!(hit["binary_id"], "example-tests::inputs");
        assert_eq!(hit["cache_status"], "hit");
        assert_eq!(hit["category"], "cached");
        assert_eq!(hit["attempt"], 1);
        assert!(hit.get("stress_index").is_none());
    }

    // Only reads_greeting fails and gets a retry.
    fixture
        .cmd
        .env("EXPECTED_GREETING", "goodbye")
        .args(["--retries", "1"]);
    fixture.run().assert().failure().greeting(3).number(1);
    let rows = read_entries(&mut report);
    assert_eq!(rows.len(), 3);

    let mut greeting: Vec<_> = rows
        .iter()
        .filter(|entry| entry["test_name"] == "tests::reads_greeting")
        .collect();
    greeting.sort_by_key(|entry| entry["attempt"].as_u64().unwrap());
    assert_eq!(greeting.len(), 2);
    assert_ne!(greeting[0]["run_id"], hits[0]["run_id"]);
    assert_eq!(greeting[0]["attempt"], 1);
    assert_eq!(greeting[0]["cache_status"], "miss");
    assert_eq!(greeting[0]["label"], "rerun: cache miss");
    assert_eq!(greeting[1]["cache_status"], "bypass");
    assert_eq!(greeting[1]["label"], "rerun: forced");
    assert_eq!(greeting[1]["attempt"], 2);

    fixture
        .cmd
        .env_remove("EXPECTED_GREETING")
        .args(["--stress-count", "2"]);
    fixture.run().assert().success().greeting(5).number(3);
    let rows = read_entries(&mut report);
    assert_eq!(rows.len(), 4);

    for index in [0, 1] {
        let count = rows
            .iter()
            .filter(|entry| entry["stress_index"] == index && entry["cache_status"] == "bypass")
            .count();
        assert_eq!(count, 2);
    }
}
