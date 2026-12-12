use docdexd::diff::{collect_git_diff, DiffLineRange, DiffRequest, DiffScope};
use std::error::Error;
use std::fs;
use std::path::Path;
use std::process::Command;
use tempfile::TempDir;

fn git_available() -> bool {
    Command::new("git")
        .arg("--version")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

fn run_git(repo_root: &Path, args: &[&str]) -> Result<(), Box<dyn Error>> {
    let status = Command::new("git")
        .current_dir(repo_root)
        .args(args)
        .status()?;
    if !status.success() {
        return Err(format!("git {:?} failed", args).into());
    }
    Ok(())
}

fn init_repo(repo_root: &Path) -> Result<(), Box<dyn Error>> {
    run_git(repo_root, &["init"])?;
    run_git(repo_root, &["config", "user.email", "test@example.com"])?;
    run_git(repo_root, &["config", "user.name", "Docdex Test"])?;
    run_git(repo_root, &["config", "commit.gpgSign", "false"])?;
    Ok(())
}

#[test]
fn roots_and_new_line_ranges_survive_all_git_scopes() -> Result<(), Box<dyn Error>> {
    if !git_available() {
        eprintln!("skipping diff test: git not available");
        return Ok(());
    }
    let repo = TempDir::new()?;
    let root = repo.path();
    init_repo(root)?;
    run_git(root, &["config", "diff.noprefix", "true"])?;
    run_git(root, &["config", "diff.renames", "false"])?;
    run_git(root, &["config", "diff.interHunkContext", "1"])?;
    fs::create_dir(root.join("a"))?;
    fs::create_dir(root.join("b"))?;
    fs::write(root.join("a/x.ts"), "one\ntwo\nthree\n")?;
    fs::write(root.join("b/fișier nou.ts"), "text\n")?;
    fs::write(root.join("deleted.ts"), "removed\n")?;
    fs::write(root.join("empty.ts"), "")?;
    fs::write(root.join("image.bin"), b"\0old")?;
    fs::write(root.join("before.ts"), "alpha\nbeta\ngamma\ndelta\n")?;
    fs::write(root.join("old name.ts"), "unchanged\n")?;
    run_git(root, &["add", "-A"])?;
    run_git(root, &["commit", "-m", "baseline"])?;
    assert!(collect_git_diff(root, &DiffRequest::working_tree())?.is_empty());

    fs::write(root.join("a/x.ts"), "++ b/deleted.ts\ntwo\nchanged\n")?;
    fs::write(root.join("b/fișier nou.ts"), "text\nadded\n")?;
    fs::remove_file(root.join("deleted.ts"))?;
    fs::remove_file(root.join("empty.ts"))?;
    fs::write(root.join("image.bin"), b"\0new")?;
    fs::rename(root.join("before.ts"), root.join("after.ts"))?;
    fs::write(root.join("after.ts"), "alpha\nbeta\ngamma\nchanged\n")?;
    fs::rename(root.join("old name.ts"), root.join("new name.ts"))?;
    // Let Git see the destination before staging its contents.
    run_git(root, &["add", "-N", "new name.ts", "after.ts"])?;

    let check = |request: DiffRequest| -> Result<(), Box<dyn Error>> {
        let changes = collect_git_diff(root, &request)?;
        let actual: Vec<_> = changes
            .iter()
            .map(|c| (c.path.as_str(), c.ranges.clone()))
            .collect();
        let line = |n| DiffLineRange { start: n, end: n };
        assert_eq!(
            actual,
            vec![
                ("a/x.ts", vec![line(1), line(3)]),
                ("after.ts", vec![line(4)]),
                ("b/fișier nou.ts", vec![line(2)]),
                ("before.ts", vec![]),
                ("deleted.ts", vec![]),
                ("empty.ts", vec![]),
                ("image.bin", vec![]),
                ("new name.ts", vec![]),
                ("old name.ts", vec![]),
            ],
            "{:?}",
            request.scope
        );
        Ok(())
    };
    fs::write(root.join("untracked.ts"), "untracked\n")?;
    check(DiffRequest::working_tree())?;
    fs::remove_file(root.join("untracked.ts"))?;
    run_git(root, &["add", "-A"])?;
    check(DiffRequest::staged())?;
    run_git(root, &["commit", "-m", "changes"])?;
    check(DiffRequest::range("HEAD~1", "HEAD"))
}

#[test]
fn collect_git_diff_supports_scopes_and_paths() -> Result<(), Box<dyn Error>> {
    if !git_available() {
        eprintln!("skipping diff test: git not available");
        return Ok(());
    }

    let repo = TempDir::new()?;
    let repo_root = repo.path();
    init_repo(repo_root)?;

    let file_path = repo_root.join("file.txt");
    fs::write(&file_path, "one\ntwo\nthree\n")?;
    run_git(repo_root, &["add", "file.txt"])?;
    run_git(repo_root, &["commit", "-m", "initial"])?;

    fs::write(&file_path, "one\ntwo changed\nthree\n")?;

    let working_changes = collect_git_diff(
        repo_root,
        &DiffRequest::working_tree().with_paths(vec![Path::new("file.txt").into()]),
    )?;
    assert_eq!(working_changes.len(), 1);
    assert_eq!(working_changes[0].path, "file.txt");
    assert_eq!(working_changes[0].ranges.len(), 1);
    assert_eq!(working_changes[0].ranges[0].start, 2);
    assert_eq!(working_changes[0].ranges[0].end, 2);

    run_git(repo_root, &["add", "file.txt"])?;
    let staged_changes = collect_git_diff(repo_root, &DiffRequest::staged())?;
    assert_eq!(staged_changes.len(), 1);
    assert_eq!(staged_changes[0].path, "file.txt");

    run_git(repo_root, &["commit", "-m", "update"])?;
    let range_changes = collect_git_diff(
        repo_root,
        &DiffRequest {
            scope: DiffScope::Range {
                base: "HEAD~1".to_string(),
                head: "HEAD".to_string(),
            },
            paths: Vec::new(),
        },
    )?;
    assert_eq!(range_changes.len(), 1);
    assert_eq!(range_changes[0].path, "file.txt");

    Ok(())
}
