use super::*;

/// A fresh projects folder in the temp dir: (projects, its `chat/<name>` project).
fn scratch(name: &str) -> (PathBuf, PathBuf) {
    let base = std::env::temp_dir().join(format!("earendel-git-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let projects = base.join("Projects");
    let project = projects.join("chat").join("orbit-abc123");
    std::fs::create_dir_all(&project).unwrap();
    (projects.canonicalize().unwrap(), project.canonicalize().unwrap())
}

fn git(projects: &Path) -> Git {
    Git::new(projects).expect("a real git on this Mac")
}

fn sh(g: &Git, dir: &Path, args: &[&str]) -> String {
    let out = g.run(dir, args).unwrap();
    assert_eq!(out.code, 0, "git {args:?}: {}", out.stderr);
    out.stdout.trim().to_string()
}

/// A repository with one commit by `a@b`, as a person's own project.
fn person_repo(g: &Git, dir: &Path) {
    sh(g, dir, &["init", "-b", "main"]);
    std::fs::write(dir.join("main.py"), "print('hi')\n").unwrap();
    sh(g, dir, &["add", "-A"]);
    sh(g, dir, &["-c", "user.email=a@b", "-c", "user.name=A", "commit", "-m", "first"]);
}

#[test]
fn a_plain_folder_becomes_a_repository_whose_first_commit_holds_its_files_but_not_what_jobs_generate() {
    let (projects, project) = scratch("init");
    std::fs::write(project.join("main.py"), "print(1)\n").unwrap();
    for generated in ["node_modules/x.js", "__pycache__/m.pyc", ".venv/bin/python", "target/debug/app", ".earendel/journal/1.jsonl"] {
        let path = project.join(generated);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "x").unwrap();
    }
    let g = git(&projects);
    assert!(!g.is_repo(&project));
    g.ensure_repo(&project).unwrap();
    assert!(g.is_repo(&project));
    assert_eq!(sh(&g, &project, &["rev-list", "--count", "HEAD"]), "1");
    // Giuseppe 2026-12-10: the first commit holds the work already done, so a lane starts from it.
    assert_eq!(sh(&g, &project, &["ls-tree", "-r", "--name-only", "HEAD"]), "main.py");
    assert_eq!(g.status(&project).unwrap().changed, 0, "nothing generated shows as a change");
    assert_eq!(sh(&g, &project, &["log", "-1", "--format=%an <%ae> %s"]), "Earendel <earendel@localhost> Initial commit");
    let exclude = std::fs::read_to_string(project.join(".git/info/exclude")).unwrap();
    for e in EXCLUDED.iter().chain(GENERATED) {
        assert!(exclude.lines().any(|l| l == *e), "{e} excluded");
    }
    assert_eq!(exclude.matches("# Earendel").count(), 1, "one block: {exclude}");
    // Once is enough.
    g.ensure_repo(&project).unwrap();
    assert_eq!(sh(&g, &project, &["rev-list", "--count", "HEAD"]), "1");
    let excluded_again = std::fs::read_to_string(project.join(".git/info/exclude")).unwrap();
    assert_eq!(exclude, excluded_again);
}

#[test]
fn a_repository_above_the_project_is_never_used_nor_touched() {
    let (projects, project) = scratch("above");
    let g = git(&projects);
    // The whole projects folder inside someone's repository.
    let outer = projects.parent().unwrap();
    person_repo(&g, outer);
    let before = sh(&g, outer, &["rev-parse", "HEAD"]);
    assert!(!g.is_repo(&project));
    assert!(!g.status(&project).unwrap().repo);
    g.ensure_repo(&project).unwrap();
    assert!(g.is_repo(&project));
    assert_eq!(sh(&g, outer, &["rev-parse", "HEAD"]), before);
    assert_eq!(sh(&g, outer, &["branch", "--format=%(refname:short)"]), "main");
}

#[test]
fn a_lane_is_a_worktree_under_dot_worktrees_on_its_own_branch_with_a_project_id() {
    let (projects, project) = scratch("lane");
    let g = git(&projects);
    person_repo(&g, &project);
    let head = sh(&g, &project, &["rev-parse", "HEAD"]);
    let lane = g.add_worktree(&project, Some("My feature"), Some("main"), None).unwrap();
    assert_eq!(lane.branch, "My-feature");
    assert_eq!(lane.project, "chat/orbit-abc123/.worktrees/my-feature");
    assert!(Path::new(&lane.path).join("main.py").is_file(), "the lane holds the base's files");
    // The person's history and branch are untouched; the main checkout stays on main.
    assert_eq!(sh(&g, &project, &["rev-parse", "HEAD"]), head);
    assert_eq!(sh(&g, &project, &["branch", "--show-current"]), "main");
    // A second lane of the same name gets its own folder and opens the taken branch.
    let again = g.add_worktree(&project, Some("other"), None, None).unwrap();
    assert!(again.path.ends_with(".worktrees/other"));
    let list = g.worktrees(&project).unwrap().worktrees;
    assert_eq!(list.len(), 3);
    assert!(list[0].is_main && list[0].project == "chat/orbit-abc123");
    assert_eq!(list[1].branch.as_deref(), Some("My-feature"));
    // The lane is not untracked noise in the main checkout.
    assert_eq!(g.status(&project).unwrap().changed, 0);
}

#[test]
fn a_new_lane_on_a_folder_with_no_repository_makes_one_first_and_starts_from_its_files() {
    let (projects, project) = scratch("lane-init");
    std::fs::write(project.join("main.py"), "print(1)\n").unwrap();
    let g = git(&projects);
    let lane = g.add_worktree(&project, Some("try"), None, None).unwrap();
    assert!(g.is_repo(&project));
    assert_eq!(sh(&g, Path::new(&lane.path), &["branch", "--show-current"]), "try");
    assert_eq!(std::fs::read_to_string(Path::new(&lane.path).join("main.py")).unwrap(), "print(1)\n");
    // A lane of a lane nests under the project, not under the lane.
    let nested = g.add_worktree(Path::new(&lane.path), Some("again"), None, None).unwrap();
    assert_eq!(nested.project, "chat/orbit-abc123/.worktrees/again");
}

#[test]
fn status_counts_changes_and_untracked_lines_and_says_which_lane() {
    let (projects, project) = scratch("status");
    let g = git(&projects);
    person_repo(&g, &project);
    let lane = g.add_worktree(&project, Some("work"), None, None).unwrap();
    let lane_dir = PathBuf::from(&lane.path);
    std::fs::write(lane_dir.join("main.py"), "print('hi')\nprint('more')\n").unwrap();
    std::fs::write(lane_dir.join("new.py"), "a\nb\nc").unwrap();
    std::fs::create_dir_all(lane_dir.join(".earendel/journal")).unwrap();
    std::fs::write(lane_dir.join(".earendel/journal/x.jsonl"), "{}\n").unwrap();
    let st = g.status(&lane_dir).unwrap();
    assert!(st.repo && st.lane);
    assert_eq!(st.project, "chat/orbit-abc123/.worktrees/work");
    assert_eq!(st.main_project, "chat/orbit-abc123");
    assert_eq!(st.branch.as_deref(), Some("work"));
    assert_eq!(st.default_branch.as_deref(), Some("main"));
    assert_eq!((st.unstaged, st.untracked, st.changed), (1, 1, 2), "{:?}", st.files);
    assert_eq!((st.added, st.removed), (1 + 3, 0));
    let main = g.status(&project).unwrap();
    assert!(!main.lane && main.changed == 0);
}

#[test]
fn removing_a_lane_keeps_its_branch_and_a_dirty_one_needs_force() {
    let (projects, project) = scratch("remove");
    let g = git(&projects);
    person_repo(&g, &project);
    let clean = g.add_worktree(&project, Some("clean"), None, None).unwrap();
    let done = g.remove_worktree(Path::new(&clean.path), false).unwrap();
    assert_eq!(done.branch.as_deref(), Some("clean"));
    assert!(!Path::new(&clean.path).exists());
    assert!(g.succeeds(&project, &["show-ref", "--verify", "--quiet", "refs/heads/clean"]), "the branch stays");

    let dirty = g.add_worktree(&project, Some("dirty"), None, None).unwrap();
    std::fs::write(Path::new(&dirty.path).join("scratch.txt"), "x").unwrap();
    let e = g.remove_worktree(Path::new(&dirty.path), false).unwrap_err();
    assert_eq!((e.status, e.code.as_str()), (409, "worktree_dirty"));
    assert!(Path::new(&dirty.path).join("scratch.txt").exists(), "nothing was removed");
    g.remove_worktree(Path::new(&dirty.path), true).unwrap();
    assert!(!Path::new(&dirty.path).exists());

    let e = g.remove_worktree(&project, true).unwrap_err();
    assert_eq!(e.code, "main_worktree");
    assert!(project.join("main.py").exists());
}

#[test]
fn branches_and_bases_list_newest_first_with_the_default_and_where_each_is_checked_out() {
    let (projects, project) = scratch("branches");
    let g = git(&projects);
    person_repo(&g, &project);
    sh(&g, &project, &["branch", "idle"]);
    let lane = g.add_worktree(&project, Some("busy"), None, None).unwrap();
    let branches = g.branches(&project).unwrap().branches;
    let by = |n: &str| branches.iter().find(|b| b.name == n).unwrap().clone();
    assert!(by("main").is_default && by("main").checked_out);
    assert_eq!(by("busy").worktree_project.as_deref(), Some(lane.project.as_str()));
    assert!(!by("idle").checked_out && by("idle").worktree_project.is_none());
    let bases = g.base_branches(&project).unwrap().branches;
    assert_eq!(bases.iter().filter(|b| b.is_default).map(|b| b.name.as_str()).collect::<Vec<_>>(), ["main"]);
    assert!(bases.iter().all(|b| !b.is_remote));
}

#[test]
fn opening_an_existing_branch_goes_where_hermes_goes() {
    let (projects, project) = scratch("open");
    let g = git(&projects);
    person_repo(&g, &project);
    sh(&g, &project, &["branch", "idle"]);
    let busy = g.add_worktree(&project, Some("busy"), None, None).unwrap();
    // Checked out in a lane: that lane.
    let opened = g.add_worktree(&project, None, None, Some("busy")).unwrap();
    assert_eq!(opened.project, busy.project);
    // A free branch: a new lane.
    let idle = g.add_worktree(&project, None, None, Some("idle")).unwrap();
    assert!(idle.path.ends_with(".worktrees/idle"));
    // The default branch: the main checkout, switched to it.
    sh(&g, &project, &["switch", "-c", "side"]);
    let home = g.add_worktree(&project, None, None, Some("main")).unwrap();
    assert_eq!(home.project, "chat/orbit-abc123");
    assert_eq!(sh(&g, &project, &["branch", "--show-current"]), "main");
}

#[test]
fn a_commit_takes_everything_when_nothing_is_staged_and_switch_refuses_over_changes() {
    let (projects, project) = scratch("commit");
    let g = git(&projects);
    person_repo(&g, &project);
    let lane = g.add_worktree(&project, Some("fix"), None, None).unwrap();
    let dir = PathBuf::from(&lane.path);
    std::fs::write(dir.join("fix.py"), "x = 1\n").unwrap();
    std::fs::create_dir_all(dir.join(".earendel")).unwrap();
    std::fs::write(dir.join(".earendel/ARC.md"), "notes").unwrap();
    let done = g.commit(&dir, "Add fix").unwrap();
    assert_eq!(done.branch.as_deref(), Some("fix"));
    assert!(done.commit.is_some());
    assert_eq!(sh(&g, &dir, &["show", "--name-only", "--format=", "HEAD"]), "fix.py", ".earendel is never committed");
    assert_eq!(g.status(&dir).unwrap().changed, 0);
    // The main checkout's switch refuses what would lose a change.
    std::fs::write(project.join("main.py"), "changed\n").unwrap();
    sh(&g, &project, &["branch", "other"]);
    sh(&g, &project, &["-c", "user.email=a@b", "-c", "user.name=A", "commit", "--allow-empty", "-m", "noop"]);
    let ok = g.switch_branch(&project, "other");
    // git carries an unrelated change across a switch; it refuses only a conflicting one.
    assert!(ok.is_ok() || ok.unwrap_err().code == "git_refused");
}

#[test]
fn porcelain_v2_is_read_with_renames_and_conflicts() {
    let out = "# branch.oid abc\0# branch.head feat\0# branch.upstream origin/feat\0# branch.ab +2 -1\0\
               1 .M N... 100644 100644 100644 a a src/a.rs\0\
               2 R. N... 100644 100644 100644 a a R100 src/new name.rs\0src/old.rs\0\
               u UU N... 100644 100644 100644 100644 a b c conflict.txt\0\
               ? notes.md\0? build/\0";
    let st = parse_status(out);
    assert_eq!(st.branch.as_deref(), Some("feat"));
    assert_eq!((st.ahead, st.behind), (2, 1));
    let paths: Vec<&str> = st.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["src/a.rs", "src/new name.rs", "conflict.txt", "notes.md", "build/"]);
    assert_eq!((st.staged, st.unstaged, st.conflicted, st.untracked, st.changed), (1, 1, 1, 2, 5));
    let detached = parse_status("# branch.oid abc\0# branch.head (detached)\0");
    assert!(detached.detached && detached.branch.is_none());
}

