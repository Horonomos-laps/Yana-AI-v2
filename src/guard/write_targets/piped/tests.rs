use super::super::write_targets;
use super::super::Below;

fn places(command: &str) -> Vec<(String, Below)> {
    let found = write_targets(command).unwrap();
    let places = found.into_iter().flat_map(|target| target.places);
    places.map(|place| (place.path, place.below)).collect()
}

fn reaches(command: &str, path: &str) -> bool {
    places(command).iter().any(|(place, _)| place == path)
}

#[test]
fn xargs_gives_the_words_of_the_whole_pipeline() {
    assert!(reaches("echo f | xargs rm", "f"));
    assert!(reaches("echo f | sort | uniq | xargs -0 rm", "f"));
    assert!(reaches("echo f |\n xargs rm", "f"));
    assert!(reaches("printf 'a\\nf\\n' | xargs rm", "f"));
    assert!(!reaches("echo f; ls | xargs rm", "f"));
    assert!(!reaches("echo f || ls | xargs rm", "f"));
    assert!(!reaches("echo f | cat; xargs rm", "f"));
}

#[test]
fn the_placeholder_is_replaced_where_it_stands() {
    assert!(reaches("echo f | xargs -I{} cp a {}", "f"));
    assert!(reaches("echo f | xargs -I % mv a d/%", "d/f"));
    assert!(!reaches("echo f | xargs -I{} cp {} g", "f"));
}

#[test]
fn a_search_pattern_is_not_a_path_and_guesses_are_not_counted() {
    assert!(!reaches("grep -l word f | xargs rm", "word"));
    assert!(reaches("grep -l word f | xargs rm", "f"));
    let found = write_targets("find . -name x | xargs rm -r").unwrap();
    assert!(found.iter().all(|target| target.counted.is_none()));
    let all = places("find . -name x | xargs rm -r");
    assert!(all.contains(&("./**/x".to_string(), Below::Some)));
    assert!(
        places("cat f | xargs rm").is_empty(),
        "content is not a name"
    );
    assert!(places("grep -o word f | xargs rm").is_empty());
}
