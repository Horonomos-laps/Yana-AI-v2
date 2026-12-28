use super::*;
use crate::runtime::{SessionContext, TurnOrigin};
use std::fs;
use std::io::Write;
use std::path::Path;
use tempfile::TempDir;

#[cfg(unix)]
mod append;
#[cfg(unix)]
mod verification;

pub(crate) fn test_store(state: &Path) -> ReceiptStore {
    // This fixed test key is used only inside the test's private directory.
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
        .open(state.join("signing-key.hex"))
        .unwrap()
        .write_all(signing::to_hex(&[42; 32]).as_bytes())
        .unwrap();
    ReceiptStore {
        state: state.to_owned(),
        signer: signing::load_signer_from(state).unwrap(),
    }
}

#[cfg(unix)]
struct Fixture {
    root: TempDir,
    _state: TempDir,
    store: ReceiptStore,
    context: TurnContext,
    call: ToolCall,
}

#[cfg(unix)]
impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let state = tempfile::tempdir().unwrap();
        let store = test_store(state.path());
        let context = TurnContext::new(
            SessionContext::new("session", root.path().into()),
            TurnOrigin::Terminal,
            true,
        );
        let call = ToolCall {
            id: "call".into(),
            name: "read_file".into(),
            arguments_json: "{}".into(),
        };
        Self {
            root,
            _state: state,
            store,
            context,
            call,
        }
    }

    fn decide(&self) -> Result<RecordedDecision> {
        self.store.record_decision(
            &self.context,
            &self.call,
            &AuthorityDecision::Allow {
                capability: "file.read".into(),
                lease_id: Some("lease".into()),
            },
            DateTime::UNIX_EPOCH,
        )
    }

    fn log(&self, name: &str) -> PathBuf {
        self.root
            .path()
            .canonicalize()
            .unwrap()
            .join(".yana-ai")
            .join(name)
    }
}

#[cfg(unix)]
#[test]
fn signatures_link_the_allow_start_and_completion_without_recording_raw_io() {
    use super::chain::ChainedRecord;

    let mut f = Fixture::new();
    f.call.arguments_json = "raw input".into();
    let decision = f.decide().unwrap();
    let ticket = f
        .store
        .start(decision, &f.call, DateTime::UNIX_EPOCH)
        .unwrap();
    let result = ToolResultRecord {
        call_id: f.call.id.clone(),
        output: "raw output".into(),
        is_error: false,
        denied: false,
    };
    f.store
        .finish(ticket, Some(&result), DateTime::UNIX_EPOCH)
        .unwrap();
    let decision_log = fs::read_to_string(f.log(DECISIONS)).unwrap();
    let execution_log = fs::read_to_string(f.log(EXECUTIONS)).unwrap();
    let decision: AuthorityDecisionReceipt = serde_json::from_str(&decision_log).unwrap();
    let executions: Vec<ExecutionReceipt> = execution_log
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(executions.len(), 2);
    assert_eq!(decision.lease_id.as_deref(), Some("lease"));
    assert_eq!(
        executions[0].authority_decision_id.as_deref(),
        Some(decision.decision_id.as_str())
    );
    assert_eq!(executions[0].invocation_id, executions[1].invocation_id);
    assert_eq!(executions[0].input_hash, signing::sha256_hex(b"raw input"));
    assert_eq!(
        executions[1].output_hash.as_deref(),
        Some(signing::sha256_hex(b"raw output").as_str())
    );
    assert_eq!(executions[0].outcome, ExecutionOutcome::Started);
    assert_eq!(executions[1].outcome, ExecutionOutcome::Success);
    assert_eq!(
        executions[1].prev_hash.as_deref(),
        Some(signing::sha256_hex(execution_log.lines().next().unwrap().as_bytes()).as_str())
    );
    assert!(!execution_log.contains("raw input"));
    assert!(!execution_log.contains("raw output"));
    let public = f.store.signer.public_key();
    signing::verify_hex(
        &public,
        &decision.signing_bytes(),
        decision.sig.as_deref().unwrap(),
    )
    .unwrap();
    for receipt in executions {
        signing::verify_hex(
            &public,
            &receipt.signing_bytes(),
            receipt.sig.as_deref().unwrap(),
        )
        .unwrap();
    }
}

#[cfg(unix)]
#[test]
fn refuses_a_forged_prefix_and_a_complete_damaged_tail() {
    let f = Fixture::new();
    f.decide().unwrap();
    f.decide().unwrap();
    let path = f.log(DECISIONS);
    let original = fs::read_to_string(&path).unwrap();
    fs::write(&path, original.replacen("allowed", "forged", 1)).unwrap();
    assert!(f
        .decide()
        .unwrap_err()
        .to_string()
        .contains("invalid receipt signature"));
    fs::write(&path, format!("{original}{{\"broken\":\n")).unwrap();
    assert!(f
        .decide()
        .unwrap_err()
        .to_string()
        .contains("invalid receipt log record"));
}

#[cfg(unix)]
#[test]
fn detects_tail_truncation_and_recovers_a_verified_one_record_lead() {
    use super::super::checkpoint::{Checkpoint, Head};

    let f = Fixture::new();
    f.decide().unwrap();
    f.decide().unwrap();
    let log = f.log(DECISIONS);
    let original = fs::read_to_string(&log).unwrap();
    let first = original.lines().next().unwrap();
    fs::write(&log, format!("{first}\n")).unwrap();
    assert!(f.decide().unwrap_err().to_string().contains("checkpoint"));
    fs::write(&log, original.as_bytes()).unwrap();

    let checkpoint = Checkpoint::for_log(&f.store.state, &log).unwrap();
    checkpoint
        .write(&Head {
            seq: Some(0),
            hash: signing::sha256_hex(first.as_bytes()),
        })
        .unwrap();
    f.decide().unwrap();
    assert_eq!(checkpoint.read().unwrap().unwrap().seq, Some(2));
}

#[cfg(unix)]
#[test]
fn refuses_symlinked_receipt_directory_and_hard_linked_log() {
    let f = Fixture::new();
    let outside = tempfile::tempdir().unwrap();
    let directory = f.root.path().join(".yana-ai");
    std::os::unix::fs::symlink(outside.path(), &directory).unwrap();
    assert!(f.decide().is_err());
    assert!(!outside.path().join(DECISIONS).exists());
    fs::remove_file(&directory).unwrap();
    fs::create_dir(&directory).unwrap();
    let target = outside.path().join("target");
    fs::write(&target, "").unwrap();
    fs::hard_link(&target, directory.join(DECISIONS)).unwrap();
    assert!(f.decide().is_err());
    assert_eq!(fs::read_to_string(&target).unwrap(), "");
}
