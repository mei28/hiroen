//! How often hiroen reads again when reading costs next to nothing. A test of its own program,
//! because hiroen counts the CPU time of the whole process, and so that of other tests beside it.

mod by_hand;

use std::{
    fs::File,
    io::{Read, Write},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use by_hand::World;
use hiroen::{
    config::Config,
    model::Query,
    run::{Setup, run_with},
    terminal::Screen,
};
use portable_pty::{PtySize, native_pty_system};

#[test]
fn an_interval_shorter_than_the_standard_is_kept_by_a_cheap_refresh() {
    let size = PtySize {
        rows: 34,
        cols: 100,
        ..PtySize::default()
    };
    let pty = native_pty_system().openpty(size).unwrap();
    let name = pty.master.tty_name().unwrap();
    let tty = File::options().read(true).write(true).open(name).unwrap();
    let mut screen = pty.master.try_clone_reader().unwrap();
    thread::spawn(move || while let Ok(1..) = screen.read(&mut [0; 4096]) {});

    let interval = Duration::from_secs(1);
    let config = Config {
        refresh_every: interval,
        ..Config::default()
    };
    let world = World::new();
    let setup = Setup {
        repository: world.repository.into(),
        home: None,
        shows_rgb: false,
    };
    let (asked, reads) = mpsc::channel();
    let hiroen = thread::spawn(move || {
        run_with(config, Screen::enter(tty)?, setup, move |query: &Query| {
            // Nobody listens any more once the test has seen enough.
            let _ = asked.send(Instant::now());
            world.answer(query)
        })
    });

    let next = || reads.recv_timeout(Duration::from_secs(10)).unwrap();
    // The first one also starts everything, which can cost more.
    let _ = next();
    let times = [next(), next(), next()];
    for pair in times.windows(2) {
        let wait = pair[1] - pair[0];
        assert!(wait >= interval, "{wait:?}");
        assert!(wait < Duration::from_secs(4), "{wait:?}");
    }
    pty.master.take_writer().unwrap().write_all(b"q").unwrap();
    hiroen.join().unwrap().unwrap();
}
