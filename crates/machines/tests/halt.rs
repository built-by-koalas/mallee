//! halt kills what capture runs and refuses more until resume (a process of its own: it is global).

use mallee_machines::{Error, Tool, Where, run};
use std::time::{Duration, Instant};

#[test]
fn halt_kills_and_resume_runs_again() {
    let started = Instant::now();
    let sleeper = std::thread::spawn(|| Tool::new(Where::Here, "sleep").capture(&["5"]));
    std::thread::sleep(Duration::from_millis(200));
    run::halt();
    assert!(matches!(sleeper.join().unwrap(), Err(Error::Halted)));
    assert!(started.elapsed() < Duration::from_secs(3));
    assert!(matches!(Tool::new(Where::Here, "true").capture::<&str>(&[]), Err(Error::Halted)));
    run::resume();
    assert_eq!(Tool::new(Where::Here, "echo").capture(&["back"]).unwrap(), "back");
}