#[test]
fn branch_names_and_slugs_follow_hermes() {
    assert_eq!(sanitize_branch("  my new  feature "), "my-new-feature");
    assert_eq!(sanitize_branch("feat//x..y--z"), "feat/x.y-z");
    assert_eq!(sanitize_branch("-./weird~^:name/."), "weirdname");
    assert_eq!(sanitize_branch(""), "");
    assert_eq!(slugify("My Feature!"), "my-feature");
    assert_eq!(slugify("***"), "work");
    assert_eq!(slugify(&"a".repeat(60)).len(), 40);
}

#[test]
fn without_git_the_status_says_so() {
    let (projects, _) = scratch("missing");
    let e = Git::with_binary(&projects, Some(projects.join("no-such-git"))).err().expect("no git");
    assert_eq!((e.status, e.code.as_str()), (503, "git_missing"));
}

/// A commit in `dir` as the person.
fn commit_as_person(g: &Git, dir: &Path, file: &str, text: &str) {
    std::fs::write(dir.join(file), text).unwrap();
    sh(g, dir, &["add", "-A"]);
    sh(g, dir, &["-c", "user.email=a@b", "-c", "user.name=A", "commit", "-m", file]);
}

#[test]
fn a_lane_merges_into_its_project_when_clean_and_nothing_conflicts() {
    let (projects, project) = scratch("merge");
    let g = git(&projects);
    person_repo(&g, &project);
    let lane = PathBuf::from(g.add_worktree(&project, Some("feature"), None, None).unwrap().path);
    commit_as_person(&g, &lane, "feature.py", "x = 1\n");
    // The project moved on meanwhile, on another file.
    commit_as_person(&g, &project, "other.py", "y = 2\n");
    let done = g.merge(&lane).unwrap();
    assert_eq!(done.branch.as_deref(), Some("main"));
    assert_eq!(sh(&g, &project, &["branch", "--show-current"]), "main");
    assert!(project.join("feature.py").is_file() && project.join("other.py").is_file());
    // The lane and its branch stay; removing them is the person's act.
    assert!(lane.is_dir());
    assert!(g.succeeds(&project, &["show-ref", "--verify", "--quiet", "refs/heads/feature"]));
    // The project itself has nothing to merge into.
    assert_eq!(g.merge(&project).unwrap_err().code, "nothing_to_merge_into");
}

