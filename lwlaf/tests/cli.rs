//! The build tool and the runtime together: a project made, packed, updated with a mod, bundled onto the runtime
//! and run headless, answering commands over standard input and output.

use std::io::Write;
use std::process::{Command, Stdio};

fn lwlaf(dir: &std::path::Path, args: &[&str]) {
    let status =
        Command::new(env!("CARGO_BIN_EXE_lwlaf")).args(args).current_dir(dir).stdout(Stdio::null()).status().unwrap();
    assert!(status.success(), "lwlaf {args:?}");
}

#[test]
fn a_project_goes_from_new_to_a_running_bundle() {
    let dir = extras::tmp::tempdir().unwrap();
    lwlaf(dir.path(), &["new", "hello"]);
    let project = dir.path().join("hello");
    lwlaf(&project, &["build"]);
    std::fs::write(project.join("web/extra.txt"), "added").unwrap();
    lwlaf(&project, &["release", "--version", "0.2.0"]);
    let update = lwlaf::pack::Pack::open(&project.join("dist/com.example.hello-0.1.0-to-0.2.0.lwmod")).unwrap();
    assert_eq!(update.paths().collect::<Vec<_>>(), ["extra.txt"]);
    lwlaf(&project, &["bundle", "--runtime", env!("CARGO_BIN_EXE_lwlaf-runtime"), "--format", "exe,deb"]);
    let program = std::fs::read_dir(project.join("dist"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|x| x == "bin" || x == "exe"))
        .unwrap();
    let mut child = Command::new(&program)
        .args(["--headless", "--quiet"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"{\"id\":1,\"cmd\":\"lwlaf:app.info\"}\n{\"id\":2,\"cmd\":\"lwlaf:asset.read\",\"args\":{\"path\":\"../lwlaf.json\"}}\n").unwrap();
    let output = String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap();
    assert!(output.contains(r#""id":1,"ok":true"#) && output.contains(r#""name":"hello""#), "{output}");
    assert!(output.contains(r#""id":2,"ok":false"#), "a path out of the pack is refused: {output}");
}
