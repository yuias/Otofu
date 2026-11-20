//! The CLI reads only the formats its build has, and says which those are.

use std::process::Command;

#[test]
fn an_unreadable_extension_is_refused_with_what_is_readable() {
    let out = std::env::temp_dir().join("otofu-formats-refused.pdf");
    let output = Command::new(env!("CARGO_BIN_EXE_otofu"))
        .args(["render", "x.abc", "-o"])
        .arg(&out)
        .output()
        .expect("the binary must run");
    assert!(!output.status.success(), "render accepted .abc");

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains(".abc"), "stderr: {stderr}");
    assert!(stderr.contains(".musicxml"), "stderr: {stderr}");
}

#[cfg(feature = "musx")]
#[test]
fn a_musx_file_is_read_by_the_finale_reader() {
    let path = std::env::temp_dir().join("otofu-formats-not-a-musx.musx");
    std::fs::write(&path, b"not a zip").expect("the temp file must be written");
    let output = Command::new(env!("CARGO_BIN_EXE_otofu"))
        .arg("inspect")
        .arg(&path)
        .output()
        .expect("the binary must run");
    assert!(!output.status.success(), "inspect accepted a non-zip .musx");

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("not a Finale .musx file"),
        "stderr: {stderr}"
    );
}
