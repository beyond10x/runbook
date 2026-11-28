//! Adversary cases for story a-dispatch-uploads-its-context: a checkout uploaded as an archive and submitted by id,
//! against the same checkout submitted by `context_path`. `docs/daemon-api.md` ("An uploaded context") and ESS
//! (`sdc.daemon.ContextId`) say the run copies an upload as it copies a context_path, with the modes of the store (0700
//! for a directory and a file with an exec bit, else 0600), and that an upload counts every entry and byte it stores,
//! so its count is at least the copy's. Every daemon reads a `SetClock`.

use super::context_upload::{Opts, Rig, Tar};
use runbook::commands::SubmitRun;
use runbook::context_copy::CopyRules;
use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The permission bits of every regular file under `root`, by relative path.
fn modes(root: &Path) -> BTreeMap<String, u32> {
    fn walk(root: &Path, at: &Path, out: &mut BTreeMap<String, u32>) {
        for e in std::fs::read_dir(at).unwrap() {
            let e = e.unwrap();
            let rel = e.path().strip_prefix(root).unwrap().to_string_lossy().into_owned();
            let m = std::fs::symlink_metadata(e.path()).unwrap();
            if m.is_dir() {
                walk(root, &e.path(), out);
            } else if m.is_file() {
                out.insert(rel, m.permissions().mode() & 0o7777);
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

fn git(dir: &Path, args: &[&str]) -> Vec<u8> {
    let o = Command::new("git")
        .args(["-c", "user.name=adv", "-c", "user.email=adv@example.invalid", "-c", "commit.gpgsign=false", "-c", "core.symlinks=true", "-c", "init.defaultBranch=main"])
        .args(args)
        .current_dir(dir)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .expect("git runs");
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    o.stdout
}

fn write(path: &Path, data: &[u8], mode: u32) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, data).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// A committed checkout under the rig's context root: plain files (0644), an executable (0755), nested directories,
/// a link that stays inside.
fn checkout(r: &Rig) -> PathBuf {
    let repo = r.dir.join("ctx/repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    write(&repo.join("README.md"), b"read me\n", 0o644);
    write(&repo.join("src/nested/deep/lib.rs"), b"pub fn f() {}\n", 0o644);
    write(&repo.join("bin/run.sh"), b"#!/bin/sh\necho hi\n", 0o755);
    std::os::unix::fs::symlink("../README.md", repo.join("src/readme-link.md")).unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-qm", "the checkout"]);
    repo
}

/// The workspace of a run submitted with `f`, once it ended.
fn workspace_of(r: &Rig, f: impl FnOnce(&mut SubmitRun)) -> PathBuf {
    let run = r.submitted(f);
    r.wait(&run, "Ended");
    r.workspace(&run)
}

/// "The run copies it into its workspace as it copies a context_path", read with a real `git archive --format=tar`:
/// a context_path copy keeps a file's permission bits (`context_copy::set_mode`), so the workspace of the checkout
/// holds `0644` and `0755`; the workspace of the same checkout uploaded holds the store's `0600` and `0700`: the exec
/// bit survives, the bits of the group and of others do not.
#[test]
fn adv_cu_an_uploaded_checkout_keeps_the_exec_bit_its_context_path_copy_keeps() {
    let r = Rig::new("adv-cu-git-modes", Opts { http: true, ..Opts::default() });
    let repo = checkout(&r);
    let archive = git(&repo, &["archive", "--format=tar", "HEAD"]);
    let id = r.upload_ok(&archive);
    let by_id = workspace_of(&r, |s| s.context_id = Some(id.clone()));
    let by_path = workspace_of(&r, |s| s.context_path = Some(repo.to_string_lossy().into_owned()));
    let stored: BTreeMap<String, u32> = modes(&by_path).into_iter().map(|(k, m)| (k, if m & 0o111 != 0 { 0o700 } else { 0o600 })).collect();
    assert_eq!(modes(&by_id), stored, "left: by context_id, right: by context_path as the store keeps it");
    assert_eq!(modes(&by_id).get("bin/run.sh"), Some(&0o700), "the executable stays executable");
}

/// A tree with `.git/` and an excluded `target/`: the copy of a context_path counts each of them once and does not
/// enter it (`context_copy::plan`), so it takes the tree under `copy_max_entries = 4`. An upload counts every entry it
/// stores (docs/daemon-api.md), so the same tree as an archive is refused `context-upload-over-bound`.
#[test]
fn adv_cu_an_upload_counts_every_entry_it_stores_where_the_copy_of_a_context_path_skips_some() {
    let opts = || Opts { http: true, copy: CopyRules { max_entries: 4, ..CopyRules::default() }, ..Opts::default() };
    let r = Rig::new("adv-cu-count-entries", opts());
    let dir = r.dir.join("ctx/tree");
    write(&dir.join("a"), b"a", 0o644);
    for i in 0..5 {
        write(&dir.join(format!(".git/objects/o{i}")), b"o", 0o644);
        write(&dir.join(format!("target/t{i}")), b"t", 0o644);
    }
    let by_path = workspace_of(&r, |s| s.context_path = Some(dir.to_string_lossy().into_owned()));
    assert!(by_path.join("a").is_file(), "the copy of the context_path takes the tree under the bound");
    let mut tar = Tar::new().file("a", b"a").dir(".git").dir(".git/objects").dir("target");
    for i in 0..5 {
        tar = tar.file(&format!(".git/objects/o{i}"), b"o").file(&format!("target/t{i}"), b"t");
    }
    // the upload counts every entry it stores, .git and the excluded target/ included: at least the copy's count
    let answer = r.refused(&tar.end(), "context-upload-over-bound");
    assert_eq!((answer["key"].as_str(), answer["bound"].as_u64()), (Some("copy_max_entries"), Some(4)), "{answer}");
}

/// The same for bytes: an excluded `target/` file over `copy_max_bytes` is skipped by the copy of a context_path and
/// counted by the upload.
#[test]
fn adv_cu_an_upload_counts_every_byte_it_stores_where_the_copy_of_a_context_path_skips_some() {
    let opts = || Opts { http: true, copy: CopyRules { max_bytes: 100, ..CopyRules::default() }, ..Opts::default() };
    let r = Rig::new("adv-cu-count-bytes", opts());
    let dir = r.dir.join("ctx/tree");
    write(&dir.join("a"), &[1; 10], 0o644);
    write(&dir.join("target/app"), &[2; 500], 0o755);
    let by_path = workspace_of(&r, |s| s.context_path = Some(dir.to_string_lossy().into_owned()));
    assert!(by_path.join("a").is_file(), "the copy of the context_path takes the tree under the bound");
    // the upload counts every byte it stores, the excluded target/ included
    let answer = r.refused(&Tar::new().file("a", &[1; 10]).dir("target").file_mode("target/app", &[2; 500], 0o755).end(), "context-upload-over-bound");
    assert_eq!((answer["key"].as_str(), answer["bound"].as_u64()), (Some("copy_max_bytes"), Some(100)), "{answer}");
}
