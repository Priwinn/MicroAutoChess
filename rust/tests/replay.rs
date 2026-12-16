use microautochess::headless::HeadlessMatch;
use microautochess::replay;

mod common;
use common::params;

#[test]
fn replay_roundtrip_and_tamper() {
    let mut m = HeadlessMatch::create_all_bots(4, params(), Some(2024), "Random");
    let standings = m.run_to_completion(1000).unwrap();
    let path = std::env::temp_dir().join(format!("mac-rs-replay-{}.jsonl", std::process::id()));
    let path_s = path.to_string_lossy().to_string();
    replay::write_replay(&mut m, &path_s).unwrap();
    let v = replay::verify_replay(&path_s);
    assert!(v.success, "verify failed: {}", v.message);
    assert_eq!(v.standings.unwrap(), standings);

    // Tamper: flip a winner in the first round line.
    let text = std::fs::read_to_string(&path_s).unwrap();
    let mut lines: Vec<String> = text.lines().map(|s| s.to_string()).collect();
    let idx = lines.iter().position(|l| l.contains("\"type\":\"round\"")).unwrap();
    let line = &lines[idx];
    let wpos = line.find("\"winner\":").expect("winner field in round line");
    let digit_pos = wpos + "\"winner\":".len();
    let orig = line.as_bytes()[digit_pos];
    let flipped = if orig == b'1' { b'2' } else { b'1' };
    let mut bytes = line.as_bytes().to_vec();
    bytes[digit_pos] = flipped;
    let tampered = String::from_utf8(bytes).unwrap();
    assert_ne!(tampered, lines[idx]);
    lines[idx] = tampered;
    std::fs::write(&path_s, lines.join("\n")).unwrap();
    let v2 = replay::verify_replay(&path_s);
    assert!(!v2.success, "tampered replay must fail verification");
    assert_eq!(v2.diverged_round, Some(1));
    let _ = std::fs::remove_file(&path_s);
}

#[test]
fn replay_partial_verifies() {
    let mut m = HeadlessMatch::create_all_bots(2, params(), Some(99), "Random");
    m.start();
    m.run_round().unwrap();
    let path = std::env::temp_dir().join(format!("mac-rs-partial-{}.jsonl", std::process::id()));
    let path_s = path.to_string_lossy().to_string();
    replay::write_replay(&mut m, &path_s).unwrap();
    let v = replay::verify_replay(&path_s);
    assert!(v.success, "partial verify failed: {}", v.message);
    let _ = std::fs::remove_file(&path_s);
}
