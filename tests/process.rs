use std::process::Command;

#[test]
fn child() {
    let Ok(mode) = std::env::var("FRIENDLY_TEST_CHILD") else {
        return;
    };
    let value = friendly_crash::run!(|| {
        if mode == "caught" {
            let _ = std::panic::catch_unwind(|| panic!("handled"));
            return 42;
        }
        panic!("sensitive-payload");
    });
    assert_eq!(value, 42);
}

#[test]
fn only_escaped_panics_generate_reports() {
    for mode in ["caught", "escaped"] {
        let dir = tempfile::tempdir().unwrap();
        let output = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "child", "--nocapture"])
            .env("FRIENDLY_TEST_CHILD", mode)
            .env("FRIENDLY_CRASH_DEBUG", "1")
            .env("TMPDIR", dir.path())
            .env("TMP", dir.path())
            .env("TEMP", dir.path())
            .env("CI", "1")
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.success(), mode == "caught", "{stderr}");
        assert!(!stderr.contains("Open GitHub"));
        if mode == "caught" {
            assert!(!stderr.contains("quit unexpectedly"));
        } else {
            let path = stderr
                .lines()
                .find_map(|s| s.strip_prefix("Local report saved to "))
                .expect(&stderr);
            let report = std::fs::read_to_string(path).unwrap();
            assert!(report.contains("process.rs:"));
            assert!(!report.contains("sensitive-payload"));
            assert!(!report.contains("tests/"));
            std::fs::remove_file(path).unwrap();
        }
    }
}
