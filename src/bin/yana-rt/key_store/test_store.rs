use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use anyhow::{bail, Result};

use super::KeyStore;

#[derive(Default)]
pub(super) struct Fake {
    pub(super) items: RefCell<HashMap<String, Vec<u8>>>,
    pub(super) changes: RefCell<Vec<String>>,
    pub(super) reads: Cell<usize>,
    pub(super) unavailable: bool,
    pub(super) fail_get: bool,
    pub(super) fail_set: bool,
    pub(super) fail_next_set: Cell<bool>,
    pub(super) fail_add: bool,
    pub(super) fail_remove: bool,
    pub(super) before_remove: Option<Box<dyn Fn()>>,
}

impl Fake {
    pub(super) fn with(account: &str, value: &str) -> Self {
        Self::with_bytes(account, value.as_bytes())
    }

    pub(super) fn with_bytes(account: &str, value: &[u8]) -> Self {
        let fake = Self::default();
        fake.items.borrow_mut().insert(account.into(), value.into());
        fake
    }

    pub(super) fn has_key(&self, account: &str, expected: &[u8]) -> bool {
        self.items.borrow().get(account).map(Vec::as_slice) == Some(expected)
    }
}

impl KeyStore for Fake {
    fn check_write_support(&self) -> Result<()> {
        if self.unavailable {
            bail!("storing keys is only available on macOS");
        }
        Ok(())
    }

    fn get(&self, account: &str) -> Result<Option<Vec<u8>>> {
        self.reads.set(self.reads.get() + 1);
        if self.fail_get {
            bail!("read blocked");
        }
        Ok(self.items.borrow().get(account).cloned())
    }

    fn set(&self, account: &str, value: &[u8]) -> Result<()> {
        self.changes.borrow_mut().push(format!("set {account}"));
        if self.fail_set || self.fail_next_set.replace(false) {
            bail!("save blocked");
        }
        self.items.borrow_mut().insert(account.into(), value.into());
        Ok(())
    }

    fn add(&self, account: &str, value: &str) -> Result<bool> {
        if self.fail_add {
            bail!("add blocked");
        }
        let mut items = self.items.borrow_mut();
        if items.contains_key(account) {
            return Ok(false);
        }
        self.changes.borrow_mut().push(format!("add {account}"));
        items.insert(account.into(), value.as_bytes().into());
        Ok(true)
    }

    fn remove(&self, account: &str) -> Result<()> {
        self.changes.borrow_mut().push(format!("remove {account}"));
        if let Some(before_remove) = &self.before_remove {
            before_remove();
        }
        if self.fail_remove {
            bail!("delete blocked");
        }
        self.items.borrow_mut().remove(account);
        Ok(())
    }
}
