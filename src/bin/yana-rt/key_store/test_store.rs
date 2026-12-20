use std::cell::RefCell;
use std::collections::HashMap;

use anyhow::{bail, Result};

use super::KeyStore;

#[derive(Default)]
pub(super) struct Fake {
    pub(super) items: RefCell<HashMap<String, String>>,
    pub(super) changes: RefCell<Vec<String>>,
    pub(super) fail_set: bool,
}

impl Fake {
    pub(super) fn with(account: &str, value: &str) -> Self {
        let fake = Self::default();
        fake.items.borrow_mut().insert(account.into(), value.into());
        fake
    }
}

impl KeyStore for Fake {
    fn get(&self, account: &str) -> Result<Option<String>> {
        Ok(self.items.borrow().get(account).cloned())
    }

    fn set(&self, account: &str, value: &str) -> Result<()> {
        self.changes.borrow_mut().push(format!("set {account}"));
        if self.fail_set {
            bail!("locked");
        }
        self.items.borrow_mut().insert(account.into(), value.into());
        Ok(())
    }

    fn add(&self, account: &str, value: &str) -> Result<bool> {
        let mut items = self.items.borrow_mut();
        if items.contains_key(account) {
            return Ok(false);
        }
        self.changes.borrow_mut().push(format!("add {account}"));
        items.insert(account.into(), value.into());
        Ok(true)
    }

    fn remove(&self, account: &str) -> Result<()> {
        self.changes.borrow_mut().push(format!("remove {account}"));
        self.items.borrow_mut().remove(account);
        Ok(())
    }
}
