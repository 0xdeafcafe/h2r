use std::io::{BufReader, Write};
use std::process::{Command, Stdio};
use texture_upscale_wire::{self as wire, Kind};

fn helper() -> std::process::Child {
    Command::new(env!("CARGO_BIN_EXE_texture-upscale-run"))
        .arg("--pipe")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap()
}

#[test]
fn the_helper_exits_when_studio_closes_its_pipe() {
    let mut child = helper();
    // Simulate Studio closing partway through sending the weights.
    let mut input = child.stdin.take().unwrap();
    input.write_all(&[Kind::Load as u8]).unwrap();
    input
        .write_all(&(wire::WEIGHTS_BYTES as u32).to_le_bytes())
        .unwrap();
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    assert!(output.stdout.is_empty());
}

#[test]
fn the_helper_reports_a_failed_load_over_the_pipe() {
    let mut child = helper();
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    // An invalid archive exercises the error path without touching a GPU.
    wire::send(&mut input, Kind::Load, &[&vec![0; wire::WEIGHTS_BYTES]]).unwrap();
    let (kind, len) = wire::receive(&mut output).unwrap().unwrap();
    assert_eq!(kind, Kind::Error);
    assert!(!wire::bytes(&mut output, len).unwrap().is_empty());
    drop(input);
    assert!(child.wait().unwrap().success());
}