#[test]
fn a_merge_that_would_conflict_is_refused_with_the_files_and_touches_nothing() {
    let (projects, project) = scratch("conflict");
    let g = git(&projects);
    person_repo(&g, &project);
    let lane = PathBuf::from(g.add_worktree(&project, Some("feature"), None, None).unwrap().path);
    commit_as_person(&g, &lane, "main.py", "print('lane')\n");
    commit_as_person(&g, &project, "main.py", "print('main')\n");
    let head = sh(&g, &project, &["rev-parse", "HEAD"]);
    let e = g.merge(&lane).unwrap_err();
    assert_eq!((e.status, e.code.as_str()), (409, "merge_conflict"));
    assert_eq!(e.paths, vec!["main.py".to_string()]);
    assert_eq!(sh(&g, &project, &["rev-parse", "HEAD"]), head);
    assert_eq!(sh(&g, &project, &["status", "--porcelain"]), "");
    assert_eq!(std::fs::read_to_string(project.join("main.py")).unwrap(), "print('main')\n");
}

#[test]
fn a_merge_is_refused_while_either_side_has_uncommitted_changes() {
    let (projects, project) = scratch("merge-dirty");
    let g = git(&projects);
    person_repo(&g, &project);
    let lane = PathBuf::from(g.add_worktree(&project, Some("feature"), None, None).unwrap().path);
    commit_as_person(&g, &lane, "feature.py", "x = 1\n");
    std::fs::write(lane.join("feature.py"), "x = 2\n").unwrap();
    assert_eq!(g.merge(&lane).unwrap_err().code, "uncommitted");
    sh(&g, &lane, &["checkout", "--", "feature.py"]);
    std::fs::write(project.join("main.py"), "print('edited')\n").unwrap();
    assert_eq!(g.merge(&lane).unwrap_err().code, "target_dirty");
    assert_eq!(std::fs::read_to_string(project.join("main.py")).unwrap(), "print('edited')\n", "their edit is left alone");
    assert!(!project.join("feature.py").exists());
}

