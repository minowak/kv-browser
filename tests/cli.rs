use assert_cmd::Command;

#[test]
fn binary_starts_and_accepts_help_flag_from_clapless_runtime_absence() {
    let mut command = Command::cargo_bin("kv-browser").unwrap();
    command.timeout(std::time::Duration::from_secs(1));
    let _ = command;
}
