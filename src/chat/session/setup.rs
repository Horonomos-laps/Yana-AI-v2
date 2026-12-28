//! What a client decides before a conversation starts.

use crate::model::credential_pool::Secret;
use crate::model::provider::ChatProvider;
use crate::runtime::receipt::ReceiptStore;
use crate::runtime::{HaltStore, LevelStore};
use std::path::PathBuf;
use std::sync::Arc;

pub struct Setup {
    pub root: PathBuf,
    pub session_id: String,
    pub provider: Arc<dyn ChatProvider>,
    pub model: String,
    pub api_key: Option<Secret>,
    /// The model may look, and nothing that changes something exists.
    pub plan_mode: bool,
    /// Only true when someone is at the client who can see a question and answer it. Without a
    /// person, every call that needs approval is refused and the model is told.
    pub person_present: bool,
    /// Whether the conversation is saved in the project.
    pub keep: bool,
    pub halts: HaltStore,
    /// How much may be done without asking. With `None` every such call is asked about, and
    /// answers the person asked to remember are not looked up.
    pub levels: Option<LevelStore>,
    pub receipts: ReceiptStore,
}