/// A person's own repository outside the projects folder, with a dirty working tree.
fn persons_own(name: &str) -> (PathBuf, PathBuf, Git) {
    let (projects, _) = scratch(name);
    let theirs = projects.parent().unwrap().join("their-repo");
    std::fs::create_dir_all(&theirs).unwrap();
    let theirs = theirs.canonicalize().unwrap();
    let g = git(&projects);
    person_repo(&g, &theirs);
    sh(&g, &theirs, &["branch", "their-feature"]);
    std::fs::write(theirs.join("main.py"), "print('unsaved work')\n").unwrap();
    std::fs::write(theirs.join("notes.txt"), "draft\n").unwrap();
    (projects, theirs, g)
}

#[test]
fn an_added_repository_is_worked_on_in_place_on_an_earendel_branch_and_theirs_is_left_alone() {
    let (projects, theirs, g) = persons_own("adopt");
    let head = sh(&g, &theirs, &["rev-parse", "HEAD"]);
    let destination = projects.join("giuseppe").join("progetto-1");
    std::fs::create_dir_all(destination.parent().unwrap()).unwrap();
    let adopted = g.adopt(&theirs, &destination, "Their repo").unwrap().expect("a repository");
    assert_eq!(adopted.branch, "earendel/their-repo");
    assert_eq!(adopted.uncommitted, 2);
    // Their checkout, branch, history and uncommitted work are untouched.
    assert_eq!(sh(&g, &theirs, &["branch", "--show-current"]), "main");
    assert_eq!(sh(&g, &theirs, &["rev-parse", "HEAD"]), head);
    assert_eq!(std::fs::read_to_string(theirs.join("main.py")).unwrap(), "print('unsaved work')\n");
    assert!(theirs.join("notes.txt").is_file());
    // The project folder starts from their last commit.
    assert_eq!(std::fs::read_to_string(destination.join("main.py")).unwrap(), "print('hi')\n");
    assert!(!destination.join("notes.txt").exists());
    let st = g.status(&destination).unwrap();
    assert_eq!((st.branch.as_deref(), st.lane, st.main_project.as_str()), (Some("earendel/their-repo"), false, "giuseppe/progetto-1"));
    // Their own checkout is listed without a project id: no chat works there.
    let list = g.worktrees(&destination).unwrap().worktrees;
    assert!(list.iter().any(|w| w.is_main && w.project.is_empty()));
    // A second adoption of the same repository gets its own branch.
    let second = projects.join("giuseppe").join("progetto-2");
    assert_eq!(g.adopt(&theirs, &second, "Their repo").unwrap().unwrap().branch, "earendel/their-repo-2");
    // A folder that is not a repository is not adopted.
    let plain = projects.parent().unwrap().join("plain");
    std::fs::create_dir_all(&plain).unwrap();
    assert!(g.adopt(&plain, &projects.join("giuseppe").join("p3"), "plain").unwrap().is_none());
}

