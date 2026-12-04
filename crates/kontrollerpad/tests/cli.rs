use std::process::Command;

#[test]
fn unknown_arguments_fail_before_opening_a_window_or_controller() {
    for args in [vec!["--not-an-option"], vec!["--demo", "--not-an-option"]] {
        let output = Command::new(env!("CARGO_BIN_EXE_kontrollerpad"))
            .args(args)
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(error.contains("unrecognized argument '--not-an-option'"));
        assert!(error.contains("Usage: kontrollerpad [--demo]"));
    }
}
