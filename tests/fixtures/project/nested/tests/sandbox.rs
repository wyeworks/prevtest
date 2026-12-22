use std::{env, fs, path::Path, process::Command};

#[test]
fn no_inputs() {
    assert_eq!(
        env::current_dir().unwrap(),
        Path::new(env!("CARGO_MANIFEST_DIR"))
    );
    assert!(fs::read_dir(".").is_err());
    assert!(fs::write("new-file", "").is_err());
}

#[test]
fn declared_package() {
    assert!(fs::read_dir(".").unwrap().next().is_some());
    assert!(fs::read("Cargo.toml").is_ok());
    assert!(fs::write("new-file", "").is_err());
}

#[test]
fn shared_input() {
    let absolute = Path::new(env!("CARGO_MANIFEST_DIR")).join("../shared");

    for dir in [Path::new("../shared"), &absolute] {
        let file = dir.join("data.txt");
        assert_eq!(fs::read_to_string(&file).unwrap(), "shared");
        assert!(fs::write(&file, "changed").is_err());

        let sibling = dir.join("other.txt");
        assert!(fs::read(&sibling).is_err());

        let child = Command::new("/bin/cat").arg(&file).output().unwrap();
        assert!(child.status.success());
        assert_eq!(child.stdout, b"shared");

        let child = Command::new("/bin/cat").arg(sibling).output().unwrap();
        assert!(!child.status.success());
    }
}
