use super::{
    make_receipt, signing, verify_receipt, Verdict, EXIT_AUTHENTIC, EXIT_INVALID, EXIT_LEGACY,
};
use anyhow::{Context, Result};
use chrono::Utc;
use std::path::Path;
use std::process::Command;

/// Runs exactly the argv that gets signed, with no shell in between, so argument
/// boundaries survive and `;`, `$()` and globs are not interpreted. Shell syntax
/// needs an explicit `sh -c '...'`. Returns the exit code and stdout then stderr.
fn run_argv(command: &[String]) -> (i32, String) {
    let Some((program, args)) = command.split_first() else {
        return (-1, "evidence run: no command given\n".to_string());
    };
    match Command::new(program).args(args).output() {
        Ok(out) => {
            let mut body = String::from_utf8_lossy(&out.stdout).into_owned();
            body.push_str(&String::from_utf8_lossy(&out.stderr));
            (out.status.code().unwrap_or(-1), body)
        }
        Err(e) => (-1, format!("evidence run: spawn failed: {e}\n")),
    }
}

pub(super) fn cmd_run(command: &[String]) -> Result<i32> {
    // Refuse before running anything if we cannot sign: never emit an unsigned receipt.
    let signer = signing::load_or_create_signer()
        .context("cannot load or create the signing key; refusing to emit an unsigned receipt")?;
    let (exit, body) = run_argv(command);
    print!("{body}");
    let body = if body.ends_with('\n') {
        body
    } else {
        println!();
        format!("{body}\n")
    };
    println!(
        "{}",
        make_receipt(
            &signer,
            exit,
            &body,
            command,
            Utc::now(),
            signing::random_id_hex()?
        )?
    );
    Ok(exit)
}

pub(super) fn cmd_verify(public_key: &Path, receipt_file: Option<&Path>) -> Result<i32> {
    use std::io::Read;
    let public = signing::read_public_key_file(public_key)?;
    let mut input = String::new();
    match receipt_file {
        Some(path) => {
            input = std::fs::read_to_string(path)
                .with_context(|| format!("cannot read {}", path.display()))?
        }
        None => {
            std::io::stdin()
                .read_to_string(&mut input)
                .context("could not read stdin")?;
        }
    }
    let trimmed = input.trim_end_matches('\n');
    let Some(nl) = trimmed.rfind('\n') else {
        eprintln!("evidence verify: FAIL: no body + receipt found");
        return Ok(EXIT_INVALID);
    };
    let (body_part, receipt_line) = trimmed.split_at(nl);
    let receipt_line = receipt_line.trim_start_matches('\n');
    if !receipt_line.starts_with("YANA-EVIDENCE ") {
        eprintln!("evidence verify: FAIL: last line is not a YANA-EVIDENCE receipt");
        return Ok(EXIT_INVALID);
    }
    let body = format!("{body_part}\n");
    match verify_receipt(&public, &body, receipt_line) {
        Verdict::Authentic {
            exit,
            key_id,
            time,
            id,
        } => {
            println!(
                "evidence verify: OK: signed by key {key_id}, exit={exit}, time={time}, id={id}"
            );
            println!("  note: this proves origin and integrity, not that the command did what its name implies.");
            Ok(EXIT_AUTHENTIC)
        }
        Verdict::Legacy => {
            eprintln!("evidence verify: LEGACY: v1 receipt (shared-secret HMAC) cannot be verified with a public key; not verified");
            Ok(EXIT_LEGACY)
        }
        Verdict::Invalid(why) => {
            eprintln!("evidence verify: FAIL: {why}");
            Ok(EXIT_INVALID)
        }
    }
}

pub(super) fn cmd_public_key() -> Result<i32> {
    // Creates the key pair on first use, then reports from the public file only,
    // so nothing printed here is derived from the secret key.
    signing::load_or_create_signer()?;
    let public = signing::read_public_key_file(&signing::public_key_path()?)?;
    print!("{}", signing::public_key_text(&public));
    eprintln!("key id: {}", signing::key_id(&public));
    Ok(0)
}

#[cfg(test)]
mod tests;
