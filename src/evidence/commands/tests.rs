use super::*;
use crate::evidence::tests::{argv, receipt, signer};

#[test]
fn run_executes_the_signed_argv_without_a_shell() {
    let (exit, body) = run_argv(&argv(&["echo", "a b;echo hacked", "$HOME"]));
    assert_eq!(exit, 0);
    assert_eq!(body, "a b;echo hacked $HOME\n");
    assert_eq!(
        run_argv(&argv(&["sh", "-c", "echo $((1+1))"])),
        (0, "2\n".to_string())
    );
    assert_eq!(run_argv(&[]).0, -1);
    assert_eq!(run_argv(&argv(&["yana-no-such-program"])).0, -1);
}

#[test]
fn verify_command_reads_a_receipt_file_and_reports_exit_codes() {
    let dir = tempfile::tempdir().unwrap();
    let public_path = dir.path().join("k.pub");
    std::fs::write(
        &public_path,
        signing::public_key_text(&signer().public_key()),
    )
    .unwrap();
    let body = "hello\n";
    let file = dir.path().join("r.txt");

    std::fs::write(&file, format!("{body}{}\n", receipt(body, 0))).unwrap();
    assert_eq!(
        cmd_verify(&public_path, Some(&file)).unwrap(),
        EXIT_AUTHENTIC
    );

    std::fs::write(&file, format!("HELLO\n{}\n", receipt(body, 0))).unwrap();
    assert_eq!(cmd_verify(&public_path, Some(&file)).unwrap(), EXIT_INVALID);

    std::fs::write(&file, format!("{body}YANA-EVIDENCE v1 0 aa bb\n")).unwrap();
    assert_eq!(cmd_verify(&public_path, Some(&file)).unwrap(), EXIT_LEGACY);

    std::fs::write(&file, "no receipt here\nat all\n").unwrap();
    assert_eq!(cmd_verify(&public_path, Some(&file)).unwrap(), EXIT_INVALID);

    let bad_key = dir.path().join("bad.pub");
    std::fs::write(&bad_key, "nothex\n").unwrap();
    assert!(cmd_verify(&bad_key, Some(&file)).is_err());
}
