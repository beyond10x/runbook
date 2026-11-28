//! Conformance checks of the upload of a context, second security pass (story a-dispatch-uploads-its-context): the
//! descriptor bound of a deep upload when uploads run at once, and the lexical walk of a symbolic link's target.

use super::context_upload::{Opts, Rig, Tar};
use runbook::context_copy::CopyRules;
use runbook::context_upload::{plan, MAX_DEPTH};
use std::sync::{Arc, Barrier};

fn code_of(body: &[u8]) -> &'static str {
    match plan(body, &CopyRules::default()) {
        Ok(_) => "taken",
        Err(r) => r.code(),
    }
}

// ---- descriptors of uploads that are written at once ----

/// `MAX_DEPTH` bounds the descriptors one upload's write holds (one per level, about 257) "well under a service's common
/// limit of 1024". Uploads are written on the blocking pool (`api::upload_route`, `spawn_blocking`) and nothing serialises
/// them, so four deep uploads written at once pass 1024 together: an upload within every bound fails with an error of the
/// daemon's own, and what its failed write left is removed with its error dropped (`keep`, `let _ = remove_dir_all`).
#[test]
fn deep_uploads_written_at_once_are_all_kept_under_a_1024_descriptor_limit() {
    let limit = libc::rlimit { rlim_cur: 1024, rlim_max: 1024 };
    // SAFETY: setrlimit with a valid struct; it lowers this test process's own limit
    assert_eq!(unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &limit) }, 0);
    let r = Rig::new("cus2-fds", Opts::default());
    // 255 directories, then files in the deepest one: the write holds every level open while it writes them
    let deep = vec!["x"; MAX_DEPTH - 1].join("/");
    let mut tar = Tar::new();
    for i in 0..3000 {
        tar = tar.file(&format!("{deep}/f{i}"), b"x");
    }
    let body = Arc::new(tar.end());
    assert_eq!(code_of(&body), "taken", "the archive is within every bound");
    let uploads = 12;
    let start = Arc::new(Barrier::new(uploads));
    let threads: Vec<_> = (0..uploads)
        .map(|_| {
            let (d, body, start) = (r.d().clone(), body.clone(), start.clone());
            std::thread::spawn(move || {
                start.wait();
                d.upload_context(&body)
            })
        })
        .collect();
    let results: Vec<_> = threads.into_iter().map(|t| t.join().unwrap()).collect();
    let failed: Vec<String> = results.iter().filter_map(|k| k.as_ref().err().map(|e| e.message())).collect();
    let leftovers: Vec<String> = r.contexts().into_iter().filter(|n| n.starts_with('.')).collect();
    assert!(failed.is_empty() && leftovers.is_empty(), "{} of {uploads} uploads within every bound failed: {:?}; left under contexts/: {leftovers:?}", failed.len(), failed.first());
}

// ---- the lexical walk of a symbolic link's target ----

#[test]
fn the_walk_of_a_link_target_holds_on_dots_empty_parts_trailing_slashes_and_link_order() {
    // `.` and empty parts are no names, a trailing slash is none either
    assert_eq!(code_of(&Tar::new().dir("d").symlink("l", "d//..//").end()), "taken");
    assert_eq!(code_of(&Tar::new().dir("d").symlink("l", "./d/./../..").end()), "context-entry-refused");
    assert_eq!(code_of(&Tar::new().dir("a").symlink("a/l", "../a/../a/./").end()), "taken");
    assert_eq!(code_of(&Tar::new().symlink("l", "./").end()), "taken");
    // a link to a link stays in; a `..` after it does not
    assert_eq!(code_of(&Tar::new().symlink("b", ".").symlink("a", "b").end()), "taken");
    assert_eq!(code_of(&Tar::new().symlink("b", ".").symlink("a", "b").symlink("c", "a/..").end()), "context-entry-refused");
    assert_eq!(code_of(&Tar::new().symlink("b", ".").symlink("a", "b/").end()), "taken");
    // a link named later in the archive is seen on the way of an earlier one
    assert_eq!(code_of(&Tar::new().dir("y0").symlink("x", "y/..").symlink("y", "y0").end()), "context-entry-refused");
    // a link to itself followed by `..`
    assert_eq!(code_of(&Tar::new().dir("d").symlink("d/l", "l/..").end()), "context-entry-refused");
    // a link where a directory of the same name is, and the reverse
    assert_eq!(code_of(&Tar::new().dir("d").symlink("d", ".").end()), "context-entry-refused");
    assert_eq!(code_of(&Tar::new().file("d/f", b"x").symlink("d", ".").end()), "context-entry-refused");
    assert_eq!(code_of(&Tar::new().symlink("d", ".").dir("d").end()), "context-entry-refused");
    assert_eq!(code_of(&Tar::new().symlink("d", ".").file("d/./f", b"x").end()), "context-entry-refused");
    assert_eq!(code_of(&Tar::new().symlink("d/", ".").end()), "context-entry-refused");
    // a hard link to a link, by a path that goes through one
    assert_eq!(code_of(&Tar::new().file("f", b"x").symlink("d", ".").hardlink("h", "d/f").end()), "context-entry-refused");
    assert_eq!(code_of(&Tar::new().file("f", b"x").symlink("s", "f").hardlink("h", "s").end()), "context-entry-refused");
}
