//! Emptying a big log is the user's choice: off by default, kept once turned on.

mod common;

use common::*;

const BIG: u64 = 50 * 1024 * 1024 + 1;

fn len(bench: &Bench) -> u64 {
    std::fs::metadata(bench.log("Rowan")).unwrap().len()
}

#[test]
fn a_big_log_is_left_alone_until_the_user_turns_clearing_on() {
    let bench = Bench::new();
    std::fs::File::create(bench.log("Rowan")).unwrap().set_len(BIG).unwrap();
    bench.remember("Rowan");
    let mut rt = bench.open();
    wait_text(&mut rt, "status-path", "eqlog_Rowan_freeport.txt");
    pass(&mut rt, 3);
    assert_eq!(len(&bench), BIG);
    assert_eq!(bench.setting("clear-log.txt"), "");

    click(&mut rt, "clear-log");
    wait_until(&mut rt, "the log to be emptied", |_| len(&bench) == 0);
    assert_eq!(bench.setting("clear-log.txt"), "1");

    drop(rt);
    std::fs::File::create(bench.log("Rowan")).unwrap().set_len(BIG).unwrap();
    let mut rt = bench.open();
    wait_until(&mut rt, "clearing to be on after a restart", |_| len(&bench) == 0);
    click(&mut rt, "clear-log");
    assert_eq!(bench.setting("clear-log.txt"), "0");
}
