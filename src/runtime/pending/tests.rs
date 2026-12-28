use super::*;
use crate::model::provider::Role;
use crate::runtime::{SessionContext, TurnOrigin};
use serde_json::json;

struct Fixture {
    base: tempfile::TempDir,
    store: PendingStore,
    root: PathBuf,
}

fn fixture() -> Fixture {
    let base = tempfile::tempdir().unwrap();
    let root = base.path().join("project");
    fs::create_dir(&root).unwrap();
    let store = PendingStore::in_trust_store(&base.path().join("trust")).unwrap();
    Fixture { base, store, root }
}

fn turn(root: &Path) -> PausedTurn {
    PausedTurn {
        context: TurnContext::new(
            SessionContext::new("session", root.into()),
            TurnOrigin::Terminal,
            true,
        ),
        provider: "stand-in".into(),
        model: "stand-in".into(),
        system: None,
        messages: vec![ChatMessage::text(Role::User, "please")],
        tool_rounds: 1,
        call: ToolCall {
            id: "call".into(),
            name: "run_command".into(),
            arguments_json: r#"{"command":"ls"}"#.into(),
        },
        shown: json!({"kind": "command", "command": "ls"}),
    }
}

fn at(minutes: i64) -> DateTime<Utc> {
    DateTime::UNIX_EPOCH + Duration::minutes(minutes)
}

impl Fixture {
    fn save(&self) -> PendingApproval {
        self.store
            .save(turn(&self.root), Duration::minutes(10), at(0))
            .unwrap()
    }

    fn files(&self) -> usize {
        fs::read_dir(self.store.folder(&self.root).unwrap())
            .unwrap()
            .count()
    }
}

#[test]
fn a_question_is_answered_once_and_used_once() {
    let fx = fixture();
    let saved = fx.save();
    assert_eq!(
        fx.store.waiting(&fx.root, at(1)).unwrap(),
        (vec![saved.clone()], 0)
    );
    assert!(fx.store.take(&fx.root, &saved.id, at(1)).unwrap().is_none());

    fx.store
        .answer(&fx.root, &saved.id, false, "tam", at(1))
        .unwrap();
    assert!(fx
        .store
        .answer(&fx.root, &saved.id, true, "other", at(1))
        .is_err());
    assert!(fx.store.waiting(&fx.root, at(1)).unwrap().0.is_empty());

    let (taken, answer) = fx.store.take(&fx.root, &saved.id, at(2)).unwrap().unwrap();
    assert_eq!(taken, saved);
    assert_eq!((answer.allow, answer.by.as_str()), (false, "tam"));
    assert!(fx.store.take(&fx.root, &saved.id, at(2)).is_err());
    assert!(fx
        .store
        .answer(&fx.root, &saved.id, true, "tam", at(2))
        .is_err());
    assert_eq!(fx.files(), 0);
}

#[test]
fn only_one_of_many_gets_to_go_on() {
    let fx = fixture();
    let id = fx.save().id;
    fx.store.answer(&fx.root, &id, true, "tam", at(1)).unwrap();
    let won = std::thread::scope(|scope| {
        let tries: Vec<_> = (0..8)
            .map(|_| scope.spawn(|| matches!(fx.store.take(&fx.root, &id, at(1)), Ok(Some(_)))))
            .collect();
        tries
            .into_iter()
            .map(|t| t.join().unwrap())
            .filter(|won| *won)
            .count()
    });
    assert_eq!(won, 1);
}

#[test]
fn time_ends_the_question_and_the_answer() {
    let fx = fixture();
    let (late, unused) = (fx.save().id, fx.save().id);
    assert!(fx
        .store
        .answer(&fx.root, &late, true, "tam", at(10))
        .is_err());
    fx.store
        .answer(&fx.root, &unused, true, "tam", at(9))
        .unwrap();
    assert!(fx.store.take(&fx.root, &unused, at(10)).is_err());
    assert_eq!(fx.store.remove_expired(&fx.root, at(9)).unwrap(), 0);
    assert_eq!(fx.store.remove_expired(&fx.root, at(10)).unwrap(), 1);
    assert_eq!(fx.files(), 0);
    for wait in [Duration::zero(), MAX_WAIT + Duration::seconds(1)] {
        assert!(fx.store.save(turn(&fx.root), wait, at(0)).is_err());
    }
}

#[test]
fn what_a_crash_left_behind_is_removed_too() {
    let fx = fixture();
    let id = fx.save().id;
    fx.store.answer(&fx.root, &id, true, "tam", at(1)).unwrap();
    let folder = fx.store.folder(&fx.root).unwrap();
    fs::rename(question(&folder, &id), folder.join(format!("{id}.taken"))).unwrap();
    assert!(fx.store.take(&fx.root, &id, at(2)).is_err());
    assert_eq!(fx.store.remove_expired(&fx.root, at(10)).unwrap(), 1);
    assert_eq!(fx.files(), 0);
}

#[test]
fn what_no_person_can_decide_on_is_not_kept() {
    let fx = fixture();
    let save = |turn| fx.store.save(turn, Duration::minutes(1), at(0));
    for shown in [json!({"error": "no such file"}), Value::Null] {
        assert!(save(PausedTurn {
            shown,
            ..turn(&fx.root)
        })
        .is_err());
    }
    let mut agent = turn(&fx.root);
    agent.context = agent.context.for_subagent("helper");
    assert!(save(agent).is_err());
}

#[test]
fn an_id_cannot_lead_anywhere_and_a_damaged_question_is_counted() {
    let fx = fixture();
    let id = fx.save().id;
    for bad in ["", "..", "../../x", &id.to_uppercase(), &format!("{id}0")] {
        assert!(fx.store.get(&fx.root, bad).is_err(), "{bad}");
        assert!(fx.store.take(&fx.root, bad, at(1)).is_err(), "{bad}");
    }
    fs::write(question(&fx.store.folder(&fx.root).unwrap(), &id), "{").unwrap();
    assert_eq!(fx.store.waiting(&fx.root, at(1)).unwrap(), (Vec::new(), 1));
}

#[test]
fn a_question_of_another_project_does_not_count_here() {
    let fx = fixture();
    let id = fx.save().id;
    let other = fx.base.path().join("other");
    fs::create_dir(&other).unwrap();
    assert!(fx.store.get(&other, &id).is_err());
    let (from, to) = (
        fx.store.folder(&fx.root).unwrap(),
        fx.store.folder(&other).unwrap(),
    );
    fs::create_dir(&to).unwrap();
    fs::copy(question(&from, &id), question(&to, &id)).unwrap();
    let error = fx.store.get(&other, &id).unwrap_err().to_string();
    assert!(error.contains("belongs to something else"), "{error}");
}

#[cfg(unix)]
#[test]
fn only_the_owner_can_read_it_and_it_is_never_in_the_project() {
    use std::os::unix::fs::PermissionsExt;
    let fx = fixture();
    let id = fx.save().id;
    let folder = fx.store.folder(&fx.root).unwrap();
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(
        (mode(&folder), mode(&question(&folder, &id))),
        (0o700, 0o600)
    );
    let inside = PendingStore::in_trust_store(&fx.root.join("trust")).unwrap();
    assert!(inside
        .save(turn(&fx.root), Duration::minutes(1), at(0))
        .is_err());
}
