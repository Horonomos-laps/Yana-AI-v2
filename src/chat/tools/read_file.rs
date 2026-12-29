//! `read_file`: the model gets the text itself, not the observation around it.

use crate::capability::repo::read_file_observation;
use std::path::Path;

pub fn execute(root: &Path, requested: &str) -> Result<String, String> {
    let observation = read_file_observation(root, requested)?;
    Ok(observation.content)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_comes_back_and_the_project_is_the_limit() {
        let outer = tempfile::tempdir().unwrap();
        let root = outer.path().join("project");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("a.txt"), "hello\n").unwrap();
        std::fs::write(outer.path().join("b.txt"), "outside").unwrap();
        assert_eq!(execute(&root, "a.txt").unwrap(), "hello\n");
        let refused = execute(&root, "../b.txt").unwrap_err();
        assert!(refused.contains("escapes"), "{refused}");
    }
}
