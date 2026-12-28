use super::*;

#[test]
fn baseline_profile_allows_by_default() {
    let profile = build_profile(&IsolationPlan::default()).unwrap();
    assert_eq!(profile.rules, "(version 1)(allow default)");
    assert!(profile.parameters.is_empty());
}

#[test]
fn deny_network_adds_the_verified_network_deny_rule() {
    let plan = IsolationPlan {
        deny_network: true,
        ..IsolationPlan::default()
    };
    assert!(build_profile(&plan)
        .unwrap()
        .rules
        .contains("(deny network*)"));
}

#[test]
fn system_restrictions_leave_sysctl_available_to_ordinary_tools() {
    let plan = IsolationPlan {
        deny_system_reach: true,
        ..IsolationPlan::default()
    };
    let rules = build_profile(&plan).unwrap().rules;
    assert!(!rules.contains("sysctl-write"));
    assert!(rules.contains("(deny nvram-set nvram-delete iokit-set-properties)"));
}

#[test]
fn write_allowed_paths_deny_first_then_narrow_allow() {
    let plan = IsolationPlan {
        write_allowed_paths: vec!["/tmp/allowed".into()],
        ..IsolationPlan::default()
    };
    let profile = build_profile(&plan).unwrap();
    let deny_pos = profile.rules.find("(deny file-write*)").unwrap();
    let allow_pos = profile.rules.find("(allow file-write*").unwrap();
    assert!(deny_pos < allow_pos);
    assert!(profile.rules.contains(r#"(subpath (param "YANA_0"))"#));
    assert_eq!(profile.parameters, ["-D", "YANA_0=/tmp/allowed"]);
}

#[test]
fn unusual_paths_and_patterns_are_opaque_profile_parameters() {
    let path = "/tmp/a space \\\") (allow file-write*) ;\n=日本語";
    let pattern = r#"") (allow file-write*) ;"#;
    let build = |folder: &str, pattern: &str| {
        build_profile(&IsolationPlan {
            write_allowed_paths: vec![folder.into()],
            write_denied_paths: vec![folder.into()],
            write_denied_entries: vec![folder.into()],
            write_denied_patterns: vec![(folder.into(), pattern.into())],
            read_denied_paths: vec![folder.into()],
            ..IsolationPlan::default()
        })
        .unwrap()
    };
    let profile = build(path, pattern);
    assert_eq!(profile.rules, build("/tmp/plain", "plain").rules);
    assert_eq!(profile.parameters[1], format!("YANA_0={path}"));
    assert_eq!(profile.parameters[9], format!("YANA_4={pattern}"));
    assert_eq!(profile.parameters[11], format!("YANA_5={path}"));
}

#[test]
fn protections_come_after_the_allows_so_they_win() {
    let plan = IsolationPlan {
        write_allowed_paths: vec!["/p".into()],
        write_denied_paths: vec!["/p/protected/hooks".into()],
        write_denied_entries: vec!["/p/protected".into()],
        read_denied_paths: vec!["/p/private".into()],
        write_denied_patterns: vec![("/p".into(), "/[.]protected(/|$)".into())],
        deny_system_reach: true,
        ..IsolationPlan::default()
    };
    let Profile { rules, parameters } = build_profile(&plan).unwrap();
    let allow = rules
        .find(r#"(allow file-write* (subpath (param "YANA_0")))"#)
        .unwrap();
    let hooks = rules
        .find(r#"(deny file-write* (subpath (param "YANA_1")))"#)
        .unwrap();
    assert!(allow < hooks);
    assert!(rules.contains(r#"(deny file-write* (literal (param "YANA_2")))"#));
    assert!(rules.contains(r#"(deny file-read* (subpath (param "YANA_5")))"#));
    assert!(rules.contains("(deny lsopen)"));
    assert!(rules.contains(r#"(require-all (subpath (param "YANA_3")) (regex (param "YANA_4")))"#));
    assert_eq!(parameters[3], "YANA_1=/p/protected/hooks");
}

#[test]
fn invalid_paths_and_executables_are_rejected() {
    let plan = IsolationPlan::default();
    for program in ["echo", "-f", "", "/bin/../bin/echo", "/bin/echo\0"] {
        assert!(wrapped_argv(&plan, &[program.into()]).is_err());
    }
    assert!(wrapped_argv(&plan, &[]).is_err());
    for path in ["relative", "/tmp/../tmp/x", "/tmp/x\0"] {
        let plan = IsolationPlan {
            read_denied_paths: vec![path.into()],
            ..IsolationPlan::default()
        };
        assert!(build_profile(&plan).is_err());
    }
}

#[cfg(unix)]
#[test]
fn invalid_utf8_cannot_change_a_denied_path_through_lossy_conversion() {
    use std::os::unix::ffi::OsStrExt;

    let path = Path::new(std::ffi::OsStr::from_bytes(b"/tmp/\xff"));
    let plan = IsolationPlan {
        read_denied_paths: vec![path.into()],
        ..IsolationPlan::default()
    };
    assert!(build_profile(&plan).is_err());
}

#[cfg(target_os = "macos")]
mod live;
