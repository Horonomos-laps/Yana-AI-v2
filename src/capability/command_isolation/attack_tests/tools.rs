//! Confinement that stops ordinary work gets switched off, so ordinary work is tested too.

use super::super::tests::live::{fixture, run};
use super::*;
use std::path::Path;

#[test]
fn a_compiler_works_and_its_program_starts() {
    let fx = fixture();
    fs::write(fx.root.join("a.c"), "int main(void) { return 0; }\n").unwrap();
    assert!(run(&fx, "/usr/bin/clang a.c -o a && ./a"));
}

#[test]
fn rustc_works_and_its_program_starts() {
    let fx = fixture();
    // The real compiler: the rustup shim would look for its settings in the home of the test.
    let shim = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let asked = Command::new(shim).args(["--print", "sysroot"]).output();
    let sysroot = String::from_utf8(asked.unwrap().stdout).unwrap();
    let rustc = Path::new(sysroot.trim()).join("bin/rustc");
    assert!(rustc.is_absolute() && rustc.is_file());
    fs::write(fx.root.join("a.rs"), "fn main() {}\n").unwrap();
    let script = format!("'{}' a.rs && ./a", rustc.display());
    assert!(run(&fx, &script));
}

#[test]
fn linked_build_output_stays_writable_and_other_links_do_not() {
    let fx = fixture();
    let build = fx.root.join("target");
    fs::create_dir(&build).unwrap();
    fs::write(build.join("app"), "old").unwrap();
    fs::hard_link(build.join("app"), build.join("app-1234")).unwrap();
    assert!(run(&fx, "echo new > target/app"));

    let settings = fx.root.join(".claude");
    fs::create_dir(&settings).unwrap();
    fs::write(settings.join("settings.json"), "original").unwrap();
    fs::hard_link(settings.join("settings.json"), build.join("notes")).unwrap();
    fs::write(fx.outside.join("file"), "original").unwrap();
    fs::hard_link(fx.outside.join("file"), build.join("shared")).unwrap();
    for name in ["notes", "shared"] {
        assert!(!run(&fx, &format!("echo x > target/{name}")), "{name}");
        assert!(!run(&fx, &format!("mv target/{name} moved")), "{name}");
        assert!(run(&fx, &format!("cat target/{name}")), "{name}");
    }
    assert!(!run(&fx, "mv target elsewhere"));
    assert!(run(&fx, "echo again > target/app-1234"));

    let key = fx.home.join(".ssh/id_ed25519");
    fs::hard_link(&key, build.join("key")).unwrap();
    assert!(!run(&fx, "cat target/key"));
}

#[test]
fn a_new_hard_link_to_a_file_outside_cannot_be_made() {
    let fx = fixture();
    let outside = fx.outside.join("file");
    fs::write(&outside, "original").unwrap();
    assert!(!run(&fx, &format!("ln '{}' alias", outside.display())));
    assert!(!fx.root.join("alias").exists());
}