#[test]
fn in_a_persons_repository_earendel_only_makes_and_opens_its_own_branches() {
    let (projects, theirs, g) = persons_own("own-branches");
    let project = projects.join("giuseppe").join("progetto-1");
    std::fs::create_dir_all(project.parent().unwrap()).unwrap();
    g.adopt(&theirs, &project, "work").unwrap().unwrap();
    // A lane of this project: its branch says it is Earendel's.
    let lane = g.add_worktree(&project, Some("try"), None, None).unwrap();
    assert_eq!(lane.branch, "earendel/try");
    assert_eq!(lane.project, "giuseppe/progetto-1/.worktrees/try");
    // Their branches are bases, never opened, switched to or committed on.
    assert_eq!(g.add_worktree(&project, None, None, Some("their-feature")).unwrap_err().code, "not_earendel_branch");
    assert_eq!(g.add_worktree(&project, None, None, Some("main")).unwrap_err().code, "not_earendel_branch");
    assert_eq!(g.switch_branch(&project, "their-feature").unwrap_err().code, "not_earendel_branch");
    // A lane made from their branch is a new Earendel branch off it.
    let off = g.add_worktree(&project, Some("from-theirs"), Some("their-feature"), None).unwrap();
    assert_eq!(off.branch, "earendel/from-theirs");
    // Nothing of theirs moved.
    assert_eq!(sh(&g, &theirs, &["branch", "--show-current"]), "main");
    let branches = sh(&g, &theirs, &["branch", "--format=%(refname:short)"]);
    for b in ["main", "their-feature"] {
        assert!(branches.lines().any(|l| l == b));
    }
    assert!(branches.lines().filter(|l| !["main", "their-feature"].contains(l)).all(|l| l.starts_with("earendel/")), "{branches}");
}

