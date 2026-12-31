//! Alone in its binary: the current folder is the whole process's.

use gitgud_core::repo;
use gitgud_core::testing::TestRepo;

#[test]
fn a_status_kept_over_an_undone_commit_doesnt_depend_on_the_current_folder() {
    let repo = TestRepo::init();
    repo.write("a.txt", "1\n")
        .write("sub/b.txt", "1\n")
        .commit_all("init");
    repo.write("a.txt", "2\n")
        .write("sub/b.txt", "2\n")
        .commit_all("next");
    let started_in = std::env::current_dir().unwrap();
    std::env::set_current_dir(repo.path().join("sub")).unwrap();

    let opened = repo::open(repo.path()).unwrap();
    let mut entries = opened.status().unwrap().entries;
    repo.git(&["reset", "-q", "--soft", "HEAD~"]);
    let restaged = opened.restage_entries(&mut entries);
    std::env::set_current_dir(started_in).unwrap();

    restaged.unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries, repo.cli_status());
}
