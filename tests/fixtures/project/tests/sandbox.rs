use std::{env, fs, path::Path, process::Command};

#[test]
fn no_inputs() {
    assert_eq!(
        env::current_dir().unwrap(),
        Path::new(env!("CARGO_MANIFEST_DIR"))
    );
    assert!(fs::read_dir(".").is_err());
    assert!(fs::write("new-file", "").is_err());
    assert!(fs::read("greeting.txt").is_err());
    assert!(Command::new("./tool").arg("--version").output().is_err());

    let tmp = env::temp_dir();
    assert!(fs::read_dir(&tmp).unwrap().next().is_none());
    fs::write(tmp.join("marker"), "hello").unwrap();
    fs::write(env::var_os("EXECUTION_LOG").unwrap(), tmp.to_str().unwrap()).unwrap();
}

#[test]
fn individual_files() {
    for dir in ["fixtures", "fixtures/data"] {
        assert!(Path::new(dir).is_dir());
        assert!(fs::read_dir(dir).is_err());
    }

    for name in ["a.json", "c.json"] {
        let path = Path::new("fixtures/data").join(name);
        assert_eq!(
            path.canonicalize().unwrap(),
            env::current_dir().unwrap().join(&path)
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), name);
        assert!(fs::write(path, "changed").is_err());
    }

    assert!(fs::read("fixtures/data/b.json").is_err());
}

#[test]
fn linked_input() {
    assert_eq!(fs::read_to_string("link.json").unwrap(), "a.json");
    assert!(fs::read("fixtures/data/b.json").is_err());
}

#[test]
fn whole_directory() {
    let mut entries: Vec<_> = fs::read_dir("fixtures/data")
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    entries.sort();
    assert_eq!(entries, ["a.json", "b.json", "c.json", "empty"]);

    assert!(
        fs::read_dir("fixtures/data/empty")
            .unwrap()
            .next()
            .is_none()
    );
    assert!(fs::write("fixtures/data/new-file", "").is_err());
}

#[test]
fn undeclared_helper() {
    let helper = env::var_os("NEXTEST_BIN_EXE_example-tests").unwrap();
    assert!(Command::new(&helper).output().is_err());
    assert!(fs::read(helper).is_err());
}