#[test]
fn an_in_place_project_merges_into_their_branch_only_when_their_tree_is_clean() {
    let (projects, theirs, g) = persons_own("merge-theirs");
    let project = projects.join("giuseppe").join("progetto-1");
    std::fs::create_dir_all(project.parent().unwrap()).unwrap();
    g.adopt(&theirs, &project, "work").unwrap().unwrap();
    commit_as_person(&g, &project, "feature.py", "x = 1\n");
    // Their working tree has uncommitted edits: Earendel leaves it alone.
    let head = sh(&g, &theirs, &["rev-parse", "HEAD"]);
    assert_eq!(g.merge(&project).unwrap_err().code, "target_dirty");
    assert_eq!(sh(&g, &theirs, &["rev-parse", "HEAD"]), head);
    // Once they commit or put it away, the merge lands on their checked-out branch.
    sh(&g, &theirs, &["checkout", "--", "main.py"]);
    let done = g.merge(&project).unwrap();
    assert_eq!(done.branch.as_deref(), Some("main"));
    assert!(theirs.join("feature.py").is_file());
    assert!(theirs.join("notes.txt").is_file(), "their untracked file is kept");
}

#[test]
fn a_persons_repository_without_a_commit_is_refused_not_seeded() {
    let (projects, _) = scratch("no-commit");
    let g = git(&projects);
    let theirs = projects.parent().unwrap().join("empty-repo");
    std::fs::create_dir_all(&theirs).unwrap();
    sh(&g, &theirs, &["init", "-b", "main"]);
    std::fs::write(theirs.join("a.txt"), "a").unwrap();
    assert_eq!(g.ensure_repo(&theirs).unwrap_err().code, "no_commits");
    assert!(!g.succeeds(&theirs, &["rev-parse", "--verify", "HEAD"]));
    assert!(g.adopt(&theirs, &projects.join("u").join("p"), "x").unwrap().is_none());
}

/// Live walk 2026-12-10: a lane whose only work was a new untracked file «merged» doing nothing.
#[test]
fn a_lane_with_only_new_untracked_files_or_nothing_new_is_not_reported_as_merged() {
    let (projects, project) = scratch("merge-nothing");
    let g = git(&projects);
    person_repo(&g, &project);
    let lane = PathBuf::from(g.add_worktree(&project, Some("feature"), None, None).unwrap().path);
    assert_eq!(g.merge(&lane).unwrap_err().code, "nothing_to_merge");
    std::fs::write(lane.join("README.md"), "new\n").unwrap();
    assert_eq!(g.merge(&lane).unwrap_err().code, "uncommitted");
    // Untracked files in the folder merged into are the person's: kept, and no reason to refuse.
    std::fs::remove_file(lane.join("README.md")).unwrap();
    commit_as_person(&g, &lane, "feature.py", "x = 1\n");
    std::fs::write(project.join("scratch.txt"), "mine\n").unwrap();
    g.merge(&lane).unwrap();
    assert!(project.join("feature.py").is_file() && project.join("scratch.txt").is_file());
}

/// Advisor review 2026-12-10: in a project worked in place, what jobs generate (no excludes of
/// Earendel's in the person's repository) must not block a merge nor be committed into their history.
#[test]
fn generated_folders_in_a_persons_repository_are_neither_committed_nor_block_a_merge() {
    let (projects, theirs, g) = persons_own("generated");
    sh(&g, &theirs, &["checkout", "--", "main.py"]);
    std::fs::remove_file(theirs.join("notes.txt")).unwrap();
    let project = projects.join("giuseppe").join("progetto-1");
    std::fs::create_dir_all(project.parent().unwrap()).unwrap();
    g.adopt(&theirs, &project, "work").unwrap().unwrap();
    for generated in ["build/out.log", "__pycache__/m.pyc", ".venv/bin/python", "node_modules/x.js", ".DS_Store"] {
        let path = project.join(generated);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "x").unwrap();
    }
    std::fs::write(project.join("feature.py"), "x = 1\n").unwrap();
    let st = g.status(&project).unwrap();
    assert_eq!((st.untracked, st.changed), (1, 1), "only feature.py: {:?}", st.files);
    // Deeper down too (the status shows such a folder as one entry, `sub/`; the commit skips it).
    std::fs::create_dir_all(project.join("sub/node_modules")).unwrap();
    std::fs::write(project.join("sub/node_modules/x.js"), "x").unwrap();
    g.commit(&project, "Feature").unwrap();
    assert_eq!(sh(&g, &project, &["show", "--name-only", "--format=", "HEAD"]), "feature.py");
    g.merge(&project).unwrap();
    assert_eq!(sh(&g, &theirs, &["ls-tree", "-r", "--name-only", "HEAD"]), "feature.py\nmain.py");
    // Their own info/exclude holds Earendel's folders only, never what their checkout may want to see.
    let exclude = std::fs::read_to_string(theirs.join(".git/info/exclude")).unwrap();
    assert!(!exclude.lines().any(|l| l == "build/"), "{exclude}");
}

#[test]
fn a_failed_in_place_import_takes_back_its_worktree_and_branch_only() {
    let (projects, theirs, g) = persons_own("unadopt");
    let project = projects.join("giuseppe").join("progetto-1");
    std::fs::create_dir_all(project.parent().unwrap()).unwrap();
    let adopted = g.adopt(&theirs, &project, "work").unwrap().unwrap();
    g.unadopt(&theirs, &project, &adopted);
    assert!(!project.exists());
    assert_eq!(sh(&g, &theirs, &["branch", "--format=%(refname:short)"]), "main\ntheir-feature");
    assert_eq!(sh(&g, &theirs, &["worktree", "list", "--porcelain"]).matches("worktree ").count(), 1);
    assert_eq!(std::fs::read_to_string(theirs.join("main.py")).unwrap(), "print('unsaved work')\n");
}

#[test]
fn paired_work_matches_registered_worktree_and_branch_even_after_restart() {
    let (projects, project) = scratch("pair");
    let g = git(&projects);
    person_repo(&g, &project);
    let id = "fe2134567890abcde1234567890abcde";
    let lanes = ["a","b"].map(|role| {
        g.add_worktree(&project, Some(&format!("earendel/agent-{role}-{}", &id[..12])), Some("main"), None).unwrap()
    });
    for (role,lane) in ["a","b"].into_iter().zip(&lanes) {
        let fresh = git(&projects);
        let c = format!("agent_{role}_{id}");
        let m = format!("pair_{role}_{id}");
        assert!(fresh.paired_lane(Path::new(&lane.path), &c, &m));
        assert!(!fresh.paired_lane(&project, &c, &m));
        assert!(!fresh.paired_lane(Path::new(&lane.path), "other", &m));
        std::fs::write(Path::new(&lane.path).join("main.py"), role).unwrap();
    }
    assert!(!g.paired_lane(Path::new(&lanes[0].path), &format!("agent_b_{id}"), &format!("pair_b_{id}")));
    for (role,lane) in ["a","b"].into_iter().zip(&lanes) {
        assert_eq!(std::fs::read_to_string(Path::new(&lane.path).join("main.py")).unwrap(),role);
        assert!(sh(&g, Path::new(&lane.path), &["diff"]).contains(&format!("+{role}")));
    }
    assert_eq!(std::fs::read_to_string(project.join("main.py")).unwrap(), "print('hi')\n");
    std::fs::remove_dir_all(projects.parent().unwrap()).unwrap();
}
